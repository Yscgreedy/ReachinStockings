//! Per-face adaptive error field: rest curvature, body-contact distance and
//! representative-pose strain, robustly normalised and priority-weighted.

use std::collections::VecDeque;

use glam::{DVec3, Vec2, Vec3};
use reachin_core::{
    StockingSilhouette,
    adaptive_refinement::{
        AdaptiveMetricWeights, AdaptivePriorityMultipliers, AdaptiveRefinementConfig,
    },
    strain::Reference,
};
use serde::Serialize;

use super::{PhysicalAdjacency, percentile, plan::preflight_build};
use crate::{
    GeneratedMesh,
    attribute_consistency::{MaterialPartition, classify_lod0_faces},
    conformal_clearance::BodySurface,
    render_subdivision::{SubdivisionLimits, check_source_mesh},
    strain,
};

/// Normalisation ceiling relative to the 95th percentile.
const NORM_CLAMP: f32 = 2.0;
const NORM_FLOOR: f32 = 1e-6;
const FAR: u8 = u8::MAX;

/// Error terms and the assigned subdivision level for one coarse face.
#[derive(Debug, Clone, Serialize)]
pub struct FaceErrorSample {
    pub face_index: u32,
    pub partition: &'static str,
    pub is_transition_zone: bool,
    pub curvature_raw: f32,
    pub contact_raw: f32,
    pub strain_raw: f32,
    pub curvature_norm: f32,
    pub contact_norm: f32,
    pub strain_norm: f32,
    pub zone_multiplier: f32,
    pub combined_error: f32,
    pub assigned_level: u8,
}

/// Complete per-face error field plus which optional inputs were consumed.
#[derive(Debug, Clone, Serialize)]
pub struct AdaptiveErrorMap {
    pub face_count: usize,
    pub weights: AdaptiveMetricWeights,
    pub zone_multipliers: AdaptivePriorityMultipliers,
    pub used_contact_input: bool,
    pub used_strain_input: bool,
    pub faces: Vec<FaceErrorSample>,
}

/// Optional signal sources. Missing inputs degrade to geometry-only mode.
pub struct AdaptiveSignalInputs<'a> {
    /// Oriented body collider in the same space as `source`.
    pub body_collider: Option<&'a GeneratedMesh>,
    /// Optional finite per-source-vertex contact lift/gap (metres); the signal uses its magnitude.
    pub contact_gap_m: Option<&'a [f32]>,
    /// Posed copies of the source (same indices and vertex count).
    pub representative_posed_meshes: &'a [&'a GeneratedMesh],
    /// Optional precomputed finite, non-negative per-face strain magnitude.
    pub external_face_strain: Option<&'a [f32]>,
    pub strain_reference: Option<Reference>,
    pub silhouette: &'a StockingSilhouette,
    pub toe_cap_faces: Option<&'a [bool]>,
}

/// Stable label for a material partition.
pub fn partition_name(part: MaterialPartition) -> &'static str {
    match part {
        MaterialPartition::ToeBox => "toe_box",
        MaterialPartition::Heel => "heel",
        MaterialPartition::Foot => "foot",
        MaterialPartition::Ankle => "ankle",
        MaterialPartition::Calf => "calf",
        MaterialPartition::Knee => "knee",
        MaterialPartition::Shaft => "shaft",
        MaterialPartition::Welt => "welt",
        MaterialPartition::Waist => "waist",
    }
}

