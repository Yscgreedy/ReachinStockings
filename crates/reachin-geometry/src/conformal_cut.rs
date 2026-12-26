use std::collections::HashMap;

use glam::Vec3;

use crate::GarmentVertex;
use crate::toe_closure::ClipOrigin;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Corner {
    index: u32,
    wraps: bool,
}

impl Corner {
    fn resolve(self, source: &[GarmentVertex]) -> GarmentVertex {
        let mut vertex = source[self.index as usize];
        if self.wraps {
            vertex.uv[0] += 1.0;
        }
        vertex
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Plane {
    Start,
    End,
}

impl Plane {
    fn height(self, bounds: [f32; 2]) -> f32 {
        match self {
            Self::Start => bounds[0],
            Self::End => bounds[1],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum CutVertex {
    Original(Corner),
    Crossing(Corner, Corner, Plane),
}

impl CutVertex {
    fn crossing(a: Corner, b: Corner, plane: Plane) -> Self {
        // Resolve a shared edge in one direction, even across opposite triangle windings.
        if a.index < b.index {
            Self::Crossing(a, b, plane)
        } else {
            Self::Crossing(b, a, plane)
        }
    }

    fn barycentric(self, triangle: &[u32; 3], source: &[GarmentVertex], bounds: [f32; 2]) -> [f64; 3] {
        let mut weights = [0.0; 3];
        let corner = |id: u32| triangle.iter().position(|&v| v == id).expect("cut key belongs to source triangle");
        match self {
            Self::Original(v) => weights[corner(v.index)] = 1.0,
            Self::Crossing(a, b, plane) => {
                // Exactly the same ordered endpoints and f32 t as interpolate.
                // No closest face, position inversion or UV-derived address.
                let sa = source[a.index as usize].s_param;
                let sb = source[b.index as usize].s_param;
                let t = f64::from((plane.height(bounds) - sa) / (sb - sa));
                weights[corner(a.index)] = 1.0 - t;
                weights[corner(b.index)] = t;
            }
        }
        weights
    }

    fn resolve(self, source: &[GarmentVertex], bounds: [f32; 2]) -> GarmentVertex {
        match self {
            Self::Original(corner) => corner.resolve(source),
            Self::Crossing(a, b, plane) => {
                interpolate(a.resolve(source), b.resolve(source), plane.height(bounds))
            }
        }
    }
}

pub(crate) fn clip_conformal_mesh(
    source: &[GarmentVertex],
    triangles: &[u32],
    bounds: [f32; 2],
) -> (Vec<GarmentVertex>, Vec<u32>) {
    clip_conformal_mesh_observed(source, triangles, bounds, None)
}

pub(crate) fn clip_conformal_mesh_observed(
    source: &[GarmentVertex],
    triangles: &[u32],
    bounds: [f32; 2],
    origins: Option<&mut Vec<ClipOrigin>>,
) -> (Vec<GarmentVertex>, Vec<u32>) {
    clip_conformal_mesh_with_faces(source, triangles, bounds, origins, None)
}

/// One actual emitted triangle, in exactly the output index-stream order.
/// Source face is an ordinal in this call's supplied triangle array.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CutFace {
    pub source_triangle: u32,
    pub barycentric: [[f64; 3]; 3],
}

pub(crate) fn clip_conformal_mesh_with_faces(
    source: &[GarmentVertex],
    triangles: &[u32],
    bounds: [f32; 2],
    mut origins: Option<&mut Vec<ClipOrigin>>,
    mut faces: Option<&mut Vec<CutFace>>,
) -> (Vec<GarmentVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut remap = HashMap::new();
    let mut polygon = Vec::with_capacity(5);

    for (source_triangle, tri) in triangles.as_chunks::<3>().0.iter().enumerate() {
        let [s0, s1, s2] = tri.map(|i| source[i as usize].s_param);
        if s0.max(s1).max(s2) < bounds[0] || s0.min(s1).min(s2) > bounds[1] {
            continue;
        }
        let [u0, u1, u2] = tri.map(|i| source[i as usize].uv[0]);
        let wraps = u0.max(u1).max(u2) - u0.min(u1).min(u2) > 0.5;
        let corners = tri.map(|index| Corner {
            index,
            wraps: wraps && source[index as usize].uv[0] < 0.5,
        });

        polygon.clear();
        // Walk the original edges in order; both cut planes are parallel.
        for i in 0..3 {
            let a = corners[i];
            let b = corners[(i + 1) % 3];
            let sa = source[a.index as usize].s_param;
            let sb = source[b.index as usize].s_param;
            if bounds[0] <= sa && sa <= bounds[1] {
                polygon.push(CutVertex::Original(a));
            }
            let planes = if sa <= sb {
                [Plane::Start, Plane::End]
            } else {
                [Plane::End, Plane::Start]
            };
            for plane in planes {
                let height = plane.height(bounds);
                if sa.min(sb) < height && height < sa.max(sb) {
                    polygon.push(CutVertex::crossing(a, b, plane));
                }
            }
        }

        if polygon.len() < 3 {
            continue;
        }
        let first = polygon[0].resolve(source, bounds);
        let p0 = Vec3::from_array(first.position);
        let mut previous = polygon[1].resolve(source, bounds);
        for i in 2..polygon.len() {
            let current = polygon[i].resolve(source, bounds);
            let area = (Vec3::from_array(previous.position) - p0)
                .cross(Vec3::from_array(current.position) - p0);
            if area.is_finite() && area.length_squared() > 0.0 {
                if let Some(faces) = faces.as_deref_mut() {
                    faces.push(CutFace {
                        source_triangle: source_triangle as u32,
                        barycentric: [polygon[0], polygon[i-1], polygon[i]]
                            .map(|key| key.barycentric(tri, source, bounds)),
                    });
                }
                for (key, vertex) in [
                    (polygon[0], first),
                    (polygon[i - 1], previous),
                    (polygon[i], current),
                ] {
                    indices.push(*remap.entry(key).or_insert_with(|| {
                        let index = vertices.len() as u32;
                        vertices.push(vertex);
                        if let Some(origins) = origins.as_deref_mut() {
                            origins.push(match key {
                                CutVertex::Original(corner) => ClipOrigin::Original { source_vertex: corner.index, wraps_u: corner.wraps },
                                CutVertex::Crossing(..) => ClipOrigin::BoundaryIntersection,
                            });
                        }
                        index
                    }));
                }
            }
            previous = current;
        }
    }

    (vertices, indices)
}

fn interpolate(a: GarmentVertex, b: GarmentVertex, height: f32) -> GarmentVertex {
    let t = (height - a.s_param) / (b.s_param - a.s_param);
    let na = Vec3::from_array(a.normal);
    let nb = Vec3::from_array(b.normal);
    let ta = Vec3::new(a.tangent[0], a.tangent[1], a.tangent[2]);
    let tb = Vec3::new(b.tangent[0], b.tangent[1], b.tangent[2]);
    let normal = na.lerp(nb, t).normalize_or(na);
    let tangent = ta.lerp(tb, t);
    let tangent =
        (tangent - normal * tangent.dot(normal)).normalize_or(normal.any_orthonormal_vector());
    let handedness = if t <= 0.5 { a.tangent[3] } else { b.tangent[3] };
    let (joints, weights) = interpolate_skin(a, b, t);

    GarmentVertex {
        position: Vec3::from_array(a.position)
            .lerp(Vec3::from_array(b.position), t)
            .to_array(),
        normal: normal.to_array(),
        tangent: [tangent.x, tangent.y, tangent.z, handedness],
        uv: [a.uv[0] + (b.uv[0] - a.uv[0]) * t, height],
        stretch: a.stretch + (b.stretch - a.stretch) * t,
        s_param: height,
        joints,
        weights,
    }
}

pub(crate) fn interpolate_skin(a: GarmentVertex, b: GarmentVertex, t: f32) -> ([u16; 4], [f32; 4]) {
    let mut influences = [(0, 0.0f32); 8];
    let mut count = 0;
    for (vertex, blend) in [(a, 1.0 - t), (b, t)] {
        for (joint, weight) in vertex.joints.into_iter().zip(vertex.weights) {
            let contribution = weight * blend;
            if contribution <= 0.0 {
                continue;
            }
            if let Some(entry) = influences[..count]
                .iter_mut()
                .find(|entry| entry.0 == joint)
            {
                entry.1 += contribution;
            } else {
                influences[count] = (joint, contribution);
                count += 1;
            }
        }
    }

    let influences = &mut influences[..count];
    influences.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let kept = &influences[..count.min(4)];
    let total: f32 = kept.iter().map(|(_, weight)| weight).sum();
    let mut joints = [0; 4];
    let mut weights = [0.0; 4];
    for (i, &(joint, weight)) in kept.iter().enumerate() {
        joints[i] = joint;
        weights[i] = weight / total;
    }
    (joints, weights)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, s: f32, u: f32, joint: u16) -> GarmentVertex {
        GarmentVertex {
            position: [x, s, 0.0],
            normal: Vec3::Z.to_array(),
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [u, s],
            stretch: 1.0 + s,
            s_param: s,
            joints: [joint, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }
    }

    #[test]
    fn toe_closure_cut_origins_identify_wrapped_copy_and_crossing() {
        let source = [
            point(-1.0, 0.0, 0.90, 1),
            point(1.0, 1.0, 0.10, 2),
            point(-1.0, 0.5, 0.02, 3),
        ];
        let mut origins=Vec::new();
        let (actual, actual_indices)=clip_conformal_mesh_observed(&source,&[0,1,2],[0.25,0.75],Some(&mut origins));
        let (legacy, legacy_indices)=clip_conformal_mesh(&source,&[0,1,2],[0.25,0.75]);
        assert_eq!(actual_indices,legacy_indices);
        assert_eq!(bytemuck::cast_slice::<GarmentVertex,u8>(&actual),bytemuck::cast_slice::<GarmentVertex,u8>(&legacy));
        assert_eq!(origins.len(),actual.len());
        assert_eq!(origins.iter().filter(|o| matches!(o,ClipOrigin::BoundaryIntersection)).count(),4);
        assert_eq!(origins.iter().filter(|o| matches!(o,ClipOrigin::Original{source_vertex:2,wraps_u:true})).count(),1);
    }

    #[test]
    fn crossing_both_planes_preserves_winding_and_skin() {
        let source = [
            point(-1.0, 0.0, 0.90, 1),
            point(1.0, 1.0, 0.10, 2),
            point(-1.0, 0.5, 0.96, 3),
        ];
        let (out, indices) = clip_conformal_mesh(&source, &[0, 1, 2], [0.25, 0.75]);
        assert_eq!((out.len(), indices.len()), (5, 9));
        for v in &out {
            assert!((0.25..=0.75).contains(&v.s_param));
            assert_eq!(v.position[1], v.s_param);
            assert_eq!(v.uv[1], v.s_param);
            assert_eq!(v.stretch, 1.0 + v.s_param);
            assert!((v.weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        }
        for tri in indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| Vec3::from_array(out[i as usize].position));
            assert!((b - a).cross(c - a).z > 0.0);
        }
        let edge = out
            .iter()
            .find(|v| v.position == [-0.5, 0.25, 0.0])
            .unwrap();
        assert_eq!(edge.joints, [1, 2, 0, 0]);
        assert_eq!(edge.weights, [0.75, 0.25, 0.0, 0.0]);
        assert!((edge.uv[0] - 0.95).abs() < 1e-6);
    }

    #[test]
    fn adjacent_faces_share_cut_edges_without_collapsing_uv_seams() {
        let mut source = [
            point(-1.0, 0.0, 0.03, 1),
            point(1.0, 0.0, 0.08, 2),
            point(1.0, 1.0, 0.08, 3),
            point(-1.0, 1.0, 0.12, 4),
        ];
        let tris = &[0, 1, 2, 0, 2, 3];
        let (welded, indices) = clip_conformal_mesh(&source, tris, [0.25, 0.75]);
        assert_eq!((welded.len(), indices.len()), (6, 12));

        source[1].uv[0] = 0.98;
        let (seamed, indices) = clip_conformal_mesh(&source, tris, [0.25, 0.75]);
        assert_eq!((seamed.len(), indices.len()), (8, 12));
        for p in [[-0.5, 0.25, 0.0], [0.5, 0.75, 0.0]] {
            let copies: Vec<_> = seamed.iter().filter(|v| v.position == p).collect();
            assert_eq!(copies.len(), 2);
            assert_eq!(copies[0].weights, copies[1].weights);
            assert_eq!(copies[0].joints, copies[1].joints);
            assert!(((copies[0].uv[0] - copies[1].uv[0]).abs() - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn untouched_faces_keep_attributes_and_point_contact_emits_no_face() {
        let source = [
            point(-1.0, 0.0, 0.2, 1),
            point(1.0, 1.0, 0.3, 2),
            point(-1.0, 0.5, 0.2, 3),
        ];
        let (out, indices) = clip_conformal_mesh(&source, &[0, 1, 2], [0.0, 1.0]);
        assert_eq!(indices, [0, 1, 2]);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&out),
            bytemuck::cast_slice::<_, u8>(&source)
        );

        let (out, indices) = clip_conformal_mesh(&source, &[0, 1, 2], [1.0, 1.1]);
        assert!(out.is_empty() && indices.is_empty());
    }

    #[test]
    fn skin_interpolation_merges_shared_joints_and_limits_to_four() {
        let mut a = point(0.0, 0.0, 0.0, 0);
        a.joints = [1, 2, 3, 4];
        a.weights = [0.25; 4];
        let mut b = point(0.0, 1.0, 0.0, 0);
        b.joints = [2, 3, 5, 6];
        b.weights = [0.25; 4];
        let (joints, weights) = interpolate_skin(a, b, 0.5);
        assert_eq!(joints, [2, 3, 1, 4]);
        assert_eq!(weights, [1.0 / 3.0, 1.0 / 3.0, 1.0 / 6.0, 1.0 / 6.0]);
    }
}
