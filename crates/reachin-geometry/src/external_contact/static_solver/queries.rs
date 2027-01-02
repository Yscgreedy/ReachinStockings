//! Exact geometric queries, closed-shell body certification, SAT box tests,
//! and triangle-triangle clearance checks for `external_contact::static_solver`.
//!
//! All quantities operate in canonical right-handed Y-up meters.
//! Returned distances are purely geometric clearance/interference and are
//! **NEVER** interpreted as physical contact pressure.

use glam::DVec3;
use reachin_core::external_contact::{
    SignedStatus, ValidatedCollider, ValidatedSurface, query_point,
};

use crate::continuous_contact::{self, Face, Id, Surface, Verdict};

pub(super) const EPS_GEOM: f64 = 1e-12;
/// Match the bounded scene domain of continuous_contact, preventing
/// cancellation in world/local transforms from erasing real clearance.
pub(super) const MAX_CERTIFICATION_COORD_M: f64 = 100.0;

#[inline]
pub(super) fn in_numeric_domain(p: [f64; 3]) -> bool {
    p.iter()
        .all(|x| x.is_finite() && x.abs() <= MAX_CERTIFICATION_COORD_M)
}

pub(super) const EPS_SURFACE: f64 = 1e-9;
pub(super) const EPS_AREA_SQ: f64 = 1e-18;
const SOLID_ANGLE_EPS: f64 = 1e-6;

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
pub(super) fn to_dvec3(p: [f64; 3]) -> DVec3 {
    DVec3::new(p[0], p[1], p[2])
}

#[inline]
pub(super) fn triangle_normal_raw(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    cross3(sub3(b, a), sub3(c, a))
}

#[inline]
pub(super) fn triangle_area(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    0.5 * norm3(triangle_normal_raw(a, b, c))
}

#[inline]
pub(super) fn triangle_area_sq(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let n = triangle_normal_raw(a, b, c);
    0.25 * dot3(n, n)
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
        *n = normalize3(*n).unwrap_or([0.0, 0.0, 0.0]);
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
) -> Option<[f64; 3]> {
    match feature {
        FeatureKind::Face => {
            let [a, b, c] = triangles[best_tri];
            let n = triangle_normal_raw(
                vertices[a as usize],
                vertices[b as usize],
                vertices[c as usize],
            );
            normalize3(n)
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
            normalize3(sum)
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
            normalize3(sum)
        }
    }
}

pub(super) struct ClosestMeshResult {
    pub tri_idx: usize,
    pub closest: [f64; 3],
    pub dist_m: f64,
    pub pseudo_normal: Option<[f64; 3]>,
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
        dist_m: best_dist,
        pseudo_normal,
    }
}

/// Certifies that a stationary body mesh is a connected, closed, outward-oriented,
/// single-fan, non-self-intersecting manifold shell within the supported `±100 m`
/// domain by delegating to `continuous_contact::certify`.
pub(super) fn certify_body_mesh(vertices: &[[f64; 3]], triangles: &[[u32; 3]]) -> bool {
    let faces: Vec<Face> = triangles
        .iter()
        .enumerate()
        .map(|(ti, &tri)| {
            let pts = tri.map(|idx| to_dvec3(vertices[idx as usize]));
            Face {
                id: Id {
                    piece_id: 0,
                    primitive_id: ti as u32,
                },
                surface: Surface::Body,
                physical_vertex_id: tri,
                start: pts,
                end: pts,
                hard_m: 0.0,
                activation_m: 0.0,
            }
        })
        .collect();
    continuous_contact::certify(&faces).verdict == Verdict::CertifiedClear
}

