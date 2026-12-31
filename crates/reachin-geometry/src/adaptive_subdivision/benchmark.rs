//! Fixed-budget comparison benchmark for Issue #113 adaptive refinement.
//!
//! Evaluates Coarse (1x), Uniform Linear, Uniform + Contact Reconstruct,
//! Adaptive Linear, Adaptive + Contact Reconstruct, and Geometry-Only Adaptive
//! under a common triangle budget. Reports geometric clearance, normal error,
//! penetration, wall times, memory estimates, per-partition breakdowns, #111
//! topology/quality/skin/seam audits and seam retention under fixed-plan skinning.

use std::collections::BTreeMap;
use std::time::Instant;

use glam::Vec3;
use reachin_body::{Skeleton, pose::evaluate_pose};
use reachin_core::{
    PoseParams, StockingSilhouette,
    adaptive_refinement::{
        AdaptiveBudgetReport, AdaptiveMetricWeights, AdaptiveRefinementConfig,
    },
    render_budget::RenderTriangleCount,
    strain::Reference,
};
use serde::Serialize;

use super::{
    AdaptiveSignalInputs, AdaptiveSubdivisionPlan, CommonSourceMetrics,
    common_source::CommonSourceProbes, error_field::validate_triangle_mesh,
    partition_name, percentile, plan::preflight_build, seam_witness::SeamWitness,
};
use crate::{
    GeneratedMesh,
    attribute_consistency::{
        MaterialPartition, audit_adaptive_mesh_quality, audit_skin_weights, classify_lod0_faces,
        transfer_partitions_refinement,
    },
    conformal_clearance::BodySurface,
    render_subdivision::{
        LinearSubdivisionPlan, ReferenceTriangle, SubdivisionLimits, build_fitted_surface_mask,
    },
    skin_palette::{palette_mat4s, skin_point},
    style_topology::{inspect_refinement_style_topology, inspect_style_topology, physical_vertex_remap},
};

/// Per-partition geometric error and triangle-allocation summary.
#[derive(Debug, Clone, Serialize)]
pub struct RegionMetrics {
    pub partition: &'static str,
    pub triangle_count: usize,
    pub gap_rms_mm: f32,
    pub gap_p95_mm: f32,
    pub normal_error_mean_deg: f32,
    pub normal_error_p95_deg: f32,
    pub penetration_faces: usize,
}

/// Metrics for one refinement variant at the requested budget.
#[derive(Debug, Clone, Serialize)]
pub struct VariantMetrics {
    pub name: &'static str,
    pub triangles: usize,
    pub vertices: usize,
    pub denominator: u8,
    pub estimated_bytes: usize,
    pub gap_rms_mm: f32,
    pub gap_p95_mm: f32,
    pub normal_error_mean_deg: f32,
    pub normal_error_p95_deg: f32,
    pub penetration_faces: usize,
    pub min_signed_clearance_mm: f32,
    pub plan_ms: f64,
    pub apply_ms: f64,
    pub reconstruct_ms: f64,
    pub total_ms: f64,
    pub style_topology_matches: bool,
    pub t_junction_count: usize,
    pub nonmanifold_edges: usize,
    pub sliver_triangles: usize,
    pub flipped_or_collapsed_faces: usize,
    pub skin_valid: bool,
    pub seam_valid: bool,
    /// Gap bound over inherited source-seam chart copies (not a proximity remap).
    pub max_seam_gap_mm: f32,
    /// Number of source-seam chart copies beyond the group representatives.
    pub seam_witnesses_checked: usize,
    pub max_physical_level_delta: u8,
    pub budget_report: Option<AdaptiveBudgetReport>,
    pub regions: Vec<RegionMetrics>,
    pub common_source: CommonSourceMetrics,
}

/// Skin one fixed plan through the requested poses. Index/count equality is
/// a fixed-plan retention check, not evidence of independent replanning.
#[derive(Debug, Clone, Serialize)]
pub struct CrossFrameTopologyCheck {
    pub poses_checked: usize,
    pub all_indices_identical: bool,
    pub all_vertex_counts_identical: bool,
    pub all_seams_valid: bool,
    /// Gap bound over inherited source-seam chart copies (not a proximity remap).
    pub max_seam_gap_mm: f32,
    /// Number of source-seam chart copies beyond the group representatives.
    pub seam_witnesses_checked: usize,
}

/// Complete fixed-budget comparison report across all benchmark variants.
#[derive(Debug, Clone, Serialize)]
pub struct FixedBudgetComparisonReport {
    pub coarse_triangles: usize,
    pub target_triangles: usize,
    pub uniform_level: u8,
    pub variants: Vec<VariantMetrics>,
    pub cross_frame_check: Option<CrossFrameTopologyCheck>,
}

