//! Conservative certificates for the optional #119 simultaneous displacement.
//! The old single-vertex tetrahedron and static #110 paths are not changed.

use glam::DVec3;

use super::CLEARANCE_EPSILON_M;

const MAX_INTERVAL_DEPTH: u8 = 7;
const ANGULAR_TOLERANCE: f64 = 1e-8;
const NEAR_PARALLEL: f64 = 1e-7;
const MIN_WEDGE_SINE: f64 = 1e-12;

fn separated(hull: &[DVec3; 6], target: &[DVec3; 3], axis: DVec3, margin: f64) -> bool {
    let length = axis.length();
    if !length.is_finite() || length <= 1e-30 {
        return false;
    }
    let axis = axis / length;
    let project = |points: &[DVec3]| {
        let mut interval = (f64::INFINITY, f64::NEG_INFINITY);
        for p in points {
            let s = (*p - hull[0]).dot(axis);
            if !s.is_finite() {
                return None;
            }
            interval = (interval.0.min(s), interval.1.max(s));
        }
        Some(interval)
    };
    let (Some(a), Some(b)) = (project(hull), project(target)) else {
        return false;
    };
    let gap = margin + CLEARANCE_EPSILON_M;
    a.1 + gap < b.0 || b.1 + gap < a.0
}

