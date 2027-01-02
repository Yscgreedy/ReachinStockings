use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::f32::consts::TAU;

use glam::Vec3;
use reachin_body::LegSide;

use super::body_preview::smootherstep;
use crate::conformal_clearance::{BodySurface, PosedClearance};
use crate::conformal_cut::{
    CutFace, clip_conformal_mesh, clip_conformal_mesh_observed, clip_conformal_mesh_with_faces,
};
use crate::mesh_types::{FaceRetention, GarmentVertex, GeneratedMesh, recompute_smooth_normals};
use crate::toe_closure::{BuildTrace, LodDestination};

/// Offset an imported body surface and clip it at the requested longitudinal bounds.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_conformal_stocking_from_override(
    name: &str,
    body_preview: &GeneratedMesh,
    unsquished_positions: Option<&[Vec3]>,
    s_start: f32,
    s_end: f32,
    normal_offset: f32,
    squish_s_end: Option<f32>,
    trace: Option<&mut BuildTrace>,
) -> GeneratedMesh {
    build_conformal_stocking_selected(name, body_preview, unsquished_positions, s_start, s_end,
        normal_offset, squish_s_end, trace, None, None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_conformal_stocking_selected(
    name: &str,
    body_preview: &GeneratedMesh,
    unsquished_positions: Option<&[Vec3]>,
    s_start: f32,
    s_end: f32,
    normal_offset: f32,
    squish_s_end: Option<f32>,
    mut trace: Option<&mut BuildTrace>,
    selected: Option<(LegSide, f32, f32)>,
    faces: Option<&mut Vec<CutFace>>,
) -> GeneratedMesh {
    let ref_pos = |i: usize| -> Vec3 {
        unsquished_positions
            .filter(|u| u.len() == body_preview.vertices.len())
            .map_or_else(|| Vec3::from_array(body_preview.vertices[i].position), |u| u[i])
    };
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for i in 0..body_preview.vertices.len() {
        let p = ref_pos(i);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let height = if let Some((_, full_min_y, full_height)) = selected {
        min_y = full_min_y;
        full_height
    } else {
        (max_y - min_y).max(0.2)
    };

    // Estimate per-Y-slice leg centerlines (cx(y), cz(y)) across 32 vertical buckets
    // using the unsquished rest body so UVs, s_param, and clipped topology match
    // identically between squished and released endpoints.
    const UV_BUCKETS: usize = 32;
    let mut sum_l = vec![Vec3::ZERO; UV_BUCKETS];
    let mut cnt_l = vec![0u32; UV_BUCKETS];
    let mut sum_r = vec![Vec3::ZERO; UV_BUCKETS];
    let mut cnt_r = vec![0u32; UV_BUCKETS];
    for i in 0..body_preview.vertices.len() {
        let p = ref_pos(i);
        let s = ((p.y - min_y) / height).clamp(0.0, 0.999_99);
        let b = (s * UV_BUCKETS as f32) as usize;
        if selected.map_or(p.x > 0.005, |(side, _, _)| side == LegSide::Left) {
            sum_l[b] += p;
            cnt_l[b] += 1;
        } else if selected.map_or(p.x < -0.005, |(side, _, _)| side == LegSide::Right) {
            sum_r[b] += p;
            cnt_r[b] += 1;
        }
    }
    let resolve_centers = |sums: &[Vec3], cnts: &[u32], fallback_x: f32| -> Vec<[f32; 2]> {
        let mut out = vec![[fallback_x, 0.03]; UV_BUCKETS];
        let mut last: Option<[f32; 2]> = None;
        for b in 0..UV_BUCKETS {
            if cnts[b] > 0 {
                let c = sums[b] / cnts[b] as f32;
                let v = [c.x, c.z];
                out[b] = v;
                last = Some(v);
            } else if let Some(prev) = last {
                out[b] = prev;
            }
        }
        if let Some(first_idx) = cnts.iter().position(|&c| c > 0) {
            let first = out[first_idx];
            for slot in out.iter_mut().take(first_idx) {
                *slot = first;
            }
        }
        out
    };
    let centers_l = resolve_centers(&sum_l, &cnt_l, 0.095);
    let centers_r = resolve_centers(&sum_r, &cnt_r, -0.095);
    let sample_center = |centers: &[[f32; 2]], s: f32| -> [f32; 2] {
        let f = (s * UV_BUCKETS as f32 - 0.5).clamp(0.0, (UV_BUCKETS - 1) as f32);
        let i0 = f.floor() as usize;
        let i1 = (i0 + 1).min(UV_BUCKETS - 1);
        let t = f - i0 as f32;
        [
            centers[i0][0] + (centers[i1][0] - centers[i0][0]) * t,
            centers[i0][1] + (centers[i1][1] - centers[i0][1]) * t,
        ]
    };

    // Map each vertex to conformal offset position + cylindrical UV + realistic stretch.
    let mut base_verts: Vec<GarmentVertex> = Vec::with_capacity(body_preview.vertices.len());
    for (idx, v) in body_preview.vertices.iter().enumerate() {
        let p = Vec3::from_array(v.position);
        let rp = ref_pos(idx);
        let n = Vec3::from_array(v.normal).normalize_or(Vec3::Y);
        let s = ((rp.y - min_y) / height).clamp(0.0, 1.0);

        let is_left = selected.map_or(rp.x >= 0.0, |(side, _, _)| side == LegSide::Left);
        let [cx, cz] = if is_left {
            sample_center(&centers_l, s)
        } else {
            sample_center(&centers_r, s)
        };
        let side_sign = if is_left { 1.0 } else { -1.0 };

        // Compute cylindrical angle around per-slice leg center: theta=0 front (+Z), π rear (-Z).
        let dx = (rp.x - cx) * side_sign;
        let dz = rp.z - cz;
        let mut theta = dx.atan2(dz);
        if theta < 0.0 {
            theta += TAU;
        }
        let u = (theta / TAU).clamp(0.0, 1.0);

        // Build clean circumferential tangent orthogonal to normal.
        let t_raw = Vec3::new(theta.cos() * side_sign, 0.0, -theta.sin());
        let tangent = (t_raw - n * t_raw.dot(n)).normalize_or(Vec3::X);

        // Subtle elastic cuff thickness roll right beneath welt edge.
        let welt_lip = if squish_s_end.is_some() {
            let d = (s_end - s).max(0.0);
            0.00045 * (-(d / 0.022).powi(2)).exp()
        } else {
            0.0
        };

        let out_p = p + n * (normal_offset + welt_lip);

        // Realistic physical stretch profile increasing smoothly from ankle -> calf -> thigh.
        let stretch = (1.06 + 0.58 * smootherstep(0.16, 0.80, s)).clamp(0.95, 2.0);

        base_verts.push(GarmentVertex {
            position: out_p.to_array(),
            normal: n.to_array(),
            tangent: [tangent.x, tangent.y, tangent.z, side_sign],
            uv: [u, s],
            stretch,
            s_param: s,
            joints: v.joints,
            weights: v.weights,
        });
    }

    let ref_positions: Vec<Vec3> = (0..body_preview.vertices.len())
        .map(ref_pos)
        .collect();
    let (wrapped_verts, wrapped_indices) = if s_start < 0.05 {
        if let Some(trace) = trace.as_deref_mut() { trace.attempted_wrap = true; }
        crate::toe_box::wrap_forefoot_toe_box_in_domain(
            &base_verts,
            &ref_positions,
            &body_preview.indices,
            min_y,
            height,
            normal_offset,
            trace.as_deref_mut().map(|trace| &mut trace.ridges),
            selected.map(|(side, _, _)| side),
        )
    } else {
        (base_verts, body_preview.indices.clone())
    };
    let (vertices, indices) = if let Some(faces) = faces {
        clip_conformal_mesh_with_faces(&wrapped_verts, &wrapped_indices, [s_start, s_end],
            trace.map(|t| &mut t.clip_origins), Some(faces))
    } else if let Some(trace) = trace {
        clip_conformal_mesh_observed(&wrapped_verts, &wrapped_indices, [s_start, s_end], Some(&mut trace.clip_origins))
    } else {
        clip_conformal_mesh(&wrapped_verts, &wrapped_indices, [s_start, s_end])
    };
    let squish_morph_deltas = if let Some(unsq) = unsquished_positions
        && unsq.len() == body_preview.vertices.len()
        && unsq
            .iter()
            .zip(&body_preview.vertices)
            .any(|(u, v)| u.distance_squared(Vec3::from_array(v.position)) > 1e-10)
    {
        // Signal non-zero squish deformation so the exporter computes exact endpoint deltas.
        let mut deltas = vec![[0.0, 0.0, 0.0]; vertices.len()];
        if let Some(first) = deltas.first_mut() {
            *first = [0.0, 1e-5, 0.0];
        }
        deltas
    } else {
        vec![[0.0, 0.0, 0.0]; vertices.len()]
    };

    let mut out = GeneratedMesh {
        name: name.to_string(),
        vertices,
        quads: Vec::new(),
        indices,
        squish_morph_deltas,
    };
    if s_start < 0.05 {
        recompute_smooth_normals(&mut out);
    }
    out
}

pub(super) fn conformal_lod_target(triangles: usize, ratio: f32) -> usize {
    ((triangles as f32 * ratio).round() as usize).max(200)
}

pub(super) fn collapse_cost(mesh: &GeneratedMesh, a: u32, b: u32) -> u32 {
    let va = &mesh.vertices[a as usize];
    let vb = &mesh.vertices[b as usize];
    let pa = Vec3::from_array(va.position);
    let pb = Vec3::from_array(vb.position);
    let na = Vec3::from_array(va.normal).normalize_or(Vec3::Y);
    let nb = Vec3::from_array(vb.normal).normalize_or(Vec3::Y);
    let len = pa.distance(pb);
    let curv = 1.0 + 2.0 * (1.0 - na.dot(nb).clamp(-1.0, 1.0));
    (len * curv).to_bits()
}

/// Plan a deterministic, seam- and boundary-preserving edge-collapse sequence
/// on a conformal triangle mesh.
pub(super) fn plan_conformal_decimation(
    mesh: &GeneratedMesh,
    body: &BodySurface,
    pose_envelope: &[PosedClearance],
    bounds: [f32; 2],
    target_tris: usize,
) -> Vec<(u32, u32)> {
    plan_conformal_decimation_in_domain(mesh, body, pose_envelope, bounds, target_tris, false, None)
}

pub(super) fn plan_conformal_decimation_in_domain(
    mesh: &GeneratedMesh,
    body: &BodySurface,
    pose_envelope: &[PosedClearance],
    bounds: [f32; 2],
    target_tris: usize,
    single_side: bool,
    protected: Option<Vec<bool>>,
) -> Vec<(u32, u32)> {
    let vcount = mesh.vertices.len();
    let tcount = mesh.tri_count();
    if tcount <= target_tris || vcount < 6 {
        return Vec::new();
    }

    // Build initial triangle list & edge counts.
    let mut tris: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    let mut tri_alive = vec![true; tris.len()];
    let mut vert_tris: Vec<Vec<usize>> = vec![Vec::new(); vcount];
    let mut edge_counts: HashMap<(u32, u32), usize> = HashMap::new();
    let mut pinned = protected.unwrap_or_else(|| vec![false; vcount]);

    for (ti, tri) in tris.iter().enumerate() {
        for &vi in tri {
            vert_tris[vi as usize].push(ti);
            let s = mesh.vertices[vi as usize].s_param;
            if (s - bounds[0]).abs() <= 1e-4 || (s - bounds[1]).abs() <= 1e-4 {
                pinned[vi as usize] = true;
            }
        }
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let key = (a.min(b), a.max(b));
            *edge_counts.entry(key).or_default() += 1;
            let ua = mesh.vertices[a as usize].uv[0];
            let ub = mesh.vertices[b as usize].uv[0];
            if (ua - ub).abs() > 0.25 {
                pinned[a as usize] = true;
                pinned[b as usize] = true;
            }
        }
    }
    for (&(a, b), &count) in &edge_counts {
        if count != 2 {
            pinned[a as usize] = true;
            pinned[b as usize] = true;
        }
    }

    let mut heap: BinaryHeap<Reverse<(u32, u32, u32)>> = BinaryHeap::with_capacity(edge_counts.len());
    for (&(a, b), &count) in &edge_counts {
        if count == 2 && !(pinned[a as usize] && pinned[b as usize]) {
            heap.push(Reverse((collapse_cost(mesh, a, b), a, b)));
        }
    }

    let mut alive_vert = vec![true; vcount];
    let mut alive_tris = tcount;
    let mut plan: Vec<(u32, u32)> = Vec::new();
    let mut nbr_u: HashSet<u32> = HashSet::new();
    let mut nbr_v: HashSet<u32> = HashSet::new();

    while alive_tris > target_tris {
        let Some(Reverse((_, a, b))) = heap.pop() else {
            break;
        };
        if !alive_vert[a as usize] || !alive_vert[b as usize] || a == b {
            continue;
        }
        let (drop_v, keep_v) = if pinned[a as usize] && !pinned[b as usize] {
            (b, a)
        } else if !pinned[a as usize] {
            (a, b)
        } else {
            continue;
        };
        if pinned[drop_v as usize] {
            continue;
        }

        // Prevent merging across leg sides.
        let p_drop = Vec3::from_array(mesh.vertices[drop_v as usize].position);
        let p_keep = Vec3::from_array(mesh.vertices[keep_v as usize].position);
        if !single_side && (p_drop.x > 1e-4) != (p_keep.x > 1e-4) && p_drop.x.abs() > 1e-4 && p_keep.x.abs() > 1e-4
        {
            continue;
        }

        // Verify edge still exists in exactly 2 live triangles and collect neighbors.
        nbr_u.clear();
        nbr_v.clear();
        let mut shared_tris = 0usize;
        for &ti in &vert_tris[drop_v as usize] {
            if !tri_alive[ti] {
                continue;
            }
            let tri = tris[ti];
            let has_keep = tri[0] == keep_v || tri[1] == keep_v || tri[2] == keep_v;
            if has_keep {
                shared_tris += 1;
            }
            for &x in &tri {
                if x != drop_v {
                    nbr_u.insert(x);
                }
            }
        }
        if shared_tris != 2 {
            continue;
        }
        for &ti in &vert_tris[keep_v as usize] {
            if !tri_alive[ti] {
                continue;
            }
            for &x in &tris[ti] {
                if x != keep_v {
                    nbr_v.insert(x);
                }
            }
        }
        // Manifold link condition: exactly 2 common neighbors for an interior edge.
        let common = nbr_u.intersection(&nbr_v).count();
        if common != 2 {
            continue;
        }

        // Prevent normal inversions or degenerate triangles after moving drop_v -> keep_v.
        let mut ok = true;
        for &ti in &vert_tris[drop_v as usize] {
            if !tri_alive[ti] {
                continue;
            }
            let tri = tris[ti];
            let old_p = tri.map(|i| Vec3::from_array(mesh.vertices[i as usize].position));
            let blocked = || {
                body.blocks_collapse(old_p, p_keep)
                    || pose_envelope
                        .iter()
                        .any(|guard| guard.blocks_collapse(tri, keep_v))
            };
            if tri.contains(&keep_v) {
                if blocked() {
                    ok = false;
                    break;
                }
                continue;
            }
            let new_p = tri.map(|i| {
                let id = if i == drop_v { keep_v } else { i };
                Vec3::from_array(mesh.vertices[id as usize].position)
            });
            let old_n = (old_p[1] - old_p[0]).cross(old_p[2] - old_p[0]);
            let new_n = (new_p[1] - new_p[0]).cross(new_p[2] - new_p[0]);
            let old_len2 = old_n.length_squared();
            let new_len2 = new_n.length_squared();
            if new_len2 < 1e-12 || old_len2 < 1e-12 {
                ok = false;
                break;
            }
            if old_n.dot(new_n) <= 0.25 * (old_len2 * new_len2).sqrt() {
                ok = false;
                break;
            }
            let old_uv = tri.map(|i| glam::Vec2::from_array(mesh.vertices[i as usize].uv));
            let new_uv = tri.map(|i| {
                let id = if i == drop_v { keep_v } else { i };
                glam::Vec2::from_array(mesh.vertices[id as usize].uv)
            });
            let old_uv_area = (old_uv[1] - old_uv[0]).perp_dot(old_uv[2] - old_uv[0]);
            let new_uv_area = (new_uv[1] - new_uv[0]).perp_dot(new_uv[2] - new_uv[0]);
            if new_uv_area.abs() < 1e-8 || old_uv_area * new_uv_area <= 0.0 || blocked() {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }

        // Commit collapse: drop_v -> keep_v.
        alive_vert[drop_v as usize] = false;
        let old_list = std::mem::take(&mut vert_tris[drop_v as usize]);
        for ti in old_list {
            if !tri_alive[ti] {
                continue;
            }
            let tri = &mut tris[ti];
            if tri[0] == keep_v || tri[1] == keep_v || tri[2] == keep_v {
                tri_alive[ti] = false;
                alive_tris -= 1;
            } else {
                for slot in tri.iter_mut() {
                    if *slot == drop_v {
                        *slot = keep_v;
                    }
                }
                vert_tris[keep_v as usize].push(ti);
            }
        }
        plan.push((drop_v, keep_v));
    }

    plan
}

/// Replay a deterministic edge-collapse plan on `mesh`, compacting surviving
/// vertices while leaving their positions on the same fitted surface.
pub(super) fn apply_conformal_decimation(mesh: &GeneratedMesh, name: &str, plan: &[(u32, u32)], map: Option<&mut Vec<Option<LodDestination>>>) -> GeneratedMesh {
    apply_conformal_decimation_observed(mesh,name,plan,map,None)
}

pub(super) fn apply_conformal_decimation_observed(mesh: &GeneratedMesh, name: &str, plan: &[(u32, u32)],
    map: Option<&mut Vec<Option<LodDestination>>>, mut face_map:Option<&mut Vec<FaceRetention>>,
) -> GeneratedMesh {
    if plan.is_empty() {
        if let Some(map) = map {
            map.resize(mesh.vertices.len(), None);
            for &vertex in &mesh.indices { map[vertex as usize] = Some(LodDestination { vertex, exact: true }); }
        }
        if let Some(faces)=face_map {
            faces.extend(mesh.indices.as_chunks::<3>().0.iter().enumerate().map(|(i,tri)|{
                if tri[0]==tri[1]||tri[1]==tri[2]||tri[2]==tri[0]{FaceRetention::LostCollapsed}
                else{FaceRetention::Retained{output_triangle:i as u32}}
            }));
        }
        return GeneratedMesh {
            name: name.into(),
            ..mesh.clone()
        };
    }
    let mut parent: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    for &(drop_v, keep_v) in plan {
        parent[drop_v as usize] = keep_v;
    }
    let resolve = |mut v: u32, parent: &[u32]| -> u32 {
        while parent[v as usize] != v {
            v = parent[v as usize];
        }
        v
    };

    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut vertices: Vec<GarmentVertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::with_capacity(mesh.indices.len());
    let has_squish = mesh
        .squish_morph_deltas
        .iter()
        .flatten()
        .any(|&d| d != 0.0);

    for tri in mesh.indices.as_chunks::<3>().0 {
        let a = resolve(tri[0], &parent);
        let b = resolve(tri[1], &parent);
        let c = resolve(tri[2], &parent);
        let collapsed=a==b||b==c||c==a;
        if let Some(faces)=face_map.as_deref_mut(){
            let fate=if collapsed{FaceRetention::LostCollapsed}
                else if [a,b,c]==*tri{FaceRetention::Retained{output_triangle:(indices.len()/3) as u32}}
                else{FaceRetention::LostReplaced};
            faces.push(fate);
        }
        if collapsed {continue;}
        for orig in [a, b, c] {
            let new_idx = *remap.entry(orig).or_insert_with(|| {
                let id = vertices.len() as u32;
                vertices.push(mesh.vertices[orig as usize]);
                id
            });
            indices.push(new_idx);
        }
    }

    if let Some(map) = map {
        map.extend((0..mesh.vertices.len() as u32).map(|source| {
            let root = resolve(source, &parent);
            remap.get(&root).map(|&vertex| LodDestination { vertex, exact: root == source })
        }));
    }
    let mut squish_morph_deltas = vec![[0.0, 0.0, 0.0]; vertices.len()];
    if has_squish && let Some(first) = squish_morph_deltas.first_mut() {
        *first = [0.0, 1e-5, 0.0];
    }

    let mut out = GeneratedMesh {
        name: name.to_string(),
        vertices,
        quads: Vec::new(),
        indices,
        squish_morph_deltas,
    };
    recompute_smooth_normals(&mut out);
    out
}