/// Check public adaptive inputs before indexing geometry or building a BVH.
/// A body collider need not carry the source garment's render attributes.
pub(super) fn validate_triangle_mesh(mesh: &GeneratedMesh, role: &str) -> Result<(), String> {
    if mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3) {
        return Err(format!("{role} requires non-empty triangle indices"));
    }
    for (i, v) in mesh.vertices.iter().enumerate() {
        if v.position.iter().any(|x| !x.is_finite()) {
            return Err(format!("{role} vertex {i} has a non-finite position"));
        }
    }
    for (i, &[a, b, c]) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        if [a, b, c].into_iter().any(|vertex| vertex as usize >= mesh.vertex_count()) {
            return Err(format!("{role} triangle {i} references a missing vertex"));
        }
        if a == b || b == c || c == a {
            return Err(format!("{role} triangle {i} repeats a corner"));
        }
        let [a, b, c] = [a, b, c].map(|vertex| {
            DVec3::from_array(mesh.vertices[vertex as usize].position.map(f64::from))
        });
        if (b - a).cross(c - a) == DVec3::ZERO {
            return Err(format!("{role} triangle {i} is degenerate"));
        }
    }
    Ok(())
}

fn pos(mesh: &GeneratedMesh, i: u32) -> Vec3 {
    Vec3::from_array(mesh.vertices[i as usize].position)
}

fn corner_positions(mesh: &GeneratedMesh, tri: [u32; 3]) -> [Vec3; 3] {
    tri.map(|i| pos(mesh, i))
}

fn face_normals(mesh: &GeneratedMesh) -> Vec<Vec3> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&tri| {
            let [a, b, c] = corner_positions(mesh, tri);
            (b - a).cross(c - a).normalize_or_zero()
        })
        .collect()
}

fn curvature_signal(mesh: &GeneratedMesh, adj: &PhysicalAdjacency) -> Vec<f32> {
    let normals = face_normals(mesh);
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .map(|(f, tri)| {
            let nf = normals[f];
            if nf == Vec3::ZERO {
                return 0.0;
            }
            let (mut max, mut sum, mut count) = (0.0_f32, 0.0_f32, 0u32);
            for g in adj.all(f) {
                let ng = normals[g as usize];
                if ng != Vec3::ZERO {
                    let d = (1.0 - nf.dot(ng)).max(0.0);
                    max = max.max(d);
                    sum += d;
                    count += 1;
                }
            }
            let dihedral = if count > 0 { 0.5 * (max + sum / count as f32) } else { 0.0 };
            let vn = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].normal).normalize_or_zero());
            let mean = (vn[0] + vn[1] + vn[2]).normalize_or_zero();
            let spread = if mean == Vec3::ZERO {
                0.0
            } else {
                vn.iter().map(|n| (1.0 - n.dot(mean)).max(0.0)).fold(0.0, f32::max)
            };
            dihedral + spread
        })
        .collect()
}

fn spread(values: [f32; 3]) -> f32 {
    values.iter().copied().fold(f32::MIN, f32::max) - values.iter().copied().fold(f32::MAX, f32::min)
}

fn contact_signal(
    mesh: &GeneratedMesh,
    inputs: &AdaptiveSignalInputs<'_>,
) -> Result<Option<Vec<f32>>, String> {
    if let Some(lift) = inputs.contact_gap_m {
        if lift.len() != mesh.vertices.len() {
            return Err(format!(
                "contact_gap_m length {} != source vertex count {}",
                lift.len(),
                mesh.vertices.len()
            ));
        }
        if let Some(vertex) = lift.iter().position(|value| !value.is_finite()) {
            return Err(format!("contact_gap_m at vertex {vertex} must be finite"));
        }
    }
    if inputs.body_collider.is_none() && inputs.contact_gap_m.is_none() {
        return Ok(None);
    }
    let surface = inputs.body_collider.map(|body| {
        validate_triangle_mesh(body, "body collider")?;
        Ok::<_, String>(BodySurface::new(body))
    }).transpose()?;
    let gap = |p: DVec3| -> f32 {
        surface.as_ref().map_or(0.0, |s| {
            let (q, _) = s.closest(p);
            if q.is_finite() { p.distance(q) as f32 } else { 0.0 }
        })
    };
    let values = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&tri| {
            let mut raw = 0.0_f32;
            if surface.is_some() {
                let p = corner_positions(mesh, tri).map(|v| v.as_dvec3());
                let g = p.map(&gap);
                let centroid = gap((p[0] + p[1] + p[2]) / 3.0);
                raw += spread(g) + (centroid - (g[0] + g[1] + g[2]) / 3.0).abs();
            }
            if let Some(lift) = inputs.contact_gap_m {
                let l = tri.map(|i| lift[i as usize].abs());
                raw += 0.5 * (l[0] + l[1] + l[2]) / 3.0 + spread(l);
            }
            if raw.is_finite() { raw } else { 0.0 }
        })
        .collect();
    Ok(Some(values))
}