/// Computes Van Oosterom–Strackee oriented solid angle for a certified closed,
/// outward-wound mesh.
///
/// Returns `Some(true)` strictly outside (`|angle| < 1e-6`), `Some(false)`
/// strictly inside (`||angle| - 4π| < 1e-6`), or `None` when ambiguous.
pub(super) fn point_solid_angle_outside(
    p: [f64; 3],
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Option<bool> {
    let pd = to_dvec3(p);
    let mut total = 0.0_f64;
    for &tri in triangles {
        let a = to_dvec3(vertices[tri[0] as usize]) - pd;
        let b = to_dvec3(vertices[tri[1] as usize]) - pd;
        let c = to_dvec3(vertices[tri[2] as usize]) - pd;
        let la = a.length();
        let lb = b.length();
        let lc = c.length();
        if !la.is_finite()
            || !lb.is_finite()
            || !lc.is_finite()
            || la <= EPS_SURFACE
            || lb <= EPS_SURFACE
            || lc <= EPS_SURFACE
        {
            return None;
        }
        let na = a / la;
        let nb = b / lb;
        let nc = c / lc;
        let num = na.dot(nb.cross(nc));
        let den = 1.0 + na.dot(nb) + nb.dot(nc) + nc.dot(na);
        total += 2.0 * num.atan2(den);
    }
    if !total.is_finite() {
        return None;
    }
    let abs_angle = total.abs();
    if abs_angle < SOLID_ANGLE_EPS {
        Some(true)
    } else if (abs_angle - 4.0 * std::f64::consts::PI).abs() < SOLID_ANGLE_EPS {
        Some(false)
    } else {
        None
    }
}

/// Evaluates a world-space point against a `ValidatedCollider`, returning the
/// constraint-side sign (`Outside` = allowed, `Inside` = violating) and push
/// normal pointing toward the allowed side.
pub(super) struct ColliderPointEval {
    pub clearance_m: f64,
    pub sign: SignedStatus,
    pub source_triangle: Option<u32>,
    pub push_normal_world: Option<[f64; 3]>,
}

pub(super) fn eval_collider_point(
    collider: &ValidatedCollider,
    point_m: [f64; 3],
) -> ColliderPointEval {
    if !in_numeric_domain(point_m) {
        return ColliderPointEval {
            clearance_m: f64::NAN,
            sign: SignedStatus::Unknown,
            source_triangle: None,
            push_normal_world: None,
        };
    }
    let p_local = collider.transform.inverse_transform_point(point_m);
    if !in_numeric_domain(p_local) {
        return ColliderPointEval {
            clearance_m: f64::NAN,
            sign: SignedStatus::Unknown,
            source_triangle: None,
            push_normal_world: None,
        };
    }
    let q = query_point(collider, point_m);
    if q.sign == SignedStatus::Unknown || !q.min_distance_m.is_finite() {
        return ColliderPointEval {
            clearance_m: q.min_distance_m,
            sign: SignedStatus::Unknown,
            source_triangle: q.source_triangle,
            push_normal_world: None,
        };
    }

    let (clearance_m, sign, n_local) = match &collider.surface {
        ValidatedSurface::AnalyticPlane { normal, .. } => (q.min_distance_m, q.sign, Some(*normal)),
        ValidatedSurface::AnalyticBox {
            min,
            max,
            interior_allowed,
        } => {
            let outward = box_outward_normal(p_local, *min, *max);
            if *interior_allowed {
                let flipped_sign = match q.sign {
                    SignedStatus::Inside => SignedStatus::Outside,
                    SignedStatus::Outside => SignedStatus::Inside,
                    other => other,
                };
                (-q.min_distance_m, flipped_sign, Some(scale3(outward, -1.0)))
            } else {
                (q.min_distance_m, q.sign, Some(outward))
            }
        }
        ValidatedSurface::ClosedSolid {
            vertices,
            triangles,
            expected_inward,
        } => {
            let res = closest_mesh_point(p_local, vertices, triangles);
            let n = res.pseudo_normal.map(|pn| {
                if *expected_inward {
                    scale3(pn, -1.0)
                } else {
                    pn
                }
            });
            (q.min_distance_m, q.sign, n)
        }
        ValidatedSurface::OpenSingleSided {
            vertices,
            triangles,
            contact_normal_sign,
            ..
        } => {
            let res = closest_mesh_point(p_local, vertices, triangles);
            let n = res.pseudo_normal.map(|pn| scale3(pn, *contact_normal_sign));
            (q.min_distance_m, q.sign, n)
        }
        ValidatedSurface::ThinSheet {
            vertices,
            triangles,
            ..
        } => {
            let res = closest_mesh_point(p_local, vertices, triangles);
            let diff = sub3(p_local, res.closest);
            let n = normalize3(diff).or(res.pseudo_normal);
            (q.min_distance_m, q.sign, n)
        }
    };

    let push_normal_world =
        n_local.and_then(|nl| normalize3(collider.transform.transform_vector(nl)));

    ColliderPointEval {
        clearance_m,
        sign,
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

/// The interpolated offset shell lies inside the convex hull of its six
/// endpoints. Witness axes below separate this entire hull, not just the two
/// caps or the three offset segments. Extra candidate axes are safe: only a
/// strictly tested projection separation can certify clearance.
#[derive(Clone, Copy)]
pub(super) struct ThicknessHull {
    points: [DVec3; 6],
}

impl ThicknessHull {
    pub(super) fn new(inner: [[f64; 3]; 3], outer: [[f64; 3]; 3]) -> Self {
        Self {
            points: [inner[0], inner[1], inner[2], outer[0], outer[1], outer[2]].map(to_dvec3),
        }
    }

    fn edges(&self) -> impl Iterator<Item = DVec3> + '_ {
        (0..6).flat_map(move |i| (i + 1..6).map(move |j| self.points[j] - self.points[i]))
    }

    fn face_axes(&self) -> impl Iterator<Item = DVec3> + '_ {
        (0..6).flat_map(move |i| {
            (i + 1..6).flat_map(move |j| {
                (j + 1..6).map(move |k| {
                    (self.points[j] - self.points[i]).cross(self.points[k] - self.points[i])
                })
            })
        })
    }

    /// A conservative positive lower bound on clearance; zero means no
    /// separating witness, not proof of physical penetration.
    fn triangle_gap(&self, other: [DVec3; 3]) -> f64 {
        let other_edges = [
            other[1] - other[0],
            other[2] - other[1],
            other[0] - other[2],
        ];
        self.face_axes()
            .chain([other_edges[0].cross(other_edges[1])])
            .chain(self.edges().flat_map(|e| other_edges.map(|o| e.cross(o))))
            .filter_map(|axis| {
                let axis = axis.try_normalize()?;
                let origin = self.points[0];
                let (amin, amax) = project(&self.points, origin, axis)?;
                let (bmin, bmax) = project(&other, origin, axis)?;
                Some((bmin - amax).max(amin - bmax))
            })
            .fold(0.0, f64::max)
    }

    fn intersects_box_interior(&self, min: [f64; 3], max: [f64; 3], tol: f64) -> bool {
        let min = to_dvec3(min);
        let max = to_dvec3(max);
        let center = min * 0.5 + max * 0.5;
        let half = max * 0.5 - min * 0.5;
        // Allow the numerical tolerance, without shrinking a tiny box away.
        let half = half - DVec3::splat(tol).min(half * 0.5);
        let basis = [DVec3::X, DVec3::Y, DVec3::Z];
        !basis
            .into_iter()
            .chain(self.face_axes())
            .chain(self.edges().flat_map(|e| basis.map(|b| e.cross(b))))
            .any(|axis| {
                let Some(axis) = axis.try_normalize() else {
                    return false;
                };
                let Some((lo, hi)) = project(&self.points, center, axis) else {
                    return false;
                };
                let pulse = half.dot(axis.abs());
                pulse.is_finite() && (lo >= pulse || hi <= -pulse)
            })
    }
}

fn project(points: &[DVec3], origin: DVec3, axis: DVec3) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for p in points {
        let d = (*p - origin).dot(axis);
        if !d.is_finite() {
            return None;
        }
        lo = lo.min(d);
        hi = hi.max(d);
    }
    Some((lo, hi))
}

