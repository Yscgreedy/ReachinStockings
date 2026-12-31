//! Fixed-budget comparison benchmark for Issue #113 adaptive refinement.
//!
//! Evaluates Coarse (1x), Uniform Linear, Uniform + Contact Reconstruct,
//! Adaptive Linear, Adaptive + Contact Reconstruct, and Geometry-Only Adaptive
//! under a common triangle budget. Reports geometric clearance, normal error,
//! penetration, wall times, memory estimates, per-partition breakdowns, #111
//! topology/quality/skin/seam audits, and cross-frame topology invariance.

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
    AdaptiveSignalInputs, AdaptiveSubdivisionPlan, partition_name, percentile,
};
use crate::{
    GeneratedMesh,
    attribute_consistency::{
        AdaptiveQualityAudit, MaterialPartition, audit_adaptive_mesh_quality, audit_seams,
        audit_skin_weights, classify_lod0_faces, transfer_partitions_refinement,
    },
    conformal_clearance::BodySurface,
    render_subdivision::{
        LinearSubdivisionPlan, ReferenceTriangle, SubdivisionLimits, build_fitted_surface_mask,
    },
    skin_palette::{palette_mat4s, skin_point},
    style_topology::inspect_refinement_style_topology,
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
    pub max_seam_gap_mm: f32,
    pub max_physical_level_delta: u8,
    pub budget_report: Option<AdaptiveBudgetReport>,
    pub regions: Vec<RegionMetrics>,
}

