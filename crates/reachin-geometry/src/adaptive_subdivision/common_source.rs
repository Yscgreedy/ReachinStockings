//! Compare variants at the same material-chart positions, independently of output face counts.

use glam::DVec3;
use serde::Serialize;

use crate::{GeneratedMesh, conformal_clearance::BodySurface, render_subdivision::ReferenceTriangle};

const PROBE_DENOMINATOR: i64 = 97;
// Equal-weight cyclic permutations. None lies on a segment in the level-3
// (1/8) reference lattice, so a valid plan has one unambiguous face per probe.
const PROBES: [[i64; 3]; 3] = [[16, 20, 61], [20, 61, 16], [61, 16, 20]];
const MISSING: u32 = u32::MAX;

#[derive(Debug, Clone, Serialize)]
pub struct CommonSourceMetrics {
    pub probe_count: usize,
    pub source_area_m2: f64,
    pub body_distance_rms_mm: f64,
    pub source_displacement_rms_mm: f64,
    pub body_normal_probe_count: usize,
    pub body_normal_source_area_fraction: f64,
    pub body_normal_mean_deg: Option<f64>,
    pub local_side_probe_count: usize,
    pub resolved_local_side_source_area_fraction: f64,
    /// Negative fraction by source area, among probes with a resolved side.
    pub negative_local_side_fraction: Option<f64>,
}

pub(super) struct CommonSourceProbes {
    children: Vec<[u32; PROBES.len()]>,
}

fn orient(a: [i64; 2], b: [i64; 2], p: [i64; 2]) -> i64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn local_weights(reference: &ReferenceTriangle, denominator: u8, probe: [i64; 3]) -> Option<[f64; 3]> {
    let [a, b, c] = reference.corners.map(|[_, y, z]| {
        [i64::from(y) * PROBE_DENOMINATOR, i64::from(z) * PROBE_DENOMINATOR]
    });
    let d = i64::from(denominator);
    let p = [probe[1] * d, probe[2] * d];
    let area = orient(a, b, c);
    let weights = [orient(b, c, p), orient(c, a, p), orient(a, b, p)];
    (area > 0 && weights.iter().all(|&w| w > 0))
        .then(|| weights.map(|w| w as f64 / area as f64))
}

impl CommonSourceProbes {
    pub(super) fn new(
        source_faces: usize,
        references: &[ReferenceTriangle],
        denominator: u8,
    ) -> Result<Self, String> {
        let mut children = Vec::new();
        children.try_reserve_exact(source_faces)
            .map_err(|_| "could not reserve common-source probe mapping")?;
        children.resize(source_faces, [MISSING; PROBES.len()]);
        for (face, reference) in references.iter().enumerate() {
            let source_face = reference.source_triangle as usize;
            let row = children.get_mut(source_face)
                .ok_or_else(|| format!("common-source output face {face} has no source face"))?;
            let child = u32::try_from(face).ok().filter(|&i| i != MISSING)
                .ok_or("common-source output face ordinal exceeds the probe mapping range")?;
            for (slot, probe) in row.iter_mut().zip(PROBES) {
                if local_weights(reference, denominator, probe).is_some() {
                    if *slot != MISSING {
                        return Err(format!("multiple children contain a probe of source face {source_face}"));
                    }
                    *slot = child;
                }
            }
        }
        if let Some(face) = children.iter().position(|row| row.contains(&MISSING)) {
            return Err(format!("source face {face} has an uncovered common-source probe"));
        }
        Ok(Self { children })
    }