// The triangle at any t in [0,1] lies in the convex hull of its six endpoint
// vertices (linear interpolation followed by nonnegative barycentric weights).
// Every returned separating axis is a certificate for that entire interval.
// Axes are intentionally conservative; failure to find one is not proof of hit.
fn interval_separated(old: [DVec3; 3], new: [DVec3; 3], target: &[DVec3; 3], margin: f64) -> bool {
    let hull = [old[0], old[1], old[2], new[0], new[1], new[2]];
    let separates = |axis| separated(&hull, target, axis, margin);
    let target_edges = [
        target[1] - target[0],
        target[2] - target[1],
        target[0] - target[2],
    ];
    let target_normal = target_edges[0].cross(target_edges[1]);
    if [DVec3::X, DVec3::Y, DVec3::Z, target_normal]
        .into_iter()
        .any(separates)
    {
        return true;
    }
    for edge in target_edges {
        if separates(target_normal.cross(edge)) {
            return true;
        }
    }
    // All pair directions and all triple normals include the actual hull
    // edge/face directions, even if the endpoints make a non-simple prism.
    let mut hull_edges = [DVec3::ZERO; 15];
    let mut n = 0;
    for i in 0..6 {
        for j in i + 1..6 {
            let edge = hull[j] - hull[i];
            hull_edges[n] = edge;
            n += 1;
            if separates(target_normal.cross(edge))
                || target_edges.into_iter().any(|t| separates(edge.cross(t)))
            {
                return true;
            }
        }
    }
    for i in 0..6 {
        for j in i + 1..6 {
            for k in j + 1..6 {
                let normal = (hull[j] - hull[i]).cross(hull[k] - hull[i]);
                if separates(normal) {
                    return true;
                }
                // Also separate planar/segment cases such as a bridge chord.
                if hull_edges.into_iter().any(|e| separates(normal.cross(e)))
                    || target_edges.into_iter().any(|e| separates(normal.cross(e)))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn unresolved_interval(
    old: [DVec3; 3],
    new: [DVec3; 3],
    target: &[DVec3; 3],
    margin: f64,
    depth: u8,
) -> bool {
    if interval_separated(old, new, target, margin) {
        return false;
    }
    if depth == 0 || old == new {
        return true;
    }
    let mid = std::array::from_fn(|i| old[i] * 0.5 + new[i] * 0.5);
    if mid.iter().any(|p| !p.is_finite()) {
        return true;
    }
    unresolved_interval(old, mid, target, margin, depth - 1)
        || unresolved_interval(mid, new, target, margin, depth - 1)
}

/// A false result certifies no point of the linearly moving triangle is
/// within margin of the static target during this displacement. A true
/// result means potential contact or unresolved bounded approximation.
pub(crate) fn motion_may_hit(
    old: [DVec3; 3],
    new: [DVec3; 3],
    target: &[DVec3; 3],
    margin: f64,
) -> bool {
    if !margin.is_finite()
        || margin < 0.
        || old.iter().chain(&new).chain(target).any(|p| !p.is_finite())
    {
        return true;
    }
    unresolved_interval(old, new, target, margin, MAX_INTERVAL_DEPTH)
}

// For a simultaneous displacement the unnormalized normal dotted with the
// initial one is quadratic in time. Reject a zero/negative projection at
// any point, not just at the two endpoints.
pub(crate) fn keeps_orientation(old: [DVec3; 3], new: [DVec3; 3]) -> bool {
    let u = old[1] - old[0];
    let v = old[2] - old[0];
    let n = u.cross(v);
    let du = (new[1] - new[0]) - u;
    let dv = (new[2] - new[0]) - v;
    let (c, b, a) = (
        n.length_squared(),
        (du.cross(v) + u.cross(dv)).dot(n),
        du.cross(dv).dot(n),
    );
    if !c.is_finite() || !b.is_finite() || !a.is_finite() || c <= 0. {
        return false;
    }
    let mut min = c.min(a + b + c);
    if a > 0. {
        let t = -b / (2. * a);
        if (0. ..1.).contains(&t) {
            min = min.min((a * t + b) * t + c);
        }
    }
    min > c * 1e-10
}

fn wedge(p: DVec3, tri: [DVec3; 3], i: usize) -> Option<[DVec3; 3]> {
    let a = (tri[(i + 1) % 3] - p).try_normalize()?;
    let b = (tri[(i + 2) % 3] - p).try_normalize()?;
    let normal = a.cross(b);
    if normal.length() <= MIN_WEDGE_SINE {
        return None;
    }
    Some([a, b, normal.normalize()])
}

fn contains_ray([a, b, n]: [DVec3; 3], ray: DVec3) -> bool {
    a.cross(ray).dot(n) >= -ANGULAR_TOLERANCE && ray.cross(b).dot(n) >= -ANGULAR_TOLERANCE
}

// Canonical shared point/edge may touch exactly at the common simplex.
// Certify that incident triangles do not overlap beyond it. Normals and
// directions are unit length; unresolved degeneracy is blocked.
pub(super) fn incident_overlap(
    ids: [u32; 3],
    tri: [DVec3; 3],
    other_ids: [u32; 3],
    other: [DVec3; 3],
) -> bool {
    let distinct = |v: [u32; 3]| v[0] != v[1] && v[0] != v[2] && v[1] != v[2];
    if !distinct(ids) || !distinct(other_ids) || tri.iter().chain(&other).any(|v| !v.is_finite()) {
        return true;
    }
    let mut common = [(0, 0); 3];
    let mut count = 0;
    for (i, &id) in ids.iter().enumerate() {
        if let Some(j) = other_ids.iter().position(|&other| other == id) {
            common[count] = (i, j);
            count += 1;
        }
    }
    if count == 1 {
        let (i, j) = common[0];
        let p = tri[i];
        if p != other[j] {
            return true;
        }
        let (Some(a), Some(b)) = (wedge(p, tri, i), wedge(p, other, j)) else {
            return true;
        };
        let line = a[2].cross(b[2]);
        if line.length() > NEAR_PARALLEL {
            let d = line.normalize();
            return [d, -d]
                .into_iter()
                .any(|r| contains_ray(a, r) && contains_ray(b, r));
        }
        // Near-parallel planes: project the other positive cone onto
        // the first plane. A common nonzero ray must remain there, so
        // disjoint projected cones certify no common ray. Conversely an
        // overlapping projection is conservative (may block a safe pair).
        let projected = |r: DVec3| (r - a[2] * r.dot(a[2])).try_normalize();
        let (Some(u), Some(v)) = (projected(b[0]), projected(b[1])) else {
            return true;
        };
        let n = u.cross(v);
        if n.length() <= MIN_WEDGE_SINE {
            return true;
        }
        let projected_b = [u, v, n.normalize()];
        [a[0], a[1]]
            .into_iter()
            .any(|r| contains_ray(projected_b, r))
            || [u, v].into_iter().any(|r| contains_ray(a, r))
    } else if count == 2 {
        let [(i, j), (k, l)] = [common[0], common[1]];
        let p = tri[i];
        let q = tri[k];
        if p != other[j] || q != other[l] {
            return true;
        }
        let Some(edge) = (q - p).try_normalize() else {
            return true;
        };
        let a = tri[3 - i - k] - p;
        let b = other[3 - j - l] - p;
        let (Some(a), Some(b)) = (edge.cross(a).try_normalize(), edge.cross(b).try_normalize())
        else {
            return true;
        };
        // Distinct planes containing the shared edge can meet only along
        // that edge. In a common plane, same side means interior overlap.
        if a.cross(b).length() > NEAR_PARALLEL {
            return false;
        }
        a.dot(b) >= 0.
    } else {
        // Nonincident pairs are handled by the old triangle SAT. All 3
        // shared IDs here mean a different duplicate face, not self.
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conformal_clearance::within_margin;

    fn mm(x: f64, y: f64, z: f64) -> DVec3 {
        DVec3::new(x, y, z) * 0.001
    }

    #[test]
    fn toe_contact_simultaneous_shared_edge_contra_sequential_tetrahedra() {
        let a = mm(0., 0., 0.);
        let b = mm(15., 0., 0.);
        let c = mm(0., 18., 0.);
        let d = mm(15., -18., 0.);
        let a1 = mm(0., 0.8, 2.);
        let b1 = mm(15., -0.8, 2.);
        let c1 = mm(0., 18., 2.);
        let d1 = mm(15., -18., 2.);
        let obstacle = [mm(7.49, -0.01, 1.), mm(7.51, -0.01, 1.), mm(7.5, 0.02, 1.)];
        for (old, new) in [([a, b, c], [a1, b1, c1]), ([b, a, d], [b1, a1, d1])] {
            let mut sequential = old;
            for k in 0..3 {
                assert!(!within_margin(
                    &[sequential[0], sequential[1], sequential[2], new[k]],
                    &obstacle,
                    0.0001
                ));
                sequential[k] = new[k];
            }
            let mid: [DVec3; 3] = std::array::from_fn(|i| old[i].lerp(new[i], 0.5));
            assert!(within_margin(
                &[mid[0], mid[1], mid[2], mid[2]],
                &obstacle,
                0.0001
            ));
            assert!(motion_may_hit(old, new, &obstacle, 0.0001));
            assert!(!motion_may_hit(
                old,
                new,
                &obstacle.map(|p| p + DVec3::Z * 0.003),
                0.0001
            ));
            assert!(keeps_orientation(old, new));
        }
    }

    #[test]
    fn toe_contact_incident_point_and_edge_overlap_vs_legal_fan() {
        let o = mm(0., 0., 0.);
        let b = [o, mm(10., 1.1, 0.), mm(10., 2.1, 0.)];
        let before = [o, mm(10., 0., 0.), mm(10., 1., 0.)];
        let after = [o, mm(10., 0.5, 0.), mm(10., 1.5, 0.)];
        assert!(!incident_overlap([0, 1, 2], before, [0, 3, 4], b));
        assert!(incident_overlap([0, 1, 2], after, [0, 3, 4], b));
        // Non-coplanar cone intersection along a common ray, not merely P.
        let cross = [o, mm(10., 0.7, 1.), mm(10., 0.7, -1.)];
        assert!(incident_overlap([0, 1, 2], before, [0, 3, 4], cross));
        let clear = [o, mm(10., 2., 1.), mm(10., 2., -1.)];
        assert!(!incident_overlap([0, 1, 2], before, [0, 3, 4], clear));
        let common = [o, mm(10., 0., 0.), mm(2., 1., 0.)];
        let same = [o, mm(10., 0., 0.), mm(2., 2., 0.)];
        let opposite = [o, mm(10., 0., 0.), mm(2., -2., 0.)];
        let tilted = [o, mm(10., 0., 0.), mm(2., 2., 1.)];
        assert!(incident_overlap([0, 1, 2], common, [0, 1, 3], same));
        assert!(!incident_overlap([0, 1, 2], common, [0, 1, 3], opposite));
        assert!(!incident_overlap([0, 1, 2], common, [0, 1, 3], tilted));
    }

    #[test]
    fn toe_contact_orientation_cannot_collapse_during_simultaneous_motion() {
        let a = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let b = [DVec3::ZERO, -DVec3::X, -DVec3::Y];
        assert!(a[1].cross(a[2]).dot(b[1].cross(b[2])) > 0.);
        assert!(!keeps_orientation(a, b));
        assert!(keeps_orientation(a, a.map(|p| p + DVec3::Z)));
    }
}