/// Cross-frame topology invariance check across posed deformations.
#[derive(Debug, Clone, Serialize)]
pub struct CrossFrameTopologyCheck {
    pub poses_checked: usize,
    pub all_indices_identical: bool,
    pub all_vertex_counts_identical: bool,
    pub all_seams_valid: bool,
    pub max_seam_gap_mm: f32,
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

struct Audits {
    style_ok: bool,
    quality: Option<AdaptiveQualityAudit>,
    skin_ok: bool,
    seam_ok: bool,
    max_seam_gap_mm: f32,
}

fn run_audits(
    source: &GeneratedMesh,
    refined: &GeneratedMesh,
    references: Option<&[ReferenceTriangle]>,
    denominator: u8,
    silhouette: &StockingSilhouette,
) -> Audits {
    let style_ok = match references {
        Some(refs) if denominator > 1 => {
            inspect_refinement_style_topology(source, refined, refs, denominator, silhouette)
                .map(|t| t.matches_style())
                .unwrap_or(false)
        }
        _ => true,
    };
    let quality = references.and_then(|refs| audit_adaptive_mesh_quality(source, refined, refs).ok());
    let skin_ok = audit_skin_weights(refined).is_valid();
    let (seam_ok, max_seam_gap_mm) = match audit_seams(refined, refined) {
        Ok(s) => (s.is_valid(0.05), s.max_seam_gap_mm),
        Err(_) => (false, f32::NAN),
    };
    Audits {
        style_ok,
        quality,
        skin_ok,
        seam_ok,
        max_seam_gap_mm,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_variant(
    name: &'static str,
    source: &GeneratedMesh,
    refined: &GeneratedMesh,
    parts: &[MaterialPartition],
    collider: &BodySurface,
    references: Option<&[ReferenceTriangle]>,
    denominator: u8,
    estimated_bytes: usize,
    max_physical_level_delta: u8,
    budget_report: Option<AdaptiveBudgetReport>,
    silhouette: &StockingSilhouette,
    plan_ms: f64,
    apply_ms: f64,
    reconstruct_ms: f64,
) -> VariantMetrics {
    let evals = evaluate_faces(refined, parts, collider);
    let gaps: Vec<f32> = evals.iter().map(|e| e.gap_err_mm).collect();
    let norms: Vec<f32> = evals.iter().map(|e| e.normal_err_deg).collect();
    let penetration_faces = evals.iter().filter(|e| e.penetrates).count();
    let min_signed_clearance_mm = evals
        .iter()
        .map(|e| e.signed_mm)
        .fold(f32::INFINITY, f32::min);
    let audits = run_audits(source, refined, references, denominator, silhouette);
    let (t_j, nonman, slivers, flipped) = audits
        .quality
        .map(|q| {
            (
                q.t_junction_count,
                q.nonmanifold_edges,
                q.sliver_triangles,
                q.flipped_or_collapsed_faces,
            )
        })
        .unwrap_or((0, 0, 0, 0));

    VariantMetrics {
        name,
        triangles: refined.tri_count(),
        vertices: refined.vertex_count(),
        denominator,
        estimated_bytes,
        gap_rms_mm: rms(&gaps),
        gap_p95_mm: percentile(&gaps, 0.95),
        normal_error_mean_deg: mean(&norms),
        normal_error_p95_deg: percentile(&norms, 0.95),
        penetration_faces,
        min_signed_clearance_mm: if min_signed_clearance_mm.is_finite() {
            min_signed_clearance_mm
        } else {
            0.0
        },
        plan_ms,
        apply_ms,
        reconstruct_ms,
        total_ms: plan_ms + apply_ms + reconstruct_ms,
        style_topology_matches: audits.style_ok,
        t_junction_count: t_j,
        nonmanifold_edges: nonman,
        sliver_triangles: slivers,
        flipped_or_collapsed_faces: flipped,
        skin_valid: audits.skin_ok,
        seam_valid: audits.seam_ok,
        max_seam_gap_mm: audits.max_seam_gap_mm,
        max_physical_level_delta,
        budget_report,
        regions: summarize_regions(&evals),
    }
}

fn check_cross_frame_topology(
    refined: &GeneratedMesh,
    skeleton: &Skeleton,
    poses: &[PoseParams],
) -> CrossFrameTopologyCheck {
    let base_indices = &refined.indices;
    let base_verts = refined.vertex_count();
    let mut all_indices_identical = true;
    let mut all_vertex_counts_identical = true;
    let mut all_seams_valid = true;
    let mut max_seam_gap_mm = 0.0_f32;
    for pose in poses {
        let palette = palette_mat4s(&evaluate_pose(skeleton, pose, 0.0));
        let mut posed = refined.clone();
        for v in &mut posed.vertices {
            v.position =
                skin_point(Vec3::from_array(v.position), &v.joints, &v.weights, &palette)
                    .to_array();
        }
        if posed.indices != *base_indices {
            all_indices_identical = false;
        }
        if posed.vertex_count() != base_verts {
            all_vertex_counts_identical = false;
        }
        match audit_seams(refined, &posed) {
            Ok(audit) => {
                max_seam_gap_mm = max_seam_gap_mm.max(audit.max_seam_gap_mm);
                if !audit.is_valid(0.05) {
                    all_seams_valid = false;
                }
            }
            Err(_) => {
                all_seams_valid = false;
            }
        }
    }
    CrossFrameTopologyCheck {
        poses_checked: poses.len(),
        all_indices_identical,
        all_vertex_counts_identical,
        all_seams_valid,
        max_seam_gap_mm,
    }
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
/// shared triangle budget.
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
    let target_triangles = u32::from(config.target_triangles) as usize;
    let uniform_level = largest_uniform_level(coarse_triangles, target_triangles, config.max_level);

    let collider = BodySurface::new(body);
    let lod0_parts = classify_lod0_faces(source, silhouette, toe_cap_faces);
    let fitted_mask = build_fitted_surface_mask(source, silhouette, toe_cap_faces);

    let mut variants = Vec::with_capacity(6);

    // 1. Coarse (1x)
    variants.push(build_variant(
        "coarse_1x",
        source,
        source,
        &lod0_parts,
        &collider,
        None,
        1,
        0,
        0,
        None,
        silhouette,
        0.0,
        0.0,
        0.0,
    ));

    // 2. Uniform Linear & 3. Uniform + Contact Reconstruct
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
    let u_parts = transfer_partitions_refinement(&lod0_parts, uplan.reference_triangles())?;

    variants.push(build_variant(
        "uniform_linear",
        source,
        &u_mesh,
        &u_parts,
        &collider,
        Some(uplan.reference_triangles()),
        uplan.denominator(),
        uplan.stats().estimated_bytes,
        0,
        None,
        silhouette,
        u_plan_ms,
        u_apply_ms,
        0.0,
    ));

    let t2 = Instant::now();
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
    let u_contact = uplan
        .reconstruct_contact(static_source, body, &fitted_mask)
        .map_err(|e| e.to_string())?;
    let u_recon_ms = t2.elapsed().as_secs_f64() * 1000.0;

    variants.push(build_variant(
        "uniform_contact_reconstruct",
        source,
        &u_contact.mesh,
        &u_parts,
        &collider,
        Some(uplan.reference_triangles()),
        uplan.denominator(),
        uplan.stats().estimated_bytes,
        0,
        None,
        silhouette,
        u_plan_ms,
        u_apply_ms,
        u_recon_ms,
    ));

    // 4. Adaptive Linear & 5. Adaptive + Contact Reconstruct
    let full_inputs = AdaptiveSignalInputs {
        body_collider: Some(body),
        contact_gap_m: None,
        representative_posed_meshes,
        external_face_strain: None,
        strain_reference,
        silhouette,
        toe_cap_faces,
    };
    let t3 = Instant::now();
    let (aplan, _amap, areport) =
        AdaptiveSubdivisionPlan::build(source, config, &full_inputs, limits)?;
    let a_plan_ms = t3.elapsed().as_secs_f64() * 1000.0;

    let t4 = Instant::now();
    let (a_mesh, _) = aplan.apply_pair(source, None).map_err(|e| e.to_string())?;
    let a_apply_ms = t4.elapsed().as_secs_f64() * 1000.0;
    let a_parts = transfer_partitions_refinement(&lod0_parts, aplan.reference_triangles())?;

    variants.push(build_variant(
        "adaptive_linear",
        source,
        &a_mesh,
        &a_parts,
        &collider,
        Some(aplan.reference_triangles()),
        aplan.denominator(),
        aplan.stats().estimated_bytes,
        aplan.physical_adjacency_max_level_delta(),
        Some(areport),
        silhouette,
        a_plan_ms,
        a_apply_ms,
        0.0,
    ));

    let t5 = Instant::now();
    let a_contact = aplan
        .reconstruct_contact(source, body, &fitted_mask)
        .map_err(|e| e.to_string())?;
    let a_recon_ms = t5.elapsed().as_secs_f64() * 1000.0;

    variants.push(build_variant(
        "adaptive_contact_reconstruct",
        source,
        &a_contact.mesh,
        &a_parts,
        &collider,
        Some(aplan.reference_triangles()),
        aplan.denominator(),
        aplan.stats().estimated_bytes,
        aplan.physical_adjacency_max_level_delta(),
        Some(areport),
        silhouette,
        a_plan_ms,
        a_apply_ms,
        a_recon_ms,
    ));

    // 6. Geometry-Only Adaptive (no strain inputs)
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
    let t6 = Instant::now();
    let (gplan, _gmap, greport) =
        AdaptiveSubdivisionPlan::build(source, &geom_config, &geom_inputs, limits)?;
    let g_plan_ms = t6.elapsed().as_secs_f64() * 1000.0;

    let t7 = Instant::now();
    let (g_mesh, _) = gplan.apply_pair(source, None).map_err(|e| e.to_string())?;
    let g_apply_ms = t7.elapsed().as_secs_f64() * 1000.0;
    let g_parts = transfer_partitions_refinement(&lod0_parts, gplan.reference_triangles())?;

    let t8 = Instant::now();
    let g_contact = gplan
        .reconstruct_contact(source, body, &fitted_mask)
        .map_err(|e| e.to_string())?;
    let g_recon_ms = t8.elapsed().as_secs_f64() * 1000.0;

    let g_final = if geom_config.contact_reconstruct {
        &g_contact.mesh
    } else {
        &g_mesh
    };
    variants.push(build_variant(
        "adaptive_geometry_only",
        source,
        g_final,
        &g_parts,
        &collider,
        Some(gplan.reference_triangles()),
        gplan.denominator(),
        gplan.stats().estimated_bytes,
        gplan.physical_adjacency_max_level_delta(),
        Some(greport),
        silhouette,
        g_plan_ms,
        g_apply_ms,
        if geom_config.contact_reconstruct {
            g_recon_ms
        } else {
            0.0
        },
    ));

    let cross_frame_check = cross_frame_skeleton_and_poses
        .map(|(skeleton, poses)| check_cross_frame_topology(&a_contact.mesh, skeleton, poses));

    Ok(FixedBudgetComparisonReport {
        coarse_triangles,
        target_triangles,
        uniform_level,
        variants,
        cross_frame_check,
    })
}
