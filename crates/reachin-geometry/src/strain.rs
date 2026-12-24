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