pub(super) struct ExactTriangleHit {
    pub pierced: bool,
    pub min_distance_m: Option<f64>,
    pub source_triangle: Option<u32>,
}

pub(super) fn exact_triangle_body_mesh_check(
    hull: &ThicknessHull,
    body_verts: &[[f64; 3]],
    body_tris: &[[u32; 3]],
) -> ExactTriangleHit {
    let mut hit = ExactTriangleHit {
        pierced: false,
        min_distance_m: None,
        source_triangle: None,
    };
    for (ti, bt) in body_tris.iter().enumerate() {
        let gap = hull.triangle_gap(bt.map(|idx| to_dvec3(body_verts[idx as usize])));
        if hit.min_distance_m.is_none_or(|d| gap < d) {
            hit.min_distance_m = Some(gap);
            hit.source_triangle = Some(ti as u32);
        }
        if gap <= EPS_GEOM {
            hit.pierced = true;
            return hit;
        }
    }
    hit
}

/// Conservative whole-hull clearance for free space outside a box or a
/// thin-sheet triangle dilated by its half thickness. Analytic half-spaces,
/// convex box containers and convex validity bounds are checked at all six
/// hull endpoints by the caller.
pub(super) fn exact_triangle_collider_check(
    collider: &ValidatedCollider,
    inner_tri_world: [[f64; 3]; 3],
    outer_tri_world: [[f64; 3]; 3],
    tol: f64,
) -> ExactTriangleHit {
    let mut hit = ExactTriangleHit {
        pierced: false,
        min_distance_m: None,
        source_triangle: None,
    };
    match &collider.surface {
        ValidatedSurface::AnalyticPlane { .. }
        | ValidatedSurface::AnalyticBox {
            interior_allowed: true,
            ..
        } => {}
        ValidatedSurface::AnalyticBox {
            min,
            max,
            interior_allowed: false,
        } => {
            let local = |p| collider.transform.inverse_transform_point(p);
            let hull = ThicknessHull::new(inner_tri_world.map(local), outer_tri_world.map(local));
            if hull.intersects_box_interior(*min, *max, tol) {
                hit.pierced = true;
                hit.min_distance_m = Some(0.0);
            }
        }
        ValidatedSurface::ThinSheet {
            vertices,
            triangles,
            ..
        }
        | ValidatedSurface::ClosedSolid {
            vertices,
            triangles,
            ..
        }
        | ValidatedSurface::OpenSingleSided {
            vertices,
            triangles,
            ..
        } => {
            let local = |p| collider.transform.inverse_transform_point(p);
            let hull = ThicknessHull::new(inner_tri_world.map(local), outer_tri_world.map(local));
            let radius = match &collider.surface {
                ValidatedSurface::ThinSheet {
                    half_thickness_m, ..
                } => *half_thickness_m,
                _ => 0.0,
            };
            for (ti, ot) in triangles.iter().enumerate() {
                let gap = hull.triangle_gap(ot.map(|idx| to_dvec3(vertices[idx as usize])));
                let signed_bound = gap - radius;
                if hit.min_distance_m.is_none_or(|d| signed_bound < d) {
                    hit.min_distance_m = Some(signed_bound);
                    hit.source_triangle = Some(ti as u32);
                }
                if gap <= EPS_GEOM || signed_bound < -tol {
                    hit.pierced = true;
                    return hit;
                }
            }
        }
    }
    hit
}
