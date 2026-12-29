//! Geometric query, pseudo-normal, and edge-triangle piercing helpers for
//! `super` (`external_contact::static_solver`).
//!
//! All quantities operate in canonical right-handed Y-up meters.
//! Returned distances are purely geometric clearance/interference and are
//! **NEVER** interpreted as physical contact pressure.

use reachin_core::external_contact::{
    SignedStatus, ValidatedCollider, ValidatedSurface, query_point,
};

pub(super) const EPS_GEOM: f64 = 1e-12;
pub(super) const EPS_INTERSECT: f64 = 1e-12;

#[inline]
pub(super) fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub(super) fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub(super) fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
pub(super) fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub(super) fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
pub(super) fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

#[inline]
pub(super) fn normalize3(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = norm3(a);
    if !n.is_finite() || n <= EPS_GEOM {
        return None;
    }
    Some(scale3(a, 1.0 / n))
}

#[inline]
pub(super) fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    norm3(sub3(a, b))
}

#[inline]
pub(super) fn is_finite3(a: [f64; 3]) -> bool {
    a[0].is_finite() && a[1].is_finite() && a[2].is_finite()
}

#[inline]
pub(super) fn triangle_area(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    0.5 * norm3(cross3(sub3(b, a), sub3(c, a)))
}

#[inline]
pub(super) fn triangle_normal_raw(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    cross3(sub3(b, a), sub3(c, a))
}

pub(super) fn compute_vertex_normals(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Vec<[f64; 3]> {
    let mut normals = vec![[0.0f64; 3]; vertices.len()];
    for &[a, b, c] in triangles {
        let va = vertices[a as usize];
        let vb = vertices[b as usize];
        let vc = vertices[c as usize];
        let n = triangle_normal_raw(va, vb, vc);
        for id in [a, b, c] {
            let slot = &mut normals[id as usize];
            *slot = add3(*slot, n);
        }
    }
    for n in &mut normals {
        *n = normalize3(*n).unwrap_or([0.0, 1.0, 0.0]);
    }
    normals
}

#[derive(Clone, Copy, Debug)]
enum FeatureKind {
    Face,
    Edge(u32, u32),
    Vertex(u32),
}

fn closest_point_on_triangle(
    p: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    tri: [u32; 3],
) -> ([f64; 3], f64, FeatureKind) {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, norm3(sub3(p, a)), FeatureKind::Vertex(tri[0]));
    }

    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, norm3(sub3(p, b)), FeatureKind::Vertex(tri[1]));
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = add3(a, scale3(ab, v));
        return (q, norm3(sub3(p, q)), FeatureKind::Edge(tri[0], tri[1]));
    }

    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, norm3(sub3(p, c)), FeatureKind::Vertex(tri[2]));
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = add3(a, scale3(ac, w));
        return (q, norm3(sub3(p, q)), FeatureKind::Edge(tri[0], tri[2]));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = add3(b, scale3(sub3(c, b), w));
        return (q, norm3(sub3(p, q)), FeatureKind::Edge(tri[1], tri[2]));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = add3(a, add3(scale3(ab, v), scale3(ac, w)));
    (q, norm3(sub3(p, q)), FeatureKind::Face)
}

fn feature_pseudo_normal(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
    best_tri: usize,
    feature: FeatureKind,
) -> [f64; 3] {
    match feature {
        FeatureKind::Face => {
            let [a, b, c] = triangles[best_tri];
            let n = triangle_normal_raw(
                vertices[a as usize],
                vertices[b as usize],
                vertices[c as usize],
            );
            normalize3(n).unwrap_or([0.0, 1.0, 0.0])
        }
        FeatureKind::Edge(u, v) => {
            let mut sum = [0.0; 3];
            for tri in triangles {
                if tri.contains(&u) && tri.contains(&v) {
                    let n = triangle_normal_raw(
                        vertices[tri[0] as usize],
                        vertices[tri[1] as usize],
                        vertices[tri[2] as usize],
                    );
                    if let Some(unit) = normalize3(n) {
                        sum = add3(sum, unit);
                    }
                }
            }
            normalize3(sum).unwrap_or([0.0, 1.0, 0.0])
        }
        FeatureKind::Vertex(vid) => {
            let mut sum = [0.0; 3];
            for tri in triangles {
                if let Some(pos) = tri.iter().position(|&idx| idx == vid) {
                    let i0 = tri[pos] as usize;
                    let i1 = tri[(pos + 1) % 3] as usize;
                    let i2 = tri[(pos + 2) % 3] as usize;
                    let e1 = sub3(vertices[i1], vertices[i0]);
                    let e2 = sub3(vertices[i2], vertices[i0]);
                    let n = cross3(e1, e2);
                    if let (Some(u1), Some(u2), Some(un)) =
                        (normalize3(e1), normalize3(e2), normalize3(n))
                    {
                        let angle = dot3(u1, u2).clamp(-1.0, 1.0).acos();
                        sum = add3(sum, scale3(un, angle));
                    }
                }
            }
            normalize3(sum).unwrap_or([0.0, 1.0, 0.0])
        }
    }
}