fn pose_strain(rest: &GeneratedMesh, posed: &GeneratedMesh, reference: Option<Reference>) -> Vec<f32> {
    let uvs = |m: &GeneratedMesh, t: [u32; 3]| t.map(|i| Vec2::from_array(m.vertices[i as usize].uv));
    rest.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&tri| {
            let (pr, pp) = (corner_positions(rest, tri), corner_positions(posed, tri));
            let directional = reference.and_then(|r| {
                let a = strain::triangle(pr, uvs(rest, tri), r)?;
                let b = strain::triangle(pp, uvs(posed, tri), r)?;
                Some(
                    (b.hoop - a.hoop)
                        .abs()
                        .max((b.axial - a.axial).abs())
                        .max((b.area - a.area).abs())
                        .max(0.5 * (b.shear - a.shear).abs()),
                )
            });
            directional.unwrap_or_else(|| {
                let len = |p: [Vec3; 3]| [0, 1, 2].map(|k| p[k].distance(p[(k + 1) % 3]));
                let (lr, lp) = (len(pr), len(pp));
                let edge = (0..3)
                    .filter(|&k| lr[k] > 1e-9)
                    .map(|k| (lp[k] / lr[k] - 1.0).abs())
                    .fold(0.0, f32::max);
                let area = |p: [Vec3; 3]| (p[1] - p[0]).cross(p[2] - p[0]).length();
                let ar = area(pr);
                let area_ratio = if ar > 1e-12 { (area(pp) / ar - 1.0).abs() } else { 0.0 };
                edge.max(area_ratio)
            })
        })
        .collect()
}

fn strain_signal(mesh: &GeneratedMesh, inputs: &AdaptiveSignalInputs<'_>) -> Result<Option<Vec<f32>>, String> {
    let tri_count = mesh.tri_count();
    if let Some(external) = inputs.external_face_strain {
        if external.len() != tri_count {
            return Err(format!("external_face_strain length {} != tri_count {tri_count}", external.len()));
        }
        if let Some(face) = external.iter().position(|&value| !value.is_finite() || value < 0.0) {
            return Err(format!("external_face_strain at face {face} must be finite and non-negative"));
        }
        return Ok(Some(external.to_vec()));
    }
    if inputs.representative_posed_meshes.is_empty() {
        return Ok(None);
    }
    let mut max = vec![0.0_f32; tri_count];
    for posed in inputs.representative_posed_meshes {
        if posed.vertices.len() != mesh.vertices.len() || posed.indices != mesh.indices {
            return Err("representative posed mesh does not share the source topology".into());
        }
        if posed.vertices.iter().any(|vertex| {
            vertex.position.iter().chain(&vertex.uv).any(|value| !value.is_finite())
        }) {
            return Err("representative posed mesh has non-finite positions or UVs".into());
        }
        for (m, v) in max.iter_mut().zip(pose_strain(mesh, posed, inputs.strain_reference)) {
            if v.is_finite() {
                *m = m.max(v);
            }
        }
    }
    Ok(Some(max))
}

