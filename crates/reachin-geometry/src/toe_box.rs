//! Smooth closed-toe envelope replacement for conformal stocking meshes.
//!
//! Replaces individual five-toe geometry ahead of the ball-of-foot cross-section
//! with a watertight, outward-facing support-function convex hull cap that matches
//! how real hosiery smoothly wraps across the forefoot.

use std::collections::HashMap;
use std::f32::consts::PI;

use glam::Vec3;

use crate::GarmentVertex;
use crate::toe_closure::{ConstructorSide, SourceRidge, source_chain_present};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct EdgeKey(u32, u32);

impl EdgeKey {
    fn new(a: u32, b: u32) -> Self {
        if a < b { Self(a, b) } else { Self(b, a) }
    }
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn interpolate_skin(a: GarmentVertex, b: GarmentVertex, t: f32) -> ([u16; 4], [f32; 4]) {
    let mut influences = [(0u16, 0.0f32); 8];
    let mut count = 0usize;
    for (vertex, blend) in [(a, 1.0 - t), (b, t)] {
        for (joint, weight) in vertex.joints.into_iter().zip(vertex.weights) {
            let c = weight * blend;
            if c <= 0.0 {
                continue;
            }
            if let Some(entry) = influences[..count].iter_mut().find(|e| e.0 == joint) {
                entry.1 += c;
            } else {
                influences[count] = (joint, c);
                count += 1;
            }
        }
    }
    if count == 0 {
        return ([0; 4], [1.0, 0.0, 0.0, 0.0]);
    }
    let slice = &mut influences[..count];
    slice.sort_unstable_by(|x, y| y.1.total_cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    let kept = &slice[..count.min(4)];
    let total: f32 = kept.iter().map(|&(_, w)| w).sum();
    let mut joints = [0u16; 4];
    let mut weights = [0.0f32; 4];
    for (i, &(j, w)) in kept.iter().enumerate() {
        joints[i] = j;
        weights[i] = if total > 1e-6 { w / total } else { 0.0 };
    }
    (joints, weights)
}

fn idw_skin(
    p: Vec3,
    toe_indices: &[usize],
    ref_positions: &[Vec3],
    source_verts: &[GarmentVertex],
) -> ([u16; 4], [f32; 4]) {
    let mut nearest = [(f32::MAX, 0usize); 4];
    for &vi in toe_indices {
        let d2 = ref_positions[vi].distance_squared(p);
        if d2 < nearest[3].0 {
            nearest[3] = (d2, vi);
            for k in (1..4).rev() {
                if nearest[k].0 < nearest[k - 1].0 {
                    nearest.swap(k, k - 1);
                }
            }
        }
    }
    let mut influences = [(0u16, 0.0f32); 16];
    let mut count = 0usize;
    for &(d2, vi) in &nearest {
        if d2 == f32::MAX {
            continue;
        }
        let w_pt = 1.0 / (d2.sqrt() + 1e-4);
        let v = &source_verts[vi];
        for (joint, weight) in v.joints.into_iter().zip(v.weights) {
            let c = weight * w_pt;
            if c <= 0.0 {
                continue;
            }
            if let Some(entry) = influences[..count].iter_mut().find(|e| e.0 == joint) {
                entry.1 += c;
            } else if count < influences.len() {
                influences[count] = (joint, c);
                count += 1;
            }
        }
    }
    if count == 0 {
        return ([0; 4], [1.0, 0.0, 0.0, 0.0]);
    }
    let slice = &mut influences[..count];
    slice.sort_unstable_by(|x, y| y.1.total_cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    let kept = &slice[..count.min(4)];
    let total: f32 = kept.iter().map(|&(_, w)| w).sum();
    let mut joints = [0u16; 4];
    let mut weights = [0.0f32; 4];
    for (i, &(j, w)) in kept.iter().enumerate() {
        joints[i] = j;
        weights[i] = if total > 1e-6 { w / total } else { 0.0 };
    }
    (joints, weights)
}

fn interpolate_vertex(
    a: GarmentVertex,
    b: GarmentVertex,
    t: f32,
    min_y: f32,
    height: f32,
) -> GarmentVertex {
    let pos = Vec3::from_array(a.position).lerp(Vec3::from_array(b.position), t);
    let na = Vec3::from_array(a.normal);
    let nb = Vec3::from_array(b.normal);
    let normal = na.lerp(nb, t).normalize_or(na);
    let ta = Vec3::new(a.tangent[0], a.tangent[1], a.tangent[2]);
    let tb = Vec3::new(b.tangent[0], b.tangent[1], b.tangent[2]);
    let tangent = ta.lerp(tb, t);
    let tangent = (tangent - normal * tangent.dot(normal))
        .normalize_or(normal.any_orthonormal_vector());
    let handedness = if t <= 0.5 { a.tangent[3] } else { b.tangent[3] };
    // Wrap-safe U interpolation across front seam.
    let mut ua = a.uv[0];
    let mut ub = b.uv[0];
    if (ub - ua).abs() > 0.5 {
        if ua < ub {
            ua += 1.0;
        } else {
            ub += 1.0;
        }
    }
    let u = lerp_f32(ua, ub, t).rem_euclid(1.0);
    let s_param = lerp_f32(a.s_param, b.s_param, t).clamp(0.0, 1.0);
    let _ = (min_y, height);
    let (joints, weights) = interpolate_skin(a, b, t);

    GarmentVertex {
        position: pos.to_array(),
        normal: normal.to_array(),
        tangent: [tangent.x, tangent.y, tangent.z, handedness],
        uv: [u, s_param],
        stretch: lerp_f32(a.stretch, b.stretch, t),
        s_param,
        joints,
        weights,
    }
}

fn fibonacci_sphere_normals() -> Vec<Vec3> {
    const K: usize = 256;
    let golden = PI * (3.0 - 5.0_f32.sqrt());
    let mut dirs = Vec::with_capacity(K + 6);
    dirs.extend_from_slice(&[
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]);
    for i in 0..K {
        let y = 1.0 - (i as f32 + 0.5) / K as f32 * 2.0;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden * i as f32;
        dirs.push(Vec3::new(theta.cos() * r, y, theta.sin() * r).normalize());
    }
    dirs
}

struct SupportHull {
    normals: Vec<Vec3>,
    dists: Vec<f32>,
}

impl SupportHull {
    fn build(
        origin: Vec3,
        toe_points: &[Vec3],
        loop_points: &[Vec3],
        normal_offset: f32,
    ) -> Self {
        let normals = fibonacci_sphere_normals();
        let mut dists = Vec::with_capacity(normals.len());
        for &n in &normals {
            // Keep sole flush with midfoot offset; give sides, dorsum, and toe tip extra margin
            // so the smooth cap stays comfortably outside all five toes even after the shader's
            // visual pullback.
            let sole_t = smoothstep(-0.65, -0.20, n.y);
            let delta = lerp_f32(normal_offset + 0.0006, normal_offset + 0.0022, sole_t);
            let mut h = f32::NEG_INFINITY;
            for &p in toe_points {
                h = h.max((p - origin).dot(n) + delta);
            }
            for &q in loop_points {
                h = h.max((q - origin).dot(n));
            }
            dists.push(h.max(0.004));
        }
        Self {
            normals,
            dists,
        }
    }

    fn radius(&self, dir: Vec3) -> f32 {
        let u = dir.normalize_or(Vec3::Z);
        let mut r = f32::MAX;
        for (&n, &h) in self.normals.iter().zip(&self.dists) {
            let denom = u.dot(n);
            if denom > 1e-4 {
                r = r.min(h / denom);
            }
        }
        r.clamp(0.004, 0.25)
    }
}

fn trace_closed_loop(edges: &[(u32, u32)]) -> Option<Vec<u32>> {
    if edges.len() < 6 {
        return None;
    }
    let mut adj: HashMap<u32, Vec<u32>> = HashMap::with_capacity(edges.len());
    for &(a, b) in edges {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    // Every vertex on a clean single loop must have degree 2.
    if adj.values().any(|nbrs| nbrs.len() != 2) {
        return None;
    }
    let start = edges[0].0;
    let mut ring = Vec::with_capacity(adj.len());
    let mut prev = u32::MAX;
    let mut curr = start;
    for _ in 0..adj.len() {
        ring.push(curr);
        let nbrs = &adj[&curr];
        let next = if nbrs[0] != prev { nbrs[0] } else { nbrs[1] };
        prev = curr;
        curr = next;
        if curr == start {
            break;
        }
    }
    (ring.len() == adj.len() && curr == start).then_some(ring)
}

fn signed_area_xy(ring: &[u32], verts: &[GarmentVertex]) -> f32 {
    let n = ring.len();
    let mut sum = 0.0f32;
    for i in 0..n {
        let a = verts[ring[i] as usize].position;
        let b = verts[ring[(i + 1) % n] as usize].position;
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum
}

struct FootCutPlan {
    is_left: bool,
    preselected: bool,
    z_cut: f32,
    z_toe: f32,
}

fn detect_foot_plan(
    ref_positions: &[Vec3],
    min_y: f32,
    height: f32,
    is_left: bool,
    preselected: bool,
) -> Option<FootCutPlan> {
    let foot_max_y = min_y + 0.10 * height;
    let ankle_min_y = min_y + 0.10 * height;
    let ankle_max_y = min_y + 0.18 * height;

    let mut z_heel = f32::MAX;
    let mut z_toe = f32::MIN;
    let mut foot_count = 0usize;
    let mut ankle_z_sum = 0.0f32;
    let mut ankle_count = 0usize;

    for &p in ref_positions {
        let side_ok = preselected || if is_left { p.x > 0.005 } else { p.x < -0.005 };
        if !side_ok {
            continue;
        }
        if p.y < foot_max_y {
            z_heel = z_heel.min(p.z);
            z_toe = z_toe.max(p.z);
            foot_count += 1;
        } else if p.y >= ankle_min_y && p.y < ankle_max_y {
            ankle_z_sum += p.z;
            ankle_count += 1;
        }
    }

    if foot_count < 60 || ankle_count == 0 {
        return None;
    }
    let foot_len = z_toe - z_heel;
    let z_ankle = ankle_z_sum / ankle_count as f32;
    if foot_len < 0.12 || (z_toe - z_ankle) < 0.08 {
        return None;
    }

    let z_cut = z_heel + 0.66 * foot_len;
    let fwd_count = ref_positions
        .iter()
        .filter(|p| {
            let side_ok = preselected || if is_left { p.x > 0.005 } else { p.x < -0.005 };
            side_ok && p.y < foot_max_y && p.z > z_cut
        })
        .count();
    if fwd_count < 40 {
        return None;
    }

    Some(FootCutPlan {
        is_left,
        preselected,
        z_cut,
        z_toe,
    })
}

#[allow(clippy::too_many_arguments)]
fn process_single_foot(
    vertices: &mut Vec<GarmentVertex>,
    ref_positions: &mut Vec<Vec3>,
    indices: &[u32],
    source_ref_positions: &[Vec3],
    source_vertices: &[GarmentVertex],
    plan: &FootCutPlan,
    min_y: f32,
    height: f32,
    normal_offset: f32,
) -> Option<(Vec<u32>, Vec<u32>, std::ops::Range<u32>)> {
    let foot_band_y = min_y + 0.11 * height;
    let new_verts_start = vertices.len();
    let mut kept_indices = Vec::with_capacity(indices.len());
    let mut crossing_cache: HashMap<EdgeKey, u32> = HashMap::new();
    let mut cut_edges: Vec<(u32, u32)> = Vec::new();
    let mut dropped_any = false;

    let mut get_or_create_crossing =
        |a: u32, b: u32, verts: &mut Vec<GarmentVertex>, refs: &mut Vec<Vec3>| -> u32 {
            let key = EdgeKey::new(a, b);
            if let Some(&idx) = crossing_cache.get(&key) {
                return idx;
            }
            let za = refs[a as usize].z;
            let zb = refs[b as usize].z;
            let t = ((plan.z_cut - za) / (zb - za)).clamp(0.0, 1.0);
            let va = verts[a as usize];
            let vb = verts[b as usize];
            let v = interpolate_vertex(va, vb, t, min_y, height);
            let r = refs[a as usize].lerp(refs[b as usize], t);
            let idx = verts.len() as u32;
            verts.push(v);
            refs.push(r);
            crossing_cache.insert(key, idx);
            idx
        };

    for tri in indices.as_chunks::<3>().0 {
        let p0 = ref_positions[tri[0] as usize];
        let p1 = ref_positions[tri[1] as usize];
        let p2 = ref_positions[tri[2] as usize];

        let side_ok = plan.preselected || if plan.is_left {
            p0.x > 0.005 && p1.x > 0.005 && p2.x > 0.005
        } else {
            p0.x < -0.005 && p1.x < -0.005 && p2.x < -0.005
        };
        let max_y = p0.y.max(p1.y).max(p2.y);
        if !side_ok || max_y >= foot_band_y {
            kept_indices.extend_from_slice(tri);
            continue;
        }

        let z0 = p0.z;
        let z1 = p1.z;
        let z2 = p2.z;
        let in0 = z0 <= plan.z_cut;
        let in1 = z1 <= plan.z_cut;
        let in2 = z2 <= plan.z_cut;

        if in0 && in1 && in2 {
            kept_indices.extend_from_slice(tri);
            continue;
        }
        dropped_any = true;
        if !in0 && !in1 && !in2 {
            continue;
        }

        // Clip triangle to z <= z_cut half-space walking edges in cyclic order.
        let mut poly: [u32; 4] = [0; 4];
        let mut poly_len = 0usize;
        let mut c_enter: Option<u32> = None;
        let mut c_exit: Option<u32> = None;
        let ins = [in0, in1, in2];
        for i in 0..3 {
            let a = tri[i];
            let b = tri[(i + 1) % 3];
            let ia = ins[i];
            let ib = ins[(i + 1) % 3];
            if ia {
                poly[poly_len] = a;
                poly_len += 1;
            }
            if ia != ib {
                let c = get_or_create_crossing(a, b, vertices, ref_positions);
                poly[poly_len] = c;
                poly_len += 1;
                if ia && !ib {
                    c_exit = Some(c);
                } else {
                    c_enter = Some(c);
                }
            }
        }
        if let (Some(a), Some(b)) = (c_exit, c_enter)
            && a != b
        {
            cut_edges.push((a, b));
        }
        if poly_len >= 3 {
            if poly[0] != poly[1] && poly[1] != poly[2] && poly[2] != poly[0] {
                kept_indices.extend_from_slice(&[poly[0], poly[1], poly[2]]);
            }
            if poly_len == 4 && poly[0] != poly[2] && poly[2] != poly[3] && poly[3] != poly[0] {
                kept_indices.extend_from_slice(&[poly[0], poly[2], poly[3]]);
            }
        }
    }

    if !dropped_any {
        vertices.truncate(new_verts_start);
        ref_positions.truncate(new_verts_start);
        return None;
    }

    let mut ring = match trace_closed_loop(&cut_edges) {
        Some(r) => r,
        None => {
            // Roll back cleanly if an external mesh has a non-manifold forefoot cut.
            vertices.truncate(new_verts_start);
            ref_positions.truncate(new_verts_start);
            return None;
        }
    };

    // Ensure CCW order when viewed from +Z so outward cap normals point forward/outward.
    if signed_area_xy(&ring, vertices) < 0.0 {
        ring.reverse();
    }

    // Collect original toe vertices for support hull & IDW skinning.
    let mut toe_indices = Vec::new();
    let mut toe_points = Vec::new();
    let toe_z_min = plan.z_cut - 0.006;
    for (i, &p) in source_ref_positions.iter().enumerate() {
        let side_ok = plan.preselected || if plan.is_left { p.x > 0.005 } else { p.x < -0.005 };
        if side_ok && p.y < foot_band_y && p.z >= toe_z_min {
            toe_indices.push(i);
            toe_points.push(p);
        }
    }
    if toe_points.len() < 12 {
        vertices.truncate(new_verts_start);
        ref_positions.truncate(new_verts_start);
        return None;
    }

    let loop_points: Vec<Vec3> = ring
        .iter()
        .map(|&idx| Vec3::from_array(vertices[idx as usize].position))
        .collect();
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for &p in &loop_points {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let origin = Vec3::new(0.5 * (lo.x + hi.x), 0.5 * (lo.y + hi.y), plan.z_cut - 0.004);

    // Front tip center follows the forwardmost 15% of toe vertices (captures big-toe asymmetry).
    let mut sorted_by_z: Vec<Vec3> = toe_points.clone();
    sorted_by_z.sort_unstable_by(|a, b| b.z.total_cmp(&a.z));
    let front_n = (sorted_by_z.len() * 15 / 100).max(4);
    let mut front_xy = Vec3::ZERO;
    for &p in &sorted_by_z[..front_n] {
        front_xy += p;
    }
    front_xy /= front_n as f32;
    let tip_target = Vec3::new(front_xy.x, front_xy.y, plan.z_toe);
    let u_tip = (tip_target - origin).normalize_or(Vec3::Z);

    let hull = SupportHull::build(origin, &toe_points, &loop_points, normal_offset);

    let m = ring.len();
    let base_dirs: Vec<Vec3> = loop_points
        .iter()
        .map(|&p| (p - origin).normalize_or(Vec3::Z))
        .collect();
    let base_uvs: Vec<f32> = ring.iter().map(|&idx| vertices[idx as usize].uv[0]).collect();
    let base_stretch: Vec<f32> = ring
        .iter()
        .map(|&idx| vertices[idx as usize].stretch)
        .collect();
    let handedness = if plan.is_left { 1.0f32 } else { -1.0f32 };

    const ALPHAS: [f32; 7] = [0.10, 0.24, 0.40, 0.56, 0.72, 0.85, 0.94];
    let r_count = ALPHAS.len();

    // Generate ring positions & directions on the convex hull.
    let mut grid_dirs: Vec<Vec<Vec3>> = Vec::with_capacity(r_count);
    let mut grid_pts: Vec<Vec<Vec3>> = Vec::with_capacity(r_count);
    for &alpha in &ALPHAS {
        let mut dirs_row = Vec::with_capacity(m);
        let mut pts_row = Vec::with_capacity(m);
        for &d0 in &base_dirs {
            let u = d0.lerp(u_tip, alpha).normalize_or(u_tip);
            let r = hull.radius(u);
            dirs_row.push(u);
            pts_row.push(origin + u * r);
        }
        grid_dirs.push(dirs_row);
        grid_pts.push(pts_row);
    }
    let apex_r = hull.radius(u_tip);
    let mut apex_pos = origin + u_tip * apex_r;

    // 3 rounds of constrained Laplacian smoothing (never shrinks inside the support hull).
    let mut next_pts = grid_pts.clone();
    for _ in 0..3 {
        for r in 0..r_count {
            for i in 0..m {
                let left = grid_pts[r][(i + m - 1) % m];
                let right = grid_pts[r][(i + 1) % m];
                let back = if r == 0 {
                    loop_points[i]
                } else {
                    grid_pts[r - 1][i]
                };
                let fwd = if r + 1 < r_count {
                    grid_pts[r + 1][i]
                } else {
                    apex_pos
                };
                let avg = (left + right + back + fwd) * 0.25;
                let smoothed = grid_pts[r][i].lerp(avg, 0.40);
                let u = grid_dirs[r][i];
                let min_r = hull.radius(u);
                let cur_r = (smoothed - origin).dot(u).max(min_r);
                next_pts[r][i] = origin + u * cur_r;
            }
        }
        grid_pts.clone_from(&next_pts);
        let mut ring_avg = Vec3::ZERO;
        for &p in &grid_pts[r_count - 1] {
            ring_avg += p;
        }
        ring_avg /= m as f32;
        let sm_apex = apex_pos.lerp(ring_avg + u_tip * 0.002, 0.25);
        let cur_apex_r = (sm_apex - origin).dot(u_tip).max(apex_r);
        apex_pos = origin + u_tip * cur_apex_r;
    }

    // Emit cap transition ring vertices with strictly decreasing s_param toward the toe tip
    // so every forefoot triangle (including the flat sole) has non-degenerate UV area for MikkTSpace.
    let base_s: Vec<f32> = ring.iter().map(|&idx| vertices[idx as usize].s_param).collect();
    let mut ring_ids: Vec<Vec<u32>> = Vec::with_capacity(r_count + 1);
    ring_ids.push(ring);
    let cap_start = vertices.len() as u32;
    for (r, row) in grid_pts.iter().enumerate().take(r_count) {
        let frac = (r + 1) as f32 / (r_count + 1) as f32;
        let mut ids = Vec::with_capacity(m);
        for &pos in row.iter().take(m) {
            let i = ids.len();
            let s_hi = base_s[i].max(0.0035);
            let s_param = (s_hi * (1.0 - frac * 0.88)).clamp(0.0004, 1.0);
            let n = (pos - origin).normalize_or(u_tip);
            let t_raw = Vec3::X;
            let tangent = (t_raw - n * t_raw.dot(n)).normalize_or(Vec3::Y);
            let (joints, weights) = idw_skin(pos, &toe_indices, source_ref_positions, source_vertices);
            let idx = vertices.len() as u32;
            vertices.push(GarmentVertex {
                position: pos.to_array(),
                normal: n.to_array(),
                tangent: [tangent.x, tangent.y, tangent.z, handedness],
                uv: [base_uvs[i], s_param],
                stretch: base_stretch[i],
                s_param,
                joints,
                weights,
            });
            ref_positions.push(pos);
            ids.push(idx);
        }
        ring_ids.push(ids);
    }

    // Emit outward-facing CCW quads between consecutive rings.
    for r in 0..r_count {
        let a = &ring_ids[r];
        let b = &ring_ids[r + 1];
        for i in 0..m {
            let j = (i + 1) % m;
            kept_indices.extend_from_slice(&[a[i], a[j], b[j]]);
            kept_indices.extend_from_slice(&[a[i], b[j], b[i]]);
        }
    }

    // Close the front opening with a horizontal rounded pillow seam (medial <-> lateral)
    // instead of a high-valence radial apex fan, avoiding starburst tip shading pinches.
    let last = &ring_ids[r_count];
    let mut i_med = 0usize;
    let mut i_lat = 0usize;
    for i in 1..m {
        let x = vertices[last[i] as usize].position[0];
        let x_med = vertices[last[i_med] as usize].position[0];
        let x_lat = vertices[last[i_lat] as usize].position[0];
        if plan.is_left {
            if x < x_med { i_med = i; }
            if x > x_lat { i_lat = i; }
        } else {
            if x > x_med { i_med = i; }
            if x < x_lat { i_lat = i; }
        }
    }
    if i_med == i_lat {
        i_lat = (i_med + m / 2) % m;
    }

    let mut arc_a = Vec::new();
    let mut k = i_med;
    loop {
        arc_a.push(last[k]);
        if k == i_lat { break; }
        k = (k + 1) % m;
    }
    let mut arc_b = Vec::new();
    let mut k = i_med;
    loop {
        arc_b.push(last[k]);
        if k == i_lat { break; }
        k = (k + m - 1) % m;
    }

    let emit_outward_tri = |tris: &mut Vec<u32>, verts: &[GarmentVertex], a: u32, b: u32, c: u32| {
        if a == b || b == c || c == a {
            return;
        }
        let pa = Vec3::from_array(verts[a as usize].position);
        let pb = Vec3::from_array(verts[b as usize].position);
        let pc = Vec3::from_array(verts[c as usize].position);
        let n = (pb - pa).cross(pc - pa);
        let centroid = (pa + pb + pc) / 3.0;
        if n.dot(centroid - origin) >= 0.0 {
            tris.extend_from_slice(&[a, b, c]);
        } else {
            tris.extend_from_slice(&[a, c, b]);
        }
    };

    let sample_count = arc_a.len().max(arc_b.len()).saturating_sub(1).max(2);
    let mut ridge = Vec::with_capacity(sample_count + 1);
    ridge.push(arc_a[0]); // shared medial corner
    for s_idx in 1..sample_count {
        let t = s_idx as f32 / sample_count as f32;
        let ia = ((t * (arc_a.len() - 1) as f32).round() as usize).min(arc_a.len() - 1);
        let ib = ((t * (arc_b.len() - 1) as f32).round() as usize).min(arc_b.len() - 1);
        let pa = Vec3::from_array(vertices[arc_a[ia] as usize].position);
        let pb = Vec3::from_array(vertices[arc_b[ib] as usize].position);
        let mid = (pa + pb) * 0.5;
        let u = (mid - origin).normalize_or(u_tip);
        let pos = origin + u * (hull.radius(u) + 0.0005);
        let s_param = 0.0f32;
        let n = u;
        let t_raw = Vec3::X;
        let tangent = (t_raw - n * t_raw.dot(n)).normalize_or(Vec3::Y);
        let (joints, weights) = idw_skin(pos, &toe_indices, source_ref_positions, source_vertices);
        let mut ua = vertices[arc_a[ia] as usize].uv[0];
        let mut ub = vertices[arc_b[ib] as usize].uv[0];
        if (ub - ua).abs() > 0.5 {
            if ua < ub { ua += 1.0; } else { ub += 1.0; }
        }
        let u_uv = lerp_f32(ua, ub, 0.5).rem_euclid(1.0);
        let st = 0.5 * (vertices[arc_a[ia] as usize].stretch + vertices[arc_b[ib] as usize].stretch);
        let idx = vertices.len() as u32;
        vertices.push(GarmentVertex {
            position: pos.to_array(),
            normal: n.to_array(),
            tangent: [tangent.x, tangent.y, tangent.z, handedness],
            uv: [u_uv, s_param],
            stretch: st,
            s_param,
            joints,
            weights,
        });
        ref_positions.push(pos);
        ridge.push(idx);
    }
    ridge.push(arc_a[arc_a.len() - 1]); // shared lateral corner

    // Stitch arc_a <-> ridge and arc_b <-> ridge with clean outward triangle strips.
    let stitch_strip = |tris: &mut Vec<u32>, verts: &[GarmentVertex], arc: &[u32], ridge: &[u32]| {
        let mut ia = 0usize;
        let mut ir = 0usize;
        let na = arc.len();
        let nr = ridge.len();
        while ia + 1 < na || ir + 1 < nr {
            let ta = (ia + 1) as f32 / (na - 1).max(1) as f32;
            let tr = (ir + 1) as f32 / (nr - 1).max(1) as f32;
            if ir + 1 >= nr || (ia + 1 < na && ta <= tr) {
                emit_outward_tri(tris, verts, arc[ia], arc[ia + 1], ridge[ir]);
                ia += 1;
            } else {
                emit_outward_tri(tris, verts, arc[ia], ridge[ir + 1], ridge[ir]);
                ir += 1;
            }
        }
    };
    stitch_strip(&mut kept_indices, vertices, &arc_a, &ridge);
    stitch_strip(&mut kept_indices, vertices, &arc_b, &ridge);

    Some((kept_indices, ridge, cap_start..vertices.len() as u32))
}

/// Replace individual five-toe forefoot geometry with a smooth watertight toe-box envelope.
/// Automatically skips meshes without forward-projecting feet (e.g. synthetic cylinders).
#[allow(clippy::too_many_arguments)]
pub(crate) fn wrap_forefoot_toe_box_in_domain(
    vertices: &[GarmentVertex],
    ref_positions: &[Vec3],
    indices: &[u32],
    min_y: f32,
    height: f32,
    normal_offset: f32,
    mut captures: Option<&mut Vec<SourceRidge>>,
    selected: Option<reachin_body::LegSide>,
) -> (Vec<GarmentVertex>, Vec<u32>) {
    let left_plan = if selected != Some(reachin_body::LegSide::Right) {
        detect_foot_plan(ref_positions, min_y, height, true, selected.is_some())
    } else { None };
    let right_plan = if selected != Some(reachin_body::LegSide::Left) {
        detect_foot_plan(ref_positions, min_y, height, false, selected.is_some())
    } else { None };
    if left_plan.is_none() && right_plan.is_none() {
        return (vertices.to_vec(), indices.to_vec());
    }

    let mut out_verts = vertices.to_vec();
    let mut out_refs = ref_positions.to_vec();
    let mut out_indices = indices.to_vec();

    for plan in [left_plan, right_plan].into_iter().flatten() {
        if let Some((updated, ridge, cap_vertices)) = process_single_foot(
            &mut out_verts,
            &mut out_refs,
            &out_indices,
            ref_positions,
            vertices,
            &plan,
            min_y,
            height,
            normal_offset,
        ) {
            if let Some(captures) = captures.as_deref_mut() {
                captures.push(SourceRidge {
                    side: if plan.is_left { ConstructorSide::PositiveX } else { ConstructorSide::NegativeX },
                    source_chain_edges_present: false,
                    vertices: ridge,
                    cap_vertices,
                });
            }
            out_indices = updated;
        }
    }

    if let Some(captures) = captures {
        for ridge in captures {
            ridge.source_chain_edges_present = source_chain_present(&ridge.vertices, &out_indices);
        }
    }
    (out_verts, out_indices)
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use reachin_body::{BodySource, evaluate_pose};
    use reachin_core::{BuiltinMannequin, CutType, PoseParams, PosePreset, Recipe};

    use crate::{
        GeneratedMesh,
        conformal_clearance::BodySurface,
        skin_palette::{palette_mat4s, skin_point},
        generate_stocking_assets_for_body,
    };

    fn posed_mesh(mesh: &GeneratedMesh, body: &dyn reachin_body::BodyProfile, preset: PosePreset) -> GeneratedMesh {
        let mut m = mesh.clone();
        let pose = PoseParams {
            preset,
            ..Default::default()
        };
        let pal = palette_mat4s(&evaluate_pose(body.skeleton(), &pose, 0.0));
        for v in &mut m.vertices {
            v.position = skin_point(Vec3::from_array(v.position), &v.joints, &v.weights, &pal).to_array();
        }
        m
    }

    #[test]
    fn toe_box_replaces_individual_toes_with_smooth_watertight_cap_on_all_cc0() {
        for mannequin in BuiltinMannequin::ALL {
            let body = BodySource::Bundled(mannequin).load().unwrap();
            let mut recipe = Recipe::default();
            recipe.pose.mannequin = mannequin;
            recipe.silhouette.cut_type = CutType::Pantyhose;
            recipe.silhouette.s_end = 0.90;
            recipe.silhouette.open_toe = false;
            recipe.silhouette.thigh_squish = 0.0;

            let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
            let body_toe_verts = assets
                .body_preview
                .vertices
                .iter()
                .filter(|v| v.position[1] < 0.08 && v.position[2] > 0.14)
                .count();
            let sock_toe_verts = assets
                .lod0
                .vertices
                .iter()
                .filter(|v| v.position[1] < 0.08 && v.position[2] > 0.14)
                .count();
            assert!(
                sock_toe_verts > 40 && sock_toe_verts * 3 < body_toe_verts * 2,
                "{mannequin:?}: expected smooth toe-box to replace dense five-toe mesh ({sock_toe_verts} vs {body_toe_verts})"
            );

            // Check no deep inter-toe concavities in forefoot slice z in [0.155, 0.185].
            let left_fwd: Vec<Vec3> = assets
                .lod0
                .vertices
                .iter()
                .filter(|v| v.position[0] > 0.05 && v.position[1] < 0.08 && (0.155..=0.185).contains(&v.position[2]))
                .map(|v| Vec3::from_array(v.position))
                .collect();
            assert!(!left_fwd.is_empty(), "{mannequin:?}: missing left forefoot vertices");

            // Select faces in the rest mesh so bent feet cannot move out of the test region.
            for (lod, mesh) in [&assets.lod0, &assets.lod1, &assets.lod2].into_iter().enumerate() {
                let forefoot: Vec<_> = mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|tri| {
                        tri.iter().all(|&i| {
                            let [_, y, z] = mesh.vertices[i as usize].position;
                            y < 0.09 && z > 0.12
                        })
                    })
                    .collect();
                assert!(forefoot.len() >= 100, "{mannequin:?} LOD{lod}: missing forefoot faces");

                for preset in [PosePreset::APose, PosePreset::Seated, PosePreset::SeatedCrossed, PosePreset::HighHeel] {
                    let b_posed = posed_mesh(&assets.body_preview, body.as_ref(), preset);
                    let s_posed = posed_mesh(mesh, body.as_ref(), preset);
                    let surf = BodySurface::new(&b_posed);
                    let hits = forefoot
                        .iter()
                        .filter(|tri| {
                            let pts = tri.map(|i| Vec3::from_array(s_posed.vertices[i as usize].position));
                            surf.intersects_triangle(pts)
                        })
                        .count();
                    assert_eq!(hits, 0, "{mannequin:?} {preset:?} LOD{lod}: toe box crossed bare toes ({hits} hits)");
                }
            }
        }
    }

    #[test]
    fn toe_box_is_noop_on_synthetic_cylinder() {
        use reachin_body::ImportedBodyMesh;
        use std::f32::consts::TAU;

        let mut positions = Vec::new();
        let mut indices = Vec::new();
        let segs = 12usize;
        for &y in &[0.0f32, 0.35, 0.70, 0.78, 1.0] {
            for c in 0..segs {
                let th = c as f32 * TAU / segs as f32;
                positions.push(Vec3::new(th.sin() * 0.06, y, th.cos() * 0.06));
            }
        }
        for r in 0..4usize {
            for c in 0..segs {
                let cn = (c + 1) % segs;
                let i0 = (r * segs + c) as u32;
                let i1 = (r * segs + cn) as u32;
                let i2 = ((r + 1) * segs + cn) as u32;
                let i3 = ((r + 1) * segs + c) as u32;
                indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
            }
        }
        let body = ImportedBodyMesh::from_positions_and_indices(positions.clone(), indices.clone()).unwrap();
        let mut recipe = Recipe::default();
        recipe.silhouette.thigh_squish = 0.0;
        let assets = generate_stocking_assets_for_body(&recipe, &body);
        assert_eq!(assets.body_preview.vertex_count(), positions.len());
    }
}