pub(super) struct ClosestMeshResult {
    pub tri_idx: usize,
    pub closest: [f64; 3],
    pub pseudo_normal: [f64; 3],
}

pub(super) fn closest_mesh_point(
    p: [f64; 3],
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> ClosestMeshResult {
    let mut best_tri = 0usize;
    let mut best_pt = vertices[0];
    let mut best_dist = f64::INFINITY;
    let mut best_feat = FeatureKind::Face;

    for (ti, tri) in triangles.iter().enumerate() {
        let (pt, dist, feat) = closest_point_on_triangle(
            p,
            vertices[tri[0] as usize],
            vertices[tri[1] as usize],
            vertices[tri[2] as usize],
            *tri,
        );
        if dist < best_dist {
            best_dist = dist;
            best_pt = pt;
            best_tri = ti;
            best_feat = feat;
        }
    }

    let pseudo_normal = feature_pseudo_normal(vertices, triangles, best_tri, best_feat);
    ClosestMeshResult {
        tri_idx: best_tri,
        closest: best_pt,
        pseudo_normal,
    }
}

/// Evaluates a world-space point against a `ValidatedCollider` and additionally
/// computes an outward push normal pointing toward `SignedStatus::Outside`.
pub(super) struct ColliderPointEval {
    pub distance_m: f64,
    pub sign: SignedStatus,
    pub source_triangle: Option<u32>,
    pub push_normal_world: Option<[f64; 3]>,
}

pub(super) fn eval_collider_point(
    collider: &ValidatedCollider,
    point_m: [f64; 3],
) -> ColliderPointEval {
    let q = query_point(collider, point_m);
    if q.sign == SignedStatus::Unknown {
        return ColliderPointEval {
            distance_m: q.min_distance_m,
            sign: q.sign,
            source_triangle: q.source_triangle,
            push_normal_world: None,
        };
    }

    let p_local = collider.transform.inverse_transform_point(point_m);
    let n_local = match &collider.surface {
        ValidatedSurface::AnalyticPlane { normal, .. } => Some(*normal),
        ValidatedSurface::AnalyticBox { min, max, .. } => Some(box_outward_normal(p_local, *min, *max)),
        ValidatedSurface::ClosedSolid {
            vertices,
            triangles,
            expected_inward,
        } => {
            let res = closest_mesh_point(p_local, vertices, triangles);
            let n = if *expected_inward {
                scale3(res.pseudo_normal, -1.0)
            } else {
                res.pseudo_normal
            };
            Some(n)
        }
        ValidatedSurface::OpenSingleSided {
            vertices,
            triangles,
            contact_normal_sign,
            ..
        } => {
            let res = closest_mesh_point(p_local, vertices, triangles);
            Some(scale3(res.pseudo_normal, *contact_normal_sign))
        }
        ValidatedSurface::ThinSheet {
            vertices,
            triangles,
            ..
        } => {
            let res = closest_mesh_point(p_local, vertices, triangles);
            let diff = sub3(p_local, res.closest);
            normalize3(diff).or(Some(res.pseudo_normal))
        }
    };

    let push_normal_world =
        n_local.and_then(|nl| normalize3(collider.transform.transform_vector(nl)));

    ColliderPointEval {
        distance_m: q.min_distance_m,
        sign: q.sign,
        source_triangle: q.source_triangle,
        push_normal_world,
    }
}

fn box_outward_normal(p: [f64; 3], min: [f64; 3], max: [f64; 3]) -> [f64; 3] {
    let clamped = [
        p[0].clamp(min[0], max[0]),
        p[1].clamp(min[1], max[1]),
        p[2].clamp(min[2], max[2]),
    ];
    let diff = sub3(p, clamped);
    if let Some(n) = normalize3(diff) {
        return n;
    }
    // Inside box: push out through the nearest face.
    let dists = [
        (p[0] - min[0], [-1.0, 0.0, 0.0]),
        (max[0] - p[0], [1.0, 0.0, 0.0]),
        (p[1] - min[1], [0.0, -1.0, 0.0]),
        (max[1] - p[1], [0.0, 1.0, 0.0]),
        (p[2] - min[2], [0.0, 0.0, -1.0]),
        (max[2] - p[2], [0.0, 0.0, 1.0]),
    ];
    dists
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, n)| n)
        .unwrap_or([0.0, 1.0, 0.0])
}