/// Multi-source face BFS; returns ring distance (`FAR` when beyond `limit`).
fn ring_distance(adj: &PhysicalAdjacency, seeds: &[bool], limit: u8) -> Vec<u8> {
    let mut dist: Vec<u8> = seeds.iter().map(|&s| if s { 0 } else { FAR }).collect();
    let mut queue: VecDeque<usize> = (0..seeds.len()).filter(|&f| seeds[f]).collect();
    while let Some(f) = queue.pop_front() {
        if dist[f] >= limit {
            continue;
        }
        for g in adj.all(f) {
            if dist[g as usize] == FAR {
                dist[g as usize] = dist[f] + 1;
                queue.push_back(g as usize);
            }
        }
    }
    dist
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Zone {
    Toe,
    Cuff,
    Knee,
    Ankle,
    Default,
}

fn classify_zones(
    mesh: &GeneratedMesh,
    adj: &PhysicalAdjacency,
    parts: &[MaterialPartition],
    silhouette: &StockingSilhouette,
) -> Vec<Zone> {
    let [s0, s1] = silhouette.coverage_bounds();
    let mid = 0.5 * (s0 + s1);
    let faces = mesh.indices.as_chunks::<3>().0;
    let n = faces.len();
    let (mut upper, mut lower) = (vec![false; n], vec![false; n]);
    for (f, tri) in faces.iter().enumerate() {
        for k in 0..3 {
            if adj.neighbors[f][k].is_empty() {
                let s = |i: u32| mesh.vertices[i as usize].s_param;
                let edge_s = 0.5 * (s(tri[k]) + s(tri[(k + 1) % 3]));
                if edge_s >= mid { upper[f] = true } else { lower[f] = true }
            }
        }
    }
    let toe_box: Vec<bool> = parts.iter().map(|&p| p == MaterialPartition::ToeBox).collect();
    let d_upper = ring_distance(adj, &upper, 1);
    let d_lower = ring_distance(adj, &lower, 2);
    let d_toe = ring_distance(adj, &toe_box, 1);
    (0..n)
        .map(|f| {
            if d_toe[f] <= 1 || d_lower[f] <= 2 {
                Zone::Toe
            } else if parts[f] == MaterialPartition::Welt || d_upper[f] <= 1 {
                Zone::Cuff
            } else if parts[f] == MaterialPartition::Knee {
                Zone::Knee
            } else if parts[f] == MaterialPartition::Ankle {
                Zone::Ankle
            } else {
                Zone::Default
            }
        })
        .collect()
}

fn normalize(raw: &[f32]) -> Vec<f32> {
    let p95 = percentile(raw, 0.95).max(NORM_FLOOR);
    raw.iter().map(|&v| (v / p95).clamp(0.0, NORM_CLAMP)).collect()
}

fn weighted_error(multiplier: f32, weights: [f32; 3], signals: [f32; 3]) -> Option<f32> {
    // Preserve normal f32 rounding (and thus ordinary planner tie-breaking).
    let channel = |i: usize| if weights[i] > 0.0 { weights[i] * signals[i] } else { 0.0 };
    let score = multiplier * (channel(0) + channel(1) + channel(2));
    if score.is_finite() {
        return Some(score);
    }
    // A large finite weight can overflow an intermediate before the final
    // scaling. Recover a representable result without hiding real overflow.
    let wide = |i: usize| {
        if weights[i] > 0.0 { f64::from(weights[i]) * f64::from(signals[i]) } else { 0.0 }
    };
    let score = f64::from(multiplier) * (wide(0) + wide(1) + wide(2));
    (score.is_finite() && score <= f64::from(f32::MAX)).then_some(score as f32)
}

impl AdaptiveErrorMap {
    /// Compute the error field for `source` under `config`'s weights and
    /// zone multipliers.
    pub fn compute(
        source: &GeneratedMesh,
        config: &AdaptiveRefinementConfig,
        inputs: &AdaptiveSignalInputs<'_>,
    ) -> Result<Self, String> {
        config.validate(source.tri_count())?;
        preflight_build(source, inputs.body_collider, config.max_level, SubdivisionLimits::default())
            .map_err(|e| e.to_string())?;
        validate_triangle_mesh(source, "source")?;
        check_source_mesh(source, source.vertex_count(), &source.indices).map_err(|e| e.to_string())?;
        let adj = PhysicalAdjacency::build(source)?;
        Self::compute_with(source, config, inputs, &adj)
    }

    pub(crate) fn compute_with(
        source: &GeneratedMesh,
        config: &AdaptiveRefinementConfig,
        inputs: &AdaptiveSignalInputs<'_>,
        adj: &PhysicalAdjacency,
    ) -> Result<Self, String> {
        let n = source.tri_count();
        let (w, mult) = (config.weights, config.zone_multipliers);
        let curvature = curvature_signal(source, adj);
        let contact = contact_signal(source, inputs)?;
        let strain = strain_signal(source, inputs)?;
        let parts = classify_lod0_faces(source, inputs.silhouette, inputs.toe_cap_faces);
        let zones = classify_zones(source, adj, &parts, inputs.silhouette);
        let zero = vec![0.0_f32; n];
        let contact_raw = contact.as_deref().unwrap_or(&zero);
        let strain_raw = strain.as_deref().unwrap_or(&zero);
        let (cn, dn, sn) = (normalize(&curvature), normalize(contact_raw), normalize(strain_raw));
        let mut faces = Vec::new();
        faces.try_reserve_exact(n).map_err(|_| "could not reserve adaptive face error samples")?;
        for f in 0..n {
            let zone_multiplier = match zones[f] {
                Zone::Toe => mult.toe_transition,
                Zone::Cuff => mult.cuff,
                Zone::Knee => mult.knee,
                Zone::Ankle => mult.ankle,
                Zone::Default => mult.default_zone,
            };
            let weights = [w.curvature, w.contact, w.strain];
            let signals = [cn[f], dn[f], sn[f]];
            let combined = weighted_error(zone_multiplier, weights, signals)
                .ok_or_else(|| format!("adaptive combined error for face {f} exceeds finite f32 range"))?;
            faces.push(FaceErrorSample {
                face_index: f as u32,
                partition: partition_name(parts[f]),
                is_transition_zone: zones[f] != Zone::Default,
                curvature_raw: curvature[f],
                contact_raw: contact_raw[f],
                strain_raw: strain_raw[f],
                curvature_norm: cn[f],
                contact_norm: dn[f],
                strain_norm: sn[f],
                zone_multiplier,
                combined_error: combined,
                assigned_level: 0,
            });
        }
        Ok(Self {
            face_count: n,
            weights: w,
            zone_multipliers: mult,
            used_contact_input: contact.is_some(),
            used_strain_input: strain.is_some(),
            faces,
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::GarmentVertex;

    pub(in crate::adaptive_subdivision) fn unit_triangle() -> GeneratedMesh {
        GeneratedMesh {
            name: "adaptive triangle".into(),
            vertices: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]].map(|[x, y]| GarmentVertex {
                position: [x, y, 0.0],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [x, y],
                stretch: 1.0,
                s_param: 0.5,
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            }).to_vec(),
            quads: Vec::new(),
            indices: vec![0, 1, 2],
            squish_morph_deltas: Vec::new(),
        }
    }

    pub(in crate::adaptive_subdivision) fn config() -> AdaptiveRefinementConfig {
        AdaptiveRefinementConfig {
            target_triangles: 4u32.try_into().unwrap(),
            max_level: 1,
            weights: AdaptiveMetricWeights { curvature: 0.0, contact: 0.0, strain: 1.0 },
            zone_multipliers: AdaptivePriorityMultipliers::uniform(),
            contact_reconstruct: false,
        }
    }

    pub(in crate::adaptive_subdivision) fn inputs(
        silhouette: &StockingSilhouette,
    ) -> AdaptiveSignalInputs<'_> {
        AdaptiveSignalInputs {
            body_collider: None,
            contact_gap_m: None,
            representative_posed_meshes: &[],
            external_face_strain: Some(&[1.0]),
            strain_reference: None,
            silhouette,
            toe_cap_faces: None,
        }
    }

    #[test]
    fn adaptive_signals_validate_triangle_buffers_before_indexing() {
        let source = unit_triangle();
        let silhouette = StockingSilhouette::default();
        for bad_indices in [vec![], vec![0, 1], vec![0, 1, 3], vec![0, 1, 1]] {
            let body = GeneratedMesh { indices: bad_indices, ..source.clone() };
            let bad_input = AdaptiveSignalInputs { body_collider: Some(&body), ..inputs(&silhouette) };
            let error = AdaptiveErrorMap::compute(&source, &config(), &bad_input).unwrap_err();
            assert!(error.contains("body collider"), "{error}");
        }
        let bad_source = GeneratedMesh { indices: vec![0, 1, 3], ..source.clone() };
        let error = AdaptiveErrorMap::compute(&bad_source, &config(), &inputs(&silhouette)).unwrap_err();
        assert!(error.contains("source triangle 0 references a missing vertex"), "{error}");
        let mut bad_body = source.clone();
        bad_body.vertices[0].position[0] = f32::NAN;
        let bad_input = AdaptiveSignalInputs { body_collider: Some(&bad_body), ..inputs(&silhouette) };
        let error = AdaptiveErrorMap::compute(&source, &config(), &bad_input).unwrap_err();
        assert!(error.contains("body collider vertex 0 has a non-finite position"), "{error}");
    }

    #[test]
    fn adaptive_signals_reject_invalid_supplied_samples() {
        let source = unit_triangle();
        let silhouette = StockingSilhouette::default();
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let gap = [0.0, invalid, 0.0];
            let bad_input = AdaptiveSignalInputs { contact_gap_m: Some(&gap), ..inputs(&silhouette) };
            let error = AdaptiveErrorMap::compute(&source, &config(), &bad_input).unwrap_err();
            assert!(error.contains("contact_gap_m at vertex 1 must be finite"), "{error}");
        }
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
            let strain = [invalid];
            let bad_input = AdaptiveSignalInputs {
                external_face_strain: Some(&strain), ..inputs(&silhouette)
            };
            let error = AdaptiveErrorMap::compute(&source, &config(), &bad_input).unwrap_err();
            assert!(error.contains("external_face_strain at face 0 must be finite and non-negative"), "{error}");
        }
        let gap = [0.0, -0.001, 0.0];
        let signed_input = AdaptiveSignalInputs { contact_gap_m: Some(&gap), ..inputs(&silhouette) };
        let map = AdaptiveErrorMap::compute(&source, &config(), &signed_input).unwrap();
        assert!(map.used_contact_input && map.faces[0].contact_raw > 0.0);
    }

    #[test]
    fn adaptive_signals_reject_invalid_config_and_unrepresentable_score() {
        let source = unit_triangle();
        let silhouette = StockingSilhouette::default();
        let inputs = inputs(&silhouette);
        let mut cfg = config();
        cfg.weights.strain = f32::NAN;
        assert!(AdaptiveErrorMap::compute(&source, &cfg, &inputs).unwrap_err().contains("weights.strain"));
        cfg.weights.strain = f32::MAX;
        cfg.zone_multipliers.toe_transition = 2.0;
        cfg.zone_multipliers.cuff = 2.0;
        cfg.zone_multipliers.knee = 2.0;
        cfg.zone_multipliers.ankle = 2.0;
        cfg.zone_multipliers.default_zone = 2.0;
        assert!(AdaptiveErrorMap::compute(&source, &cfg, &inputs)
            .unwrap_err().contains("exceeds finite f32 range"));
        assert_eq!(weighted_error(0.5, [f32::MAX, 0.0, 0.0], [2.0, 0.0, 0.0]), Some(f32::MAX));
    }
}