struct SampleEval {
    part: MaterialPartition,
    gap_err_mm: f32,
    normal_err_deg: f32,
    signed_mm: f32,
    penetrates: bool,
}

fn evaluate_faces(
    mesh: &GeneratedMesh,
    parts: &[MaterialPartition],
    collider: &BodySurface,
) -> Vec<SampleEval> {
    let faces = mesh.indices.as_chunks::<3>().0;
    faces
        .iter()
        .enumerate()
        .map(|(fi, tri)| {
            let p_f32 = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
            let p = p_f32.map(|v| v.as_dvec3());
            let c = (p[0] + p[1] + p[2]) / 3.0;
            let (q, face_n) = collider.closest(c);
            let d = c - q;
            let dist = d.length();
            let sign = if face_n.length_squared() > 0.0 && d.dot(face_n) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let signed_mm = (sign * dist * 1000.0) as f32;
            let gap_err_mm = (dist * 1000.0) as f32;

            let tri_n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let ref_n = face_n.normalize_or_zero();
            let normal_err_deg = if tri_n.length_squared() > 0.0 && ref_n.length_squared() > 0.0 {
                tri_n.dot(ref_n).clamp(-1.0, 1.0).acos().to_degrees() as f32
            } else {
                0.0
            };
            let penetrates = collider.intersects_triangle(p_f32);
            SampleEval {
                part: parts.get(fi).copied().unwrap_or(MaterialPartition::Shaft),
                gap_err_mm,
                normal_err_deg,
                signed_mm,
                penetrates,
            }
        })
        .collect()
}

