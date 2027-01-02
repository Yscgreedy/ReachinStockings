//! Fail-closed reconstruction of a static, already-fitted bilateral LOD0.
//! The linear source topology proof stays separate from the displaced geometry.
use super::{LinearSubdivisionPlan, build_fitted_surface_mask, reconstruct_contact_from_refined};
use crate::{
    GarmentVertex, GeneratedMesh,
    attribute_consistency::{MaterialPartition, classify_lod0_faces},
    conformal_clearance::BodySurface,
    mesher::{AssetProvenance, bind_leg},
    style_topology::{StyleTopology, inspect_subdivision_style_topology},
    toe_closure::{CapSourceWitness, ClosureStatus, ConstructorSide},
    toe_contact_audit::validate_toe_surface_displacement,
};
use glam::DVec3;
use reachin_body::LegSide;
use reachin_core::{CutType, StockingSilhouette};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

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
    let Some(witness) = &provenance.cap_source else {
        return false;
    };
    if cap.len() != source.tri_count()
        || witness.sides.len() != source.vertex_count()
        || witness.source_snapshot != CapSourceWitness::snapshot(source)
        || closure.status != ClosureStatus::ObservedRidge
        || !closure.missing_constructor_sides.is_empty()
        || closure.ridges.len() != 2
    {
        return false;
    }
    for (&face, &marked) in source.indices.as_chunks::<3>().0.iter().zip(cap) {
        if marked != face.iter().any(|&i| witness.sides[i as usize].is_some()) {
            return false;
        }
    }
    [
        (ConstructorSide::PositiveX, LegSide::Left),
        (ConstructorSide::NegativeX, LegSide::Right),
    ]
    .into_iter()
    .all(|(side, leg)| {
        let Some(ridge) = closure.ridges.iter().find(|ridge| ridge.side == side) else {
            return false;
        };
        let lod = &ridge.lods[0];
        if !ridge.source_chain_edges_present
            || lod.points.len() != ridge.source_vertices.len()
            || lod.points.len() < 3
            || lod.exact_edge_pairs == 0
            || lod.points.iter().zip(&ridge.source_vertices).any(|(point, &id)| {
                point.source_vertex != id || point.exact_vertices.iter().any(|&i| {
                    source.vertices.get(i as usize).and_then(bind_leg) != Some(leg)
                })
            })
        {
            return false;
        }
        let incident_edges: BTreeSet<_> = source.indices.as_chunks::<3>().0.iter()
            .zip(cap)
            .filter(|(face, marked)| **marked
                && face.iter().any(|&i| witness.sides[i as usize] == Some(side))
                && face.iter().all(|&i| bind_leg(&source.vertices[i as usize]) == Some(leg)))
            .flat_map(|(&[a, b, c], _)| [super::edge(a, b), super::edge(b, c), super::edge(c, a)])
            .collect();
        // Ridge endpoints can be original cut-loop corners rather than new
        // cap points. Prove at least one actual consecutive retained ridge
        // pair on the same-side marked cap surface, not a detached counter.
        lod.points.windows(2).any(|pair| pair[0].exact_vertices.iter().any(|&a| {
            pair[1].exact_vertices.iter().any(|&b| a != b
                && (witness.sides[a as usize] == Some(side) || witness.sides[b as usize] == Some(side))
                && incident_edges.contains(&super::edge(a,b)))
        }))
    })
}

