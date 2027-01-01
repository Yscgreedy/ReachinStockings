//! The mesher already unwraps seam-crossing triangles (U can exceed one).
use crate::GarmentVertex;
use crate::GeneratedMesh;
use glam::{Vec2, Vec3, Vec4};
use reachin_core::strain::{Reference, Strain};

pub fn triangle(p: [Vec3; 3], uv: [Vec2; 3], reference: Reference) -> Option<Strain> {
    let scale = Vec2::from_array(reference.metres);
    let a = (uv[1] - uv[0]) * scale;
    let b = (uv[2] - uv[0]) * scale;
    let det = a.perp_dot(b);
    if det.abs() <= 1e-6 * a.length() * b.length() {
        return None;
    }
    let x = p[1] - p[0];
    let y = p[2] - p[0];
    let u = (x * b.y - y * a.y) / det;
    let v = (y * a.x - x * b.x) / det;
    let hoop = u.length();
    let axial = v.length();
    let area = u.cross(v).length();
    let shear = (u.dot(v) / (hoop * axial)).clamp(-1., 1.);
    if ![hoop, axial, area, shear].iter().all(|n| n.is_finite())
        || hoop.min(axial) < 1e-5
        || area <= 1e-5 * hoop * axial
    {
        return None;
    }
    Some(Strain {
        hoop,
        axial,
        shear,
        area,
    })
}

/// Rest metric per unit UV, independent of the recipe. Weight by chart
/// area so small slivers do not dominate. Join periodic seam copies only.
pub fn vertex_metrics(vertices: &[GarmentVertex], indices: &[u32]) -> Vec<[f32; 4]> {
    use std::collections::HashMap;
    let mut shared = HashMap::new();
    let mut sums = vec![(Vec4::ZERO, 0f32); vertices.len()];
    let ids: Vec<_> = vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let key = (
                v.position.map(f32::to_bits),
                (v.uv[0].rem_euclid(1.) * 1e6).round() as u32,
                v.uv[1].to_bits(),
            );
            *shared.entry(key).or_insert(i)
        })
        .collect();
    for &tri in indices.as_chunks::<3>().0 {
        let vs = tri.map(|i| &vertices[i as usize]);
        let uv = vs.map(|v| Vec2::from_array(v.uv));
        let Some(s) = triangle(
            vs.map(|v| Vec3::from_array(v.position)),
            uv,
            Reference {
                metres: [1.; 2],
                frequency: [1.; 2],
            },
        ) else {
            continue;
        };
        let weight = (uv[1] - uv[0]).perp_dot(uv[2] - uv[0]).abs();
        for i in tri {
            let (acc, w) = &mut sums[ids[i as usize]];
            *acc += weight * Vec4::new(s.hoop, s.axial, s.shear, s.area);
            *w += weight;
        }
    }
    ids.into_iter()
        .map(|i| {
            let (acc, w) = sums[i];
            if w > 0. {
                (acc / w).to_array()
            } else {
                [0.; 4]
            }
        })
        .collect()
}

struct Span {
    start: i32,
    end: i32,
    first: Vec4,
    step: Vec4,
}

/// Sparse scanlines avoid allocating four floats per pixel for a 4K map.
/// Overlapping UV islands (notably the two legs) share a single baked sample.
pub struct RestField {
    rows: Vec<Vec<Span>>,
}

/// Sampled occupancy for one material domain, excluding skipped degenerate
/// triangles as in the production RestField.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SampledCoverage {
    pub covered_texels: u64,
    pub multi_contributor_texels: u64,
    pub max_contributors: u32,
}

