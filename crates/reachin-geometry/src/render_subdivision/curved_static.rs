//! Fail-closed reconstruction of a static, already-fitted bilateral LOD0.
//! The linear source topology proof stays separate from the displaced geometry.
use super::{LinearSubdivisionPlan, build_fitted_surface_mask, reconstruct_contact_from_refined};
use crate::{
    GarmentVertex, GeneratedMesh,
    attribute_consistency::{MaterialPartition, classify_lod0_faces},
    conformal_clearance::BodySurface,
    mesher::{AssetProvenance, bind_leg},
    style_topology::{StyleTopology, inspect_subdivision_style_topology},
    toe_closure::{ClosureStatus, ConstructorSide},
    toe_contact_audit::validate_toe_surface_displacement,
};
use glam::DVec3;
use reachin_body::LegSide;
use reachin_core::{CutType, StockingSilhouette};
use serde::Serialize;

const MIN_SKIN_GAP_M: f64 = 0.0001;
const MAX_MOVE_M: f64 = 0.00049;

#[derive(Debug, Serialize)]
pub struct GapStats {
    pub rms_m: f64,
    pub p50_m: f64,
    pub p95_m: f64,
}

impl GapStats {
    fn new(mut samples: Vec<f64>) -> Self {
        let n = samples.len();
        assert!(n > 0);
        let rms_m = (samples.iter().map(|d| d * d).sum::<f64>() / n as f64).sqrt();
        samples.sort_unstable_by(f64::total_cmp);
        let percentile = |p: usize| samples[(n * p).div_ceil(100) - 1];
        Self {
            rms_m,
            p50_m: percentile(50),
            p95_m: percentile(95),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct CurvedRenderReport {
    pub eligible_source_triangles: usize,
    pub protected_render_vertices: usize,
    pub free_samples: usize,
    pub moved_samples: usize,
    pub rejected_samples: usize,
    pub changed_triangles: usize,
    pub max_move_m: f64,
    pub gap_target_rms_before_m: f64,
    pub gap_target_rms_after_m: f64,
    pub min_projected_area_ratio: f64,
    pub sampled_min_skin_clearance_m: f64,
    pub paired_centroids: usize,
    pub garment_to_body_linear: GapStats,
    pub garment_to_body_curved: GapStats,
    pub body_to_garment_linear: GapStats,
    pub body_to_garment_curved: GapStats,
}

pub struct CurvedRenderSurface {
    pub mesh: GeneratedMesh,
    /// Proven on the undeformed dyadic baseline, inherited by the checked surface.
    pub topology: StyleTopology,
    pub report: CurvedRenderReport,
}

fn same_bits<const N: usize>(a: [f32; N], b: [f32; N]) -> bool {
    a.map(f32::to_bits) == b.map(f32::to_bits)
}

fn immutable(a: &GarmentVertex, b: &GarmentVertex) -> bool {
    same_bits(a.uv, b.uv)
        && same_bits(a.tangent, b.tangent)
        && a.s_param.to_bits() == b.s_param.to_bits()
        && a.stretch.to_bits() == b.stretch.to_bits()
        && a.joints == b.joints
        && same_bits(a.weights, b.weights)
}

fn closed_cap_witness(source: &GeneratedMesh, provenance: &AssetProvenance) -> bool {
    let cap = &provenance.lod0_toe_cap_faces;
    let closure = &provenance.toe_closure;
    if cap.len() != source.tri_count()
        || closure.status != ClosureStatus::ObservedRidge
        || !closure.missing_constructor_sides.is_empty()
    {
        return false;
    }
    [ConstructorSide::PositiveX, ConstructorSide::NegativeX]
        .into_iter()
        .all(|side| {
            closure.ridges.iter().any(|ridge| {
                ridge.side == side
                    && ridge.source_chain_edges_present
                    && ridge.lods[0].exact_edge_pairs > 0
            })
        })
        && [LegSide::Left, LegSide::Right].into_iter().all(|side| {
            source
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .zip(cap)
                .any(|(face, &marked)| {
                    marked && face.iter().all(|&i| bind_leg(&source.vertices[i as usize]) == Some(side))
                })
        })
}

impl LinearSubdivisionPlan {
    /// Reconstruct only interior calf/knee midpoints of a neutral closed pair.
    /// Caller provides the matching constructor provenance and bind-space body.
    /// Never use this static receipt as a posed or whole-garment clearance guarantee.
    pub fn reconstruct_closed_calf_knee(
        &self,
        source: &GeneratedMesh,
        body: &GeneratedMesh,
        silhouette: &StockingSilhouette,
        provenance: &AssetProvenance,
    ) -> Result<CurvedRenderSurface, String> {
        if self.denominator != 2
            || silhouette.cut_type != CutType::Pantyhose
            || silhouette.open_toe
            || silhouette.thigh_squish != 0.0
        {
            return Err("curved render surface requires closed neutral pantyhose at 4x".into());
        }
        // apply_pair checks source arrays and indices before caps or masks are read.
        let (linear, _) = self.apply_pair(source, None).map_err(|e| e.to_string())?;
        if (!source.squish_morph_deltas.is_empty()
            && source.squish_morph_deltas.len() != source.vertex_count())
            || source.squish_morph_deltas.iter().flatten().any(|&x| x != 0.0)
        {
            return Err("curved render surface cannot discard an actual morph".into());
        }
        if !closed_cap_witness(source, provenance) {
            return Err("curved render surface requires bilateral retained toe-cap provenance".into());
        }
        let topology = inspect_subdivision_style_topology(source, &linear, self, silhouette)?;
        let cap = Some(provenance.lod0_toe_cap_faces.as_slice());
        let mut fitted = build_fitted_surface_mask(source, silhouette, cap);
        for ((keep, partition), face) in fitted.iter_mut()
            .zip(classify_lod0_faces(source, silhouette, cap))
            .zip(source.indices.as_chunks::<3>().0)
        {
            *keep &= matches!(partition, MaterialPartition::Calf | MaterialPartition::Knee)
                && face.iter().all(|&i| (0.28..0.58).contains(&source.vertices[i as usize].s_param));
        }
        let mut locked = vec![false; linear.vertex_count()];
        locked[..source.vertex_count()].fill(true);
        for (&face, reference) in linear.indices.as_chunks::<3>().0.iter().zip(&self.references) {
            if !fitted[reference.source_triangle as usize] {
                for i in face {
                    locked[i as usize] = true;
                }
            }
        }
        // Only the internal solver views can omit the already checked zero deltas.
        let mut private_source = source.clone();
        private_source.squish_morph_deltas.clear();
        let mut private_linear = linear.clone();
        private_linear.squish_morph_deltas.clear();
        let solved = reconstruct_contact_from_refined(
            &private_source, body, &fitted, private_linear,
            self.denominator, &self.samples, &self.references,
        ).map_err(|e| e.to_string())?;
        let mut mesh = solved.mesh;
        let solve = solved.report;
        if solve.moved_samples == 0 || !solve.gap_rms_after_m.is_finite()
            || solve.gap_rms_after_m >= solve.gap_rms_before_m
        {
            return Err("curved render surface refused: no displaced, improved fit".into());
        }
        if mesh.indices != linear.indices || mesh.quads != linear.quads
            || mesh.vertex_count() != linear.vertex_count()
        {
            return Err("curved render surface changed dyadic ancestry".into());
        }
        let mut moved = 0;
        for (i, (a, b)) in linear.vertices.iter().zip(&mesh.vertices).enumerate() {
            let point_unchanged = same_bits(a.position, b.position);
            let frame_unchanged = same_bits(a.normal, b.normal);
            let n = DVec3::from(b.normal.map(f64::from));
            if !immutable(a, b) || !n.is_finite() || (n.length_squared() - 1.0).abs() > 1e-5
                || (locked[i] && !point_unchanged) || (point_unchanged && !frame_unchanged)
            {
                return Err(format!("curved render surface protection/attribute violation at {i}"));
            }
            if !point_unchanged {
                let p = DVec3::from(a.position.map(f64::from));
                let q = DVec3::from(b.position.map(f64::from));
                let delta = q - p;
                let axis = DVec3::from(a.normal.map(f64::from)).normalize();
                let rounding = f64::from(f32::EPSILON) * q.abs().length();
                if !q.is_finite() || delta.length() > MAX_MOVE_M
                    || (delta - axis * delta.dot(axis)).length() > rounding
                {
                    return Err(format!("curved render surface off-normal or over trust radius at {i}"));
                }
                moved += 1;
            }
        }
        if moved != solve.moved_samples {
            return Err("curved render surface moved count does not match solver receipt".into());
        }
        // Independent same-topology synchronous body sweep and final incident
        // and nonincident garment checks. This does not certify unchanged faces.
        let guard = validate_toe_surface_displacement(&linear, &mesh, body, &[], MIN_SKIN_GAP_M, 0.0)?;
        if !guard.passed || guard.min_projected_area_ratio < 0.9 {
            return Err(format!("curved render surface displacement refused: {:?}", guard.rejection_reasons));
        }
        let linear_shell = BodySurface::new(&linear);
        let curved_shell = BodySurface::new(&mesh);
        let body_surface = BodySurface::new(body);
        let mut pair: [Vec<f64>; 4] = std::array::from_fn(|_| Vec::new());
        for (&face, r) in linear.indices.as_chunks::<3>().0.iter().zip(&self.references) {
            if !fitted[r.source_triangle as usize] {
                continue;
            }
            let center = |m: &GeneratedMesh| face.iter()
                .map(|&i| DVec3::from(m.vertices[i as usize].position.map(f64::from)))
                .sum::<DVec3>() / 3.0;
            let a = center(&linear);
            let b = center(&mesh);
            let body_anchor = body_surface.closest(a).0;
            pair[0].push(a.distance(body_anchor));
            pair[1].push(b.distance(body_surface.closest(b).0));
            pair[2].push(body_anchor.distance(linear_shell.closest(body_anchor).0));
            pair[3].push(body_anchor.distance(curved_shell.closest(body_anchor).0));
        }
        if pair[0].is_empty() || pair.iter().flatten().any(|x| !x.is_finite()) {
            return Err("curved render surface missing finite paired coverage".into());
        }
        let paired_centroids = pair[0].len();
        let [garment_to_body_linear, garment_to_body_curved, body_to_garment_linear, body_to_garment_curved] =
            pair.map(GapStats::new);
        mesh.squish_morph_deltas = linear.squish_morph_deltas;
        Ok(CurvedRenderSurface {
            mesh,
            topology,
            report: CurvedRenderReport {
                eligible_source_triangles: fitted.iter().filter(|&&x| x).count(),
                protected_render_vertices: locked.iter().filter(|&&x| x).count(),
                free_samples: solve.free_samples,
                moved_samples: moved,
                rejected_samples: solve.rejected_samples,
                changed_triangles: guard.changed_triangles,
                max_move_m: solve.max_move_m,
                gap_target_rms_before_m: solve.gap_rms_before_m,
                gap_target_rms_after_m: solve.gap_rms_after_m,
                min_projected_area_ratio: guard.min_projected_area_ratio,
                sampled_min_skin_clearance_m: guard.sampled_min_skin_clearance_m.ok_or("missing skin samples")?,
                paired_centroids,
                garment_to_body_linear,
                garment_to_body_curved,
                body_to_garment_linear,
                body_to_garment_curved,
            },
        })
    }
}