fn locked_render_vertices(plan: &LinearSubdivisionPlan, source: &GeneratedMesh,
                          linear: &GeneratedMesh, fitted: &[bool]) -> Vec<bool> {
    let mut locked = vec![false; linear.vertex_count()];
    locked[..source.vertex_count()].fill(true);
    for (&face, reference) in linear.indices.as_chunks::<3>().0.iter().zip(&plan.references) {
        if !fitted[reference.source_triangle as usize] {
            for i in face {
                locked[i as usize] = true;
            }
        }
    }
    // At the explicit 4× level every added sample is a raw-edge midpoint.
    // Lock split chart copies and open/non-manifold edges separately from
    // the solver. A seam does not need exactly coincident positions to lock.
    let mut incidence = BTreeMap::new();
    for &[a, b, c] in source.indices.as_chunks::<3>().0 {
        for key in [super::edge(a,b), super::edge(b,c), super::edge(c,a)] {
            *incidence.entry(key).or_insert(0usize) += 1;
        }
    }
    for (i, sample) in plan.samples.iter().enumerate() {
        if incidence.get(&super::edge(sample.vertices[0], sample.vertices[1])) != Some(&2) {
            locked[source.vertex_count() + i] = true;
        }
    }
    locked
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
        let locked = locked_render_vertices(self, source, &linear, &fitted);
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


#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate_stocking_assets_with_provenance;
    use reachin_body::BodySource;
    use reachin_core::{BuiltinMannequin, Recipe};
    use bytemuck::Zeroable;

    #[test]
    fn contact_render_surface_rejects_relocated_cap_mask_and_foreign_source() {
        let mut r = Recipe::default();
        r.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
        r.silhouette.cut_type = CutType::Pantyhose;
        r.silhouette.s_end = 0.90;
        r.silhouette.thigh_squish = 0.0;
        r.silhouette.open_toe = false;
        let body = BodySource::Bundled(r.pose.mannequin).load().unwrap();
        let (assets, original) = generate_stocking_assets_with_provenance(&r, body.as_ref());
        let source = assets.lod0;
        assert!(closed_cap_witness(&source, &original));

        let mut wrong = original.clone();
        wrong.lod0_toe_cap_faces.fill(false);
        for side in [LegSide::Left, LegSide::Right] {
            let face_id = source.indices.as_chunks::<3>().0.iter().position(|face| {
                face.iter().all(|&i| {
                    let v = &source.vertices[i as usize];
                    (0.60..0.80).contains(&v.s_param) && bind_leg(v) == Some(side)
                })
            }).unwrap();
            wrong.lod0_toe_cap_faces[face_id] = true;
        }
        assert_eq!(wrong.lod0_toe_cap_faces.len(), original.lod0_toe_cap_faces.len());
        assert!(!closed_cap_witness(&source, &wrong));
        let mut altered = source.clone();
        altered.vertices[0].position[1] += 0.00001;
        assert!(!closed_cap_witness(&altered, &original));
        let mut altered_ridge = original.clone();
        // Old implementation trusted exact_edge_pairs while ignoring the mapping.
        for point in &mut altered_ridge.toe_closure.ridges[0].lods[0].points {
            point.exact_vertices.clear();
        }
        assert!(!closed_cap_witness(&source, &altered_ridge));
    }

    #[test]
    fn contact_render_surface_locks_submicrometre_split_chart_midpoints() {
        let vertices = [
            [0.0,0.0,0.0], [1.0,0.0,0.0], [0.0,1.0,0.0],
            [0.0,0.0,0.0000005], [1.0,0.0,0.0000005], [1.0,-1.0,0.0],
        ].into_iter().enumerate().map(|(i, position)| GarmentVertex {
            position, normal: [0.0,0.0,1.0], uv: [position[0],position[1]],
            joints: [i as u16,0,0,0], weights: [1.0,0.0,0.0,0.0], ..GarmentVertex::zeroed()
        }).collect::<Vec<_>>();
        let source = GeneratedMesh {
            name: "split-chart".into(), vertices, quads: vec![], indices: vec![0,1,2,4,3,5],
            squish_morph_deltas: vec![],
        };
        let plan = LinearSubdivisionPlan::new(&source.indices, source.vertex_count(), 1, Default::default()).unwrap();
        let linear = plan.apply_pair(&source, None).unwrap().0;
        let locked = locked_render_vertices(&plan, &source, &linear, &[true; 2]);
        let midpoints: Vec<_> = plan.samples.iter().enumerate().filter_map(|(i, sample)| {
            matches!(super::super::edge(sample.vertices[0],sample.vertices[1]),[0,1]|[3,4])
                .then_some(source.vertex_count() + i)
        }).collect();
        assert_eq!(midpoints.len(), 2);
        assert_ne!(linear.vertices[midpoints[0]].position, linear.vertices[midpoints[1]].position);
        assert!(midpoints.into_iter().all(|i| locked[i]));
    }
}