/// Möller–Trumbore segment `[p0, p1]` vs triangle `[a, b, c]` intersection test.
/// Returns `true` if the closed segment intersects the triangle interior or boundary.
pub(super) fn segment_intersects_triangle(
    p0: [f64; 3],
    p1: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
) -> bool {
    let dir = sub3(p1, p0);
    let e1 = sub3(b, a);
    let e2 = sub3(c, a);
    let h = cross3(dir, e2);
    let det = dot3(e1, h);
    if det.abs() <= EPS_INTERSECT {
        return false;
    }
    let inv_det = 1.0 / det;
    let s = sub3(p0, a);
    let u = inv_det * dot3(s, h);
    if !(-EPS_INTERSECT..=1.0 + EPS_INTERSECT).contains(&u) {
        return false;
    }
    let q = cross3(s, e1);
    let v = inv_det * dot3(dir, q);
    if v < -EPS_INTERSECT || u + v > 1.0 + EPS_INTERSECT {
        return false;
    }
    let t = inv_det * dot3(e2, q);
    (-EPS_INTERSECT..=1.0 + EPS_INTERSECT).contains(&t)
}

/// Returns `Some(obs_tri_index)` if triangle `[a, b, c]` intersects any triangle
/// of `(obs_verts, obs_tris)` via either edge-vs-triangle piercing.
pub(super) fn triangle_pierces_mesh(
    tri: [[f64; 3]; 3],
    obs_verts: &[[f64; 3]],
    obs_tris: &[[u32; 3]],
) -> Option<u32> {
    let tri_edges = [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])];
    for (ti, &[i0, i1, i2]) in obs_tris.iter().enumerate() {
        let o0 = obs_verts[i0 as usize];
        let o1 = obs_verts[i1 as usize];
        let o2 = obs_verts[i2 as usize];
        // Sock edge crossing obstacle face
        for &(p0, p1) in &tri_edges {
            if segment_intersects_triangle(p0, p1, o0, o1, o2) {
                return Some(ti as u32);
            }
        }
        // Obstacle edge crossing sock face
        for &(q0, q1) in &[(o0, o1), (o1, o2), (o2, o0)] {
            if segment_intersects_triangle(q0, q1, tri[0], tri[1], tri[2]) {
                return Some(ti as u32);
            }
        }
    }
    None
}

/// Returns `true` if any of the 12 edges of an axis-aligned box `[min, max]`
/// intersects triangle `[a, b, c]`.
pub(super) fn triangle_pierces_box(tri: [[f64; 3]; 3], min: [f64; 3], max: [f64; 3]) -> bool {
    let c = [
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    let edges = [
        (0, 1), (1, 2), (2, 3), (3, 0),
        (4, 5), (5, 6), (6, 7), (7, 4),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    for (u, v) in edges {
        if segment_intersects_triangle(c[u], c[v], tri[0], tri[1], tri[2]) {
            return true;
        }
    }
    false
}

/// Generates barycentric sample coordinates covering the triangle interior and
/// mid-edges. Always includes the 3 edge midpoints and centroid.
pub(super) fn triangle_interior_barycentrics(steps: usize) -> Vec<[f64; 3]> {
    let n = steps.max(2);
    let mut out = Vec::new();
    for i in 0..=n {
        for j in 0..=(n - i) {
            let k = n - i - j;
            // Skip pure vertices (already evaluated per-vertex)
            if i == n || j == n || k == n {
                continue;
            }
            let nf = n as f64;
            out.push([i as f64 / nf, j as f64 / nf, k as f64 / nf]);
        }
    }
    // Always include centroid explicitly for odd `steps`
    let centroid = [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0];
    if !out
        .iter()
        .any(|b| (b[0] - centroid[0]).abs() < 1e-6 && (b[1] - centroid[1]).abs() < 1e-6)
    {
        out.push(centroid);
    }
    out
}

#[inline]
pub(super) fn bary_interp3(tri: [[f64; 3]; 3], b: [f64; 3]) -> [f64; 3] {
    [
        tri[0][0] * b[0] + tri[1][0] * b[1] + tri[2][0] * b[2],
        tri[0][1] * b[0] + tri[1][1] * b[1] + tri[2][1] * b[2],
        tri[0][2] * b[0] + tri[1][2] * b[1] + tri[2][2] * b[2],
    ]
}

/// Checks if a sock triangle (transformed into local collider space) pierces a
/// validated collider's surface via exact edge-triangle / box-edge tests.
pub(super) fn triangle_pierces_collider_surface(
    collider: &ValidatedCollider,
    tri_world: [[f64; 3]; 3],
) -> Option<Option<u32>> {
    let tri_local = tri_world.map(|p| collider.transform.inverse_transform_point(p));
    match &collider.surface {
        ValidatedSurface::ClosedSolid {
            vertices,
            triangles,
            ..
        }
        | ValidatedSurface::OpenSingleSided {
            vertices,
            triangles,
            ..
        }
        | ValidatedSurface::ThinSheet {
            vertices,
            triangles,
            ..
        } => triangle_pierces_mesh(tri_local, vertices, triangles).map(Some),
        ValidatedSurface::AnalyticBox { min, max, .. } => {
            if triangle_pierces_box(tri_local, *min, *max) {
                Some(None)
            } else {
                None
            }
        }
        ValidatedSurface::AnalyticPlane { .. } => None,
    }
}