fn rms(values: &[f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let sum: f64 = values.iter().map(|&v| f64::from(v) * f64::from(v)).sum();
    (sum / values.len() as f64).sqrt() as f32
}

fn mean(values: &[f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let sum: f64 = values.iter().map(|&v| f64::from(v)).sum();
    (sum / values.len() as f64) as f32
}

fn summarize_regions(evals: &[SampleEval]) -> Vec<RegionMetrics> {
    let mut by_part: BTreeMap<&'static str, Vec<&SampleEval>> = BTreeMap::new();
    for e in evals {
        by_part.entry(partition_name(e.part)).or_default().push(e);
    }
    by_part
        .into_iter()
        .map(|(partition, group)| {
            let gaps: Vec<f32> = group.iter().map(|e| e.gap_err_mm).collect();
            let norms: Vec<f32> = group.iter().map(|e| e.normal_err_deg).collect();
            let penetration_faces = group.iter().filter(|e| e.penetrates).count();
            RegionMetrics {
                partition,
                triangle_count: group.len(),
                gap_rms_mm: rms(&gaps),
                gap_p95_mm: percentile(&gaps, 0.95),
                normal_error_mean_deg: mean(&norms),
                normal_error_p95_deg: percentile(&norms, 0.95),
                penetration_faces,
            }
        })
        .collect()
}

const SEAM_ACCEPTANCE_MM: f32 = 0.05;

struct VariantAudit<'a> {
    source: &'a GeneratedMesh,
    linear: &'a GeneratedMesh,
    references: &'a [ReferenceTriangle],
    denominator: u8,
    parts: &'a [MaterialPartition],
    collider: &'a BodySurface,
    seam: SeamWitness,
    common_probes: CommonSourceProbes,
    linear_style_ok: bool,
}

impl<'a> VariantAudit<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        source: &'a GeneratedMesh,
        source_weld: &[Option<usize>],
        linear: &'a GeneratedMesh,
        references: &'a [ReferenceTriangle],
        denominator: u8,
        silhouette: &'a StockingSilhouette,
        parts: &'a [MaterialPartition],
        collider: &'a BodySurface,
    ) -> Result<Self, String> {
        if parts.len() != linear.tri_count() {
            return Err("variant partitions do not cover the linear mesh".into());
        }
        validate_triangle_mesh(linear, "linear witness")?;
        let seam = SeamWitness::build(source, source_weld, linear, references, denominator)?;
        let common_probes = CommonSourceProbes::new(source.tri_count(), references, denominator)?;
        let linear_style_ok = if denominator == 1 {
            inspect_style_topology(linear, silhouette).matches_style()
        } else {
            inspect_refinement_style_topology(source, linear, references, denominator, silhouette)
                .is_ok_and(|t| t.matches_style())
        };
        Ok(Self {
            source,
            linear,
            references,
            denominator,
            parts,
            collider,
            seam,
            common_probes,
            linear_style_ok,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn measure(
        &self,
        name: &'static str,
        actual: &GeneratedMesh,
        estimated_bytes: usize,
        max_physical_level_delta: u8,
        budget_report: Option<AdaptiveBudgetReport>,
        plan_ms: f64,
        apply_ms: f64,
        reconstruct_ms: f64,
    ) -> Result<VariantMetrics, String> {
        if self.linear.indices != actual.indices || self.linear.vertex_count() != actual.vertex_count() {
            return Err(format!("{name}: variant connectivity differs from its linear witness"));
        }
        if actual.vertices.iter().any(|v| v.position.iter().any(|x| !x.is_finite())) {
            return Err(format!("{name}: variant has a non-finite position"));
        }
        let chart_matches = SeamWitness::chart_matches(self.linear, actual);
        let max_seam_gap_mm = self.seam.gap_mm(actual)?;
        let seam_valid = chart_matches && max_seam_gap_mm <= SEAM_ACCEPTANCE_MM;
        let quality = audit_adaptive_mesh_quality(self.source, actual, self.references)?;

        let evals = evaluate_faces(actual, self.parts, self.collider);
        if evals.iter().any(|e| {
            !e.gap_err_mm.is_finite() || !e.normal_err_deg.is_finite() || !e.signed_mm.is_finite()
        }) {
            return Err(format!("{name}: clearance metrics are not finite"));
        }
        let gaps: Vec<f32> = evals.iter().map(|e| e.gap_err_mm).collect();
        let norms: Vec<f32> = evals.iter().map(|e| e.normal_err_deg).collect();
        let penetration_faces = evals.iter().filter(|e| e.penetrates).count();
        let min_signed_clearance_mm = evals.iter().map(|e| e.signed_mm).fold(f32::INFINITY, f32::min);
        let common_source = self.common_probes.measure(
            self.source, actual, self.references, self.denominator, self.collider,
        ).map_err(|error| format!("{name}: {error}"))?;
        Ok(VariantMetrics {
            name,
            triangles: actual.tri_count(),
            vertices: actual.vertex_count(),
            denominator: self.denominator,
            estimated_bytes,
            gap_rms_mm: rms(&gaps),
            gap_p95_mm: percentile(&gaps, 0.95),
            normal_error_mean_deg: mean(&norms),
            normal_error_p95_deg: percentile(&norms, 0.95),
            penetration_faces,
            min_signed_clearance_mm,
            plan_ms,
            apply_ms,
            reconstruct_ms,
            total_ms: plan_ms + apply_ms + reconstruct_ms,
            style_topology_matches: self.linear_style_ok
                && seam_valid
                && quality.nonmanifold_edges == 0
                && quality.t_junction_count == 0
                && quality.flipped_or_collapsed_faces == 0,
            t_junction_count: quality.t_junction_count,
            nonmanifold_edges: quality.nonmanifold_edges,
            sliver_triangles: quality.sliver_triangles,
            flipped_or_collapsed_faces: quality.flipped_or_collapsed_faces,
            skin_valid: audit_skin_weights(actual).is_valid(),
            seam_valid,
            max_seam_gap_mm,
            seam_witnesses_checked: self.seam.count(),
            max_physical_level_delta,
            budget_report,
            regions: summarize_regions(&evals),
            common_source,
        })
    }
}

fn check_cross_frame_topology(
    linear: &GeneratedMesh,
    base: &GeneratedMesh,
    seam: &SeamWitness,
    skeleton: &Skeleton,
    poses: &[PoseParams],
) -> Result<CrossFrameTopologyCheck, String> {
    let mut all_indices_identical = linear.indices == base.indices;
    let mut all_vertex_counts_identical = linear.vertex_count() == base.vertex_count();
    let mut max_seam_gap_mm = seam.gap_mm(base)?;
    let mut all_seams_valid =
        SeamWitness::chart_matches(linear, base) && max_seam_gap_mm <= SEAM_ACCEPTANCE_MM;
    for pose in poses {
        let palette = palette_mat4s(&evaluate_pose(skeleton, pose, 0.0));
        let mut posed = base.clone();
        for v in &mut posed.vertices {
            v.position =
                skin_point(Vec3::from_array(v.position), &v.joints, &v.weights, &palette)
                    .to_array();
            if v.position.iter().any(|x| !x.is_finite()) {
                return Err("fixed-plan posed mesh has a non-finite position".into());
            }
        }
        all_indices_identical &= linear.indices == posed.indices;
        all_vertex_counts_identical &= linear.vertex_count() == posed.vertex_count();
        max_seam_gap_mm = max_seam_gap_mm.max(seam.gap_mm(&posed)?);
        all_seams_valid &=
            SeamWitness::chart_matches(linear, &posed) && max_seam_gap_mm <= SEAM_ACCEPTANCE_MM;
    }
    Ok(CrossFrameTopologyCheck {
        poses_checked: poses.len(),
        all_indices_identical,
        all_vertex_counts_identical,
        all_seams_valid,
        max_seam_gap_mm,
        seam_witnesses_checked: seam.count(),
    })
}

fn largest_uniform_level(original: usize, target: usize, max_level: u8) -> u8 {
    let mut best = 0u8;
    for l in 1..=max_level {
        let factor = 1usize << (2 * l);
        if original.saturating_mul(factor) <= target {
            best = l;
        }
    }
    best
}

/// Compare Coarse, Uniform Linear, Uniform + Contact Reconstruct, Adaptive
/// Linear, Adaptive + Contact Reconstruct, and Geometry-Only Adaptive at a
/// shared triangle budget. The contact variants and all contact reconstruction
/// solves are omitted unless requested. Legacy clearance samples face centroids;
/// common-source probes compare corresponding chart locations with fixed area
/// weights. Neither measures a target-gap deviation or projected silhouette.
#[allow(clippy::too_many_arguments)]
pub fn compare_fixed_budget(
    source: &GeneratedMesh,
    body: &GeneratedMesh,
    config: &AdaptiveRefinementConfig,
    representative_posed_meshes: &[&GeneratedMesh],
    strain_reference: Option<Reference>,
    silhouette: &StockingSilhouette,
    toe_cap_faces: Option<&[bool]>,
    cross_frame_skeleton_and_poses: Option<(&Skeleton, &[PoseParams])>,
    limits: SubdivisionLimits,
) -> Result<FixedBudgetComparisonReport, String> {
    let coarse_triangles = source.tri_count();
    config.validate(coarse_triangles)?;
    preflight_build(source, Some(body), config.max_level, limits).map_err(|e| e.to_string())?;
    validate_triangle_mesh(source, "benchmark source")?;
    validate_triangle_mesh(body, "benchmark collider")?;
    let source_weld = physical_vertex_remap(source)?;
    let target_triangles = u32::from(config.target_triangles) as usize;
    let uniform_level = largest_uniform_level(coarse_triangles, target_triangles, config.max_level);

    // Honor the linear planner's output limits before allocating the collider
    // or the coarse/refined benchmark witnesses.
    let t0 = Instant::now();
    let uplan = LinearSubdivisionPlan::new(
        &source.indices,
        source.vertex_count(),
        uniform_level,
        limits,
    )
    .map_err(|e| e.to_string())?;
    let u_plan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let (u_mesh, _) = uplan.apply_pair(source, None).map_err(|e| e.to_string())?;
    let u_apply_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let collider = BodySurface::new(body);
    let lod0_parts = classify_lod0_faces(source, silhouette, toe_cap_faces);
    let fitted_mask = config.contact_reconstruct.then(|| {
        build_fitted_surface_mask(source, silhouette, toe_cap_faces)
    });
    let mut variants = Vec::with_capacity(if config.contact_reconstruct { 6 } else { 4 });

    // Coarse is audited with real identity provenance, including T-junctions.
    {
        let coarse_refs = (0..coarse_triangles)
            .map(|i| ReferenceTriangle {
                source_triangle: i as u32,
                corners: [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
            })
            .collect::<Vec<_>>();
        let audit = VariantAudit::new(
            source, &source_weld, source, &coarse_refs, 1, silhouette, &lod0_parts, &collider,
        )?;
        variants.push(audit.measure("coarse_1x", source, 0, 0, None, 0.0, 0.0, 0.0)?);
    }

    // Uniform linear, with optionally reconstructed positions in the same chart.
    {
        let u_parts = transfer_partitions_refinement(&lod0_parts, uplan.reference_triangles())?;
        let audit = VariantAudit::new(
            source, &source_weld, &u_mesh, uplan.reference_triangles(),
            uplan.denominator(), silhouette, &u_parts, &collider,
        )?;
        let bytes = uplan.stats().estimated_bytes;
        variants.push(audit.measure("uniform_linear", &u_mesh, bytes, 0, None, u_plan_ms, u_apply_ms, 0.0)?);

        if let Some(fitted) = &fitted_mask {
            let t = Instant::now();
            let static_source_clone;
            let static_source = if source.squish_morph_deltas.is_empty() {
                source
            } else {
                static_source_clone = GeneratedMesh {
                    squish_morph_deltas: Vec::new(),
                    ..source.clone()
                };
                &static_source_clone
            };
            let contact = uplan.reconstruct_contact(static_source, body, fitted)
                .map_err(|e| e.to_string())?;
            variants.push(audit.measure(
                "uniform_contact_reconstruct", &contact.mesh, bytes, 0, None,
                u_plan_ms, u_apply_ms, t.elapsed().as_secs_f64() * 1000.0,
            )?);
        }
    }
    drop(u_mesh);
    drop(uplan);

    let full_inputs = AdaptiveSignalInputs {
        body_collider: Some(body),
        contact_gap_m: None,
        representative_posed_meshes,
        external_face_strain: None,
        strain_reference,
        silhouette,
        toe_cap_faces,
    };
    let cross_frame_check = {
        let t = Instant::now();
        let (aplan, _, areport) = AdaptiveSubdivisionPlan::build(source, config, &full_inputs, limits)?;
        let plan_ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        let (linear, _) = aplan.apply_pair(source, None).map_err(|e| e.to_string())?;
        let apply_ms = t.elapsed().as_secs_f64() * 1000.0;
        let parts = transfer_partitions_refinement(&lod0_parts, aplan.reference_triangles())?;
        let audit = VariantAudit::new(
            source, &source_weld, &linear, aplan.reference_triangles(), aplan.denominator(),
            silhouette, &parts, &collider,
        )?;
        let bytes = aplan.stats().estimated_bytes;
        let level_delta = aplan.physical_adjacency_max_level_delta();
        variants.push(audit.measure(
            "adaptive_linear", &linear, bytes, level_delta, Some(areport), plan_ms, apply_ms, 0.0,
        )?);
        let contact = if let Some(fitted) = &fitted_mask {
            let t = Instant::now();
            let surface = aplan.reconstruct_contact(source, body, fitted).map_err(|e| e.to_string())?;
            variants.push(audit.measure(
                "adaptive_contact_reconstruct", &surface.mesh, bytes, level_delta,
                Some(areport), plan_ms, apply_ms, t.elapsed().as_secs_f64() * 1000.0,
            )?);
            Some(surface)
        } else {
            None
        };
        let pose_base = contact.as_ref().map_or(&linear, |surface| &surface.mesh);
        cross_frame_skeleton_and_poses
            .map(|(skeleton, poses)| check_cross_frame_topology(&linear, pose_base, &audit.seam, skeleton, poses))
            .transpose()?
    };

    // Geometry-only adaptive deliberately omits strain; contact, if on, uses
    // the same opt-in solve policy as the full-signal variant.
    let geom_config = AdaptiveRefinementConfig {
        target_triangles: RenderTriangleCount::try_from(target_triangles as u32)
            .map_err(|e| e.to_string())?,
        max_level: config.max_level,
        weights: AdaptiveMetricWeights::geometry_only(),
        zone_multipliers: config.zone_multipliers,
        contact_reconstruct: config.contact_reconstruct,
    };
    let geom_inputs = AdaptiveSignalInputs {
        body_collider: Some(body),
        contact_gap_m: None,
        representative_posed_meshes: &[],
        external_face_strain: None,
        strain_reference: None,
        silhouette,
        toe_cap_faces,
    };
    let t = Instant::now();
    let (gplan, _, greport) = AdaptiveSubdivisionPlan::build(source, &geom_config, &geom_inputs, limits)?;
    let plan_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let (linear, _) = gplan.apply_pair(source, None).map_err(|e| e.to_string())?;
    let apply_ms = t.elapsed().as_secs_f64() * 1000.0;
    let parts = transfer_partitions_refinement(&lod0_parts, gplan.reference_triangles())?;
    let audit = VariantAudit::new(
        source, &source_weld, &linear, gplan.reference_triangles(), gplan.denominator(),
        silhouette, &parts, &collider,
    )?;
    let (contact, reconstruct_ms) = if let Some(fitted) = &fitted_mask {
        let t = Instant::now();
        let surface = gplan.reconstruct_contact(source, body, fitted).map_err(|e| e.to_string())?;
        (Some(surface), t.elapsed().as_secs_f64() * 1000.0)
    } else {
        (None, 0.0)
    };
    let actual = contact.as_ref().map_or(&linear, |surface| &surface.mesh);
    variants.push(audit.measure(
        "adaptive_geometry_only", actual, gplan.stats().estimated_bytes,
        gplan.physical_adjacency_max_level_delta(), Some(greport), plan_ms, apply_ms, reconstruct_ms,
    )?);

    Ok(FixedBudgetComparisonReport {
        coarse_triangles,
        target_triangles,
        uniform_level,
        variants,
        cross_frame_check,
    })
}