    pub(super) fn measure(
        &self,
        source: &GeneratedMesh,
        actual: &GeneratedMesh,
        references: &[ReferenceTriangle],
        denominator: u8,
        collider: &BodySurface,
    ) -> Result<CommonSourceMetrics, String> {
        let source_faces = source.indices.as_chunks::<3>().0;
        let actual_faces = actual.indices.as_chunks::<3>().0;
        if source_faces.len() != self.children.len() || actual_faces.len() != references.len() {
            return Err("mesh and common-source probe mappings disagree".into());
        }
        let mut accum = ProbeSums::default();
        for (face, (&triangle, children)) in source_faces.iter().zip(&self.children).enumerate() {
            let positions = points(source, triangle);
            let weight = normal(positions).length() * 0.5 / PROBES.len() as f64;
            if !weight.is_finite() || weight <= 0.0 {
                return Err(format!("source face {face} has an invalid common-source area weight"));
            }
            for (&child, probe) in children.iter().zip(PROBES) {
                let child = child as usize;
                let source_point = interpolate(positions, probe.map(|n| n as f64 / PROBE_DENOMINATOR as f64));
                let actual_points = points(actual, actual_faces[child]);
                let local = local_weights(&references[child], denominator, probe)
                    .ok_or("common-source probe child chart changed")?;
                let point = interpolate(actual_points, local);
                let output_normal = normal(actual_points).normalize_or_zero();
                let (closest, chosen_normal) = collider.closest(point);
                let delta = point - closest;
                if !delta.is_finite() || !point.is_finite() || !source_point.is_finite() {
                    return Err(format!("non-finite common-source probe on source face {face}"));
                }
                let (body_normal, negative_local_side) =
                    collider.probe_orientation(point, closest, chosen_normal);
                accum.add(
                    weight, delta, point - source_point, output_normal, body_normal, negative_local_side,
                );
            }
        }
        accum.finish()
    }
}

fn points(mesh: &GeneratedMesh, triangle: [u32; 3]) -> [DVec3; 3] {
    triangle.map(|i| DVec3::from_array(mesh.vertices[i as usize].position.map(f64::from)))
}

fn normal([a, b, c]: [DVec3; 3]) -> DVec3 {
    (b - a).cross(c - a)
}

fn interpolate([a, b, c]: [DVec3; 3], [_, v, w]: [f64; 3]) -> DVec3 {
    a + (b - a) * v + (c - a) * w
}

#[derive(Default)]
struct ProbeSums {
    count: usize,
    area: f64,
    distance_sq: f64,
    displacement_sq: f64,
    normal_count: usize,
    normal_area: f64,
    normal_degrees: f64,
    side_count: usize,
    side_area: f64,
    negative_side_area: f64,
}

impl ProbeSums {
    fn add(
        &mut self,
        weight: f64,
        delta: DVec3,
        displacement: DVec3,
        output_normal: DVec3,
        body_normal: Option<DVec3>,
        negative_local_side: Option<bool>,
    ) {
        self.count += 1;
        self.area += weight;
        self.distance_sq += weight * delta.length_squared();
        self.displacement_sq += weight * displacement.length_squared();
        if let Some(n) = body_normal {
            if output_normal != DVec3::ZERO {
                self.normal_count += 1;
                self.normal_area += weight;
                self.normal_degrees += weight * output_normal.dot(n).clamp(-1.0, 1.0).acos().to_degrees();
            }
        }
        if let Some(is_negative) = negative_local_side {
            self.side_count += 1;
            self.side_area += weight;
            if is_negative {
                self.negative_side_area += weight;
            }
        }
    }

    fn finish(self) -> Result<CommonSourceMetrics, String> {
        if self.area <= 0.0 || [
            self.area, self.distance_sq, self.displacement_sq, self.normal_area,
            self.normal_degrees, self.side_area, self.negative_side_area,
        ].iter().any(|x| !x.is_finite()) {
            return Err("common-source probe totals are empty or non-finite".into());
        }
        Ok(CommonSourceMetrics {
            probe_count: self.count,
            source_area_m2: self.area,
            body_distance_rms_mm: (self.distance_sq / self.area).sqrt() * 1000.0,
            source_displacement_rms_mm: (self.displacement_sq / self.area).sqrt() * 1000.0,
            body_normal_probe_count: self.normal_count,
            body_normal_source_area_fraction: self.normal_area / self.area,
            body_normal_mean_deg: (self.normal_area > 0.0).then(|| self.normal_degrees / self.normal_area),
            local_side_probe_count: self.side_count,
            resolved_local_side_source_area_fraction: self.side_area / self.area,
            negative_local_side_fraction: (self.side_area > 0.0).then(|| self.negative_side_area / self.side_area),
        })
    }
}

#[cfg(test)]
mod tests;