impl RestField {
    pub fn new(mesh: &GeneratedMesh, reference: Reference, size: u32) -> Self {
        let mut rows: Vec<Vec<Span>> = (0..size).map(|_| Vec::new()).collect();
        let n = size as f32;
        let metrics = vertex_metrics(&mesh.vertices, &mesh.indices);
        let [u, v] = reference.metres;
        let units = Vec4::new(u, v, 1., u * v);
        for &indices in mesh.indices.as_chunks::<3>().0 {
            let verts = indices.map(|i| &mesh.vertices[i as usize]);
            let uv = verts.map(|v| Vec2::from_array(v.uv));
            let Some(_) = triangle(verts.map(|v| Vec3::from_array(v.position)), uv, reference)
            else {
                continue;
            };
            let points = uv.map(|v| Vec2::new(v.x, 1. - v.y) * n);
            let [p, q, r] = points;
            let [a, b, c] = indices.map(|i| Vec4::from_array(metrics[i as usize]) / units);
            let det = (q - p).perp_dot(r - p);
            let step = ((b - a) * (r.y - p.y) - (c - a) * (q.y - p.y)) / det;
            let dy = ((c - a) * (q.x - p.x) - (b - a) * (r.x - p.x)) / det;
            let edge = |a: f32| (a - 0.5).ceil() as i32;
            let ys = points.map(|p| edge(p.y).clamp(0, size as i32) as usize);
            let lo = *ys.iter().min().unwrap();
            let hi = *ys.iter().max().unwrap();
            for (line, row) in rows[lo..hi].iter_mut().enumerate() {
                let y = (lo + line) as f32 + 0.5;
                let mut start = i32::MAX;
                let mut end = i32::MIN;
                for i in 0..3 {
                    let a = points[i];
                    let b = points[(i + 1) % 3];
                    if (a.y > y) != (b.y > y) {
                        let x = edge(a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y)));
                        start = start.min(x);
                        end = end.max(x);
                    }
                }
                if start < end {
                    let first = a + step * (start as f32 + 0.5 - p.x) + dy * (y - p.y);
                    row.push(Span {
                        start,
                        end,
                        first,
                        step,
                    });
                }
            }
        }
        Self { rows }
    }

    /// Observe the raster contributors of the actual periodic scanlines. These
    /// counts concern texel centres, not a proof of continuous UV injectivity.
    /// A zero count uses the baker's authored row fallback; two or more are
    /// averaged by the legacy field. Domain-separated callers can report that
    /// limitation without mixing the fields of distinct material domains.
    pub fn sampled_coverage(&self) -> SampledCoverage {
        let n = self.rows.len();
        let mut result = SampledCoverage::default();
        let mut counts = vec![0u32; n];
        for row in &self.rows {
            counts.fill(0);
            for span in row {
                for x in span.start..span.end {
                    counts[x.rem_euclid(n as i32) as usize] += 1;
                }
            }
            for &count in &counts {
                result.covered_texels += u64::from(count > 0);
                result.multi_contributor_texels += u64::from(count > 1);
                result.max_contributors = result.max_contributors.max(count);
            }
        }
        result
    }

    pub fn row(&self, y: usize, out: &mut [Strain]) {
        let n = self.rows.len();
        assert_eq!(out.len(), n);
        out.fill(Strain::default());
        let mut counts = vec![0u32; n];
        for span in &self.rows[y] {
            for x in span.start..span.end {
                let i = x.rem_euclid(n as i32) as usize;
                counts[i] += 1;
                let t = 1. / counts[i] as f32;
                let s = &mut out[i];
                let v = span.first + span.step * (x - span.start) as f32;
                s.hoop += (v.x - s.hoop) * t;
                s.axial += (v.y - s.axial) * t;
                s.shear += (v.z - s.shear) * t;
                s.area += (v.w - s.area) * t;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const REF: Reference = Reference {
        metres: [1., 1.],
        frequency: [40., 80.],
    };

    #[test]
    fn strain_affine_reference() {
        let uv = [Vec2::ZERO, Vec2::X, Vec2::Y];
        let p = Vec3::new(1., 2., 3.);
        let check = |a, b, expected: [f32; 4]| {
            let s = triangle([p, p + a, p + b], uv, REF).unwrap();
            for (actual, target) in [s.hoop, s.axial, s.shear, s.area].into_iter().zip(expected) {
                assert!((actual - target).abs() < 1e-5, "{s:?}");
            }
            s
        };
        check(Vec3::X, Vec3::Y, [1., 1., 0., 1.]);
        check(Vec3::Z, -Vec3::X, [1., 1., 0., 1.]);
        let hoop = check(1.5 * Vec3::X, Vec3::Y, [1.5, 1., 0., 1.5]);
        let axial = check(Vec3::X, 1.5 * Vec3::Y, [1., 1.5, 0., 1.5]);
        assert!(hoop.opening() > axial.opening());
        assert_ne!(hoop.slope([0.5, 0.5]), axial.slope([0.5, 0.5]));
        check(2. * Vec3::X, 1.5 * Vec3::Y, [2., 1.5, 0., 3.]);
        let s = check(Vec3::X, Vec3::new(0.75, 1., 0.), [1., 1.25, 0.6, 1.]);
        assert_eq!(s.slope([1., 0.]), [1., -0.75]);
        assert!(triangle([p; 3], uv, REF).is_none());
        assert!(triangle([p, p + Vec3::X, p + Vec3::Y], [Vec2::ZERO; 3], REF).is_none());
    }

    #[test]
    fn strain_raster_wraps_and_preserves_local_variation() {
        use crate::GarmentVertex;
        use bytemuck::Zeroable;
        let mut mesh = GeneratedMesh {
            name: String::new(),
            vertices: vec![],
            indices: vec![],
            quads: vec![],
            squish_morph_deltas: vec![],
        };
        for (start, scale) in [(0.875, 2.), (0.25, 1.)] {
            let i = mesh.vertices.len() as u32;
            for [x, y] in [[0., 0.], [0.25, 0.], [0.25, 1.], [0., 1.]] {
                mesh.vertices.push(GarmentVertex {
                    uv: [start + x, y],
                    position: [scale * x, y, 0.],
                    ..GarmentVertex::zeroed()
                });
            }
            mesh.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
        }
        let field = RestField::new(&mesh, REF, 8);
        for y in 0..8 {
            let mut row = [Strain::default(); 8];
            field.row(y, &mut row);
            assert_eq!(row.map(|s| s.area), [2., 0., 1., 1., 0., 0., 0., 2.]);
        }
    }
}

/// Explicit paired snapshot metrics relative to the neutral fitted surface.
/// Ratios are relative to that worn neutral surface, not to relaxed textile.
#[derive(Clone, Debug, serde::Serialize)]
pub struct PoseFieldReceipt {
    pub triangles: usize,
    pub covered_texels: usize,
    pub uncovered_texels: usize,
    /// Min/max triangle metric ratios (hoop, axial, area/J).
    pub hoop_ratio: [f32; 2],
    pub axial_ratio: [f32; 2],
    pub area_ratio: [f32; 2],
    pub shear_delta: [f32; 2],
}

impl RestField {
    /// Build the *absolute* posed strain field in the recipe's relaxed chart.
    /// The explicit opt-in permits only one unambiguous chart, no invalid
    /// triangles or covered samples, and a bounded paired snapshot metric.
    /// Rigid rotations are allowed; these endpoints cannot certify swept
    /// inversion, collision, physical pressure, or textile calibration.
    pub fn checked_pose(
        neutral: &GeneratedMesh,
        posed: &GeneratedMesh,
        reference: Reference,
        size: u32,
    ) -> Result<(Self, PoseFieldReceipt), String> {
        use std::collections::HashMap;
        if !(256..=1024).contains(&size)
            || neutral.vertices.len() != posed.vertices.len()
            || neutral.indices != posed.indices
            || neutral.indices.is_empty()
            || !neutral.indices.len().is_multiple_of(3)
            || neutral.vertices.len() > 100_000
            || neutral.indices.len() > 600_000
            || !reference.metres.iter().all(|x| x.is_finite() && *x > 0.)
        {
            return Err("pose optics requires matching bounded neutral/posed chart topology".into());
        }
        let mut seam = HashMap::new();
        for (a, b) in neutral.vertices.iter().zip(&posed.vertices) {
            if a.uv != b.uv
                || !a.uv.iter().chain(&a.position).chain(&b.position).all(|v| v.is_finite())
                || a.uv[0] < -1. || a.uv[0] > 2.
                || !(0. ..=1.).contains(&a.uv[1])
            {
                return Err("pose optics requires finite unchanged material UVs and positions".into());
            }
            // Match exactly the periodic grouping used by vertex_metrics.
            let key = (
                a.position.map(f32::to_bits),
                (a.uv[0].rem_euclid(1.) * 1e6).round() as u32,
                a.uv[1].to_bits(),
            );
            if seam.insert(key, b.position).is_some_and(|previous| previous != b.position) {
                return Err("pose optics periodic seam copies diverge".into());
            }
        }
        let mut extrema = [[f32::INFINITY, f32::NEG_INFINITY]; 4];
        for (face, inds) in neutral.indices.as_chunks::<3>().0.iter().enumerate() {
            let ix = inds.map(|i| i as usize);
            if ix.iter().any(|&i| i >= neutral.vertices.len()) {
                return Err("pose optics index out of bounds".into());
            }
            let uvs = ix.map(|i| Vec2::from_array(neutral.vertices[i].uv));
            let Some(n) = triangle(ix.map(|i| Vec3::from_array(neutral.vertices[i].position)), uvs, reference) else {
                return Err(format!("pose optics neutral chart triangle {face} is degenerate"));
            };
            let Some(p) = triangle(ix.map(|i| Vec3::from_array(posed.vertices[i].position)), uvs, reference) else {
                return Err(format!("pose optics posed chart triangle {face} is degenerate"));
            };
            // vertex_metrics uses the unit-UV gradient. Certify both this
            // path and the relaxed-reference path so no contributor is skipped.
            let units = Reference { metres: [1.; 2], frequency: [1.; 2] };
            if triangle(ix.map(|i| Vec3::from_array(neutral.vertices[i].position)), uvs, units).is_none()
                || triangle(ix.map(|i| Vec3::from_array(posed.vertices[i].position)), uvs, units).is_none()
            {
                return Err(format!("pose optics triangle {face} has a degenerate unit UV gradient"));
            }
            let ratios = [p.hoop / n.hoop, p.axial / n.axial, p.area / n.area, p.shear - n.shear];
            if ratios[..3].iter().any(|v| !(0.5..=2.0).contains(v))
                || !ratios[3].is_finite()
                || ratios[3].abs() > 0.5
            {
                return Err(format!("pose optics triangle {face} outside supported relative metric bounds"));
            }
            for (s, value) in extrema.iter_mut().zip(ratios) {
                s[0] = s[0].min(value);
                s[1] = s[1].max(value);
            }
        }
        let field = Self::new(posed, reference, size);
        let mut coverage = vec![false; size as usize];
        let mut row = vec![Strain::default(); size as usize];
        let mut covered_texels = 0usize;
        for (y, spans) in field.rows.iter().enumerate() {
            coverage.fill(false);
            for span in spans {
                // Periodic wrap is allowed; ambiguous contributors are not.
                if span.end - span.start > size as i32 {
                    return Err("pose optics chart span exceeds a periodic interval".into());
                }
                for x in span.start..span.end {
                    let i = x.rem_euclid(size as i32) as usize;
                    if std::mem::replace(&mut coverage[i], true) {
                        return Err(format!("pose optics ambiguous UV contributors at texel ({i},{y})"));
                    }
                }
            }
            field.row(y, &mut row);
            for (present, metric) in coverage.iter().zip(&row) {
                if *present {
                    if !(metric.hoop > 0. && metric.axial > 0. && metric.area > 0.
                        && metric.hoop.is_finite() && metric.axial.is_finite()
                        && metric.area.is_finite() && metric.shear.is_finite()
                        && metric.shear.abs() < 1.)
                    {
                        return Err(format!("pose optics invalid covered metric at row {y}"));
                    }
                    covered_texels += 1;
                } else if *metric != Strain::default() {
                    return Err("pose optics uncovered texel unexpectedly has a strain metric".into());
                }
            }
        }
        if covered_texels == 0 {
            return Err("pose optics chart covers no texels".into());
        }
        Ok((field, PoseFieldReceipt {
            triangles: neutral.tri_count(),
            covered_texels,
            uncovered_texels: (size as usize).pow(2) - covered_texels,
            hoop_ratio: extrema[0],
            axial_ratio: extrema[1],
            area_ratio: extrema[2],
            shear_delta: extrema[3],
        }))
    }
}

#[cfg(test)]
mod paired_pose_tests {
    use super::*;
    use bytemuck::Zeroable;

    fn patch() -> GeneratedMesh {
        GeneratedMesh {
            name: "paired patch".into(),
            vertices: [[0., 0.], [0.5, 0.], [0.5, 0.5], [0., 0.5]]
                .into_iter().map(|uv| GarmentVertex {
                    uv, position: [uv[0], uv[1], 0.], ..GarmentVertex::zeroed()
                }).collect(),
            indices: vec![0,1,2,0,2,3], quads: vec![], squish_morph_deltas: vec![],
        }
    }
    const REF: Reference = Reference { metres: [1., 1.], frequency: [10., 20.] };

    #[test]
    fn paired_pose_uses_absolute_chart_metric_and_rigid_invariance() {
        let neutral = patch();
        let mut posed = neutral.clone();
        for v in &mut posed.vertices {
            v.position = [v.position[0] * 1.25, v.position[1] * 0.8, 0.];
        }
        let (field, stats) = RestField::checked_pose(&neutral, &posed, REF, 256).unwrap();
        assert_eq!(stats.covered_texels, 128 * 128);
        assert_eq!(stats.uncovered_texels, 256 * 256 - 128 * 128);
        assert!((stats.hoop_ratio[0] - 1.25).abs() < 1e-6);
        assert!((stats.axial_ratio[1] - 0.8).abs() < 1e-6);
        assert!((stats.area_ratio[0] - 1.).abs() < 1e-6);
        let mut row = vec![Strain::default(); 256];
        field.row(200, &mut row);
        assert!((row[16].hoop - 1.25).abs() < 1e-6 && (row[16].axial - 0.8).abs() < 1e-6);
        assert_eq!(row[200], Strain::default());
        let mut rotated = neutral.clone();
        for v in &mut rotated.vertices {
            v.position = [1.0-v.position[0], 2.0-v.position[1], -1.0];
        }
        let (rigid, _) = RestField::checked_pose(&neutral, &rotated, REF, 256).unwrap();
        let (base, _) = RestField::checked_pose(&neutral, &neutral, REF, 256).unwrap();
        for y in 0..256 {
            let mut a = vec![Strain::default(); 256];
            let mut b = a.clone();
            rigid.row(y, &mut a);
            base.row(y, &mut b);
            assert_eq!(a,b);
        }
    }

    #[test]
    fn paired_pose_refuses_overlap_topology_and_degeneracy() {
        let n = patch();
        let mut p = n.clone();
        p.vertices[1].position = p.vertices[0].position;
        assert!(matches!(RestField::checked_pose(&n, &p, REF, 256), Err(e) if e.contains("degenerate")));
        p = n.clone();
        p.indices.swap(0, 1);
        assert!(RestField::checked_pose(&n, &p, REF, 256).is_err());
        let mut overlap = n.clone();
        overlap.indices.extend_from_slice(&n.indices);
        assert!(matches!(RestField::checked_pose(&overlap, &overlap, REF, 256), Err(e) if e.contains("ambiguous UV")));
        p = n.clone();
        p.vertices[1].position[0] *= 3.;
        assert!(matches!(RestField::checked_pose(&n, &p, REF, 256), Err(e) if e.contains("bounds")));
        let mut seam = n.clone();
        let mut copy = n.vertices[0];
        copy.uv[0] = 1.;
        seam.vertices.push(copy);
        let mut divergent = seam.clone();
        divergent.vertices[4].position[2] += 0.001;
        assert!(matches!(RestField::checked_pose(&seam, &divergent, REF, 256), Err(e) if e.contains("seam copies")));
    }
}
