//! Triangle-pair geometric diagnostics for offline external-contact replay (#245).
//!
//! Uses `continuous_contact::closest_triangles` over every `(sock_tri, obs_tri)`
//! pair. No separating witness is treated as possible contact, not an
//! exact signed distance or a clipped penetration area.

use std::collections::BTreeMap;

use glam::DVec3;

use crate::continuous_contact;

use super::CachedObstacle;

#[inline]
pub(super) fn to_dvec3(p: [f64; 3]) -> DVec3 {
    DVec3::new(p[0], p[1], p[2])
}

/// Returns clearance lower bound, potential-contact face area, hard bound,
/// active-face displacement, maximum displacement, and ambiguous pair count.
pub(super) fn compute_geometric_metrics(
    prev_sock: &[[f64; 3]],
    sock_verts: &[[f64; 3]],
    sock_tris: &[[u32; 3]],
    sock_hard_m: f64,
    active_obstacles: &BTreeMap<String, CachedObstacle>,
) -> (f64, f64, f64, f64, f64, usize) {
    let max_displacement_m = prev_sock
        .iter()
        .zip(sock_verts.iter())
        .map(|(a, b)| to_dvec3(*a).distance(to_dvec3(*b)))
        .fold(0.0_f64, f64::max);

    if active_obstacles.is_empty() {
        return (f64::INFINITY, 0.0, 0.0, 0.0, max_displacement_m, 0);
    }

    let mut min_distance_m = f64::INFINITY;
    let mut thickness_bound_m = 0.0_f64;
    let mut slip_m = 0.0_f64;
    let mut penetration_area_m2 = 0.0_f64;
    let mut uncertified_distance_pairs = 0usize;

    for obs in active_obstacles.values() {
        thickness_bound_m = thickness_bound_m.max(sock_hard_m + obs.hard_radius_m);
    }

    for sock_tri in sock_tris {
        let a = to_dvec3(sock_verts[sock_tri[0] as usize]);
        let b = to_dvec3(sock_verts[sock_tri[1] as usize]);
        let c = to_dvec3(sock_verts[sock_tri[2] as usize]);
        let sock_d = [a, b, c];
        let area = 0.5 * (b - a).cross(c - a).length();

        let mut penetrating = false;
        let mut activated = false;

        for obs in active_obstacles.values() {
            let hard_threshold = sock_hard_m + obs.hard_radius_m;
            let act_threshold = sock_hard_m + obs.activation_radius_m;
            for ot in &obs.triangles {
                let obs_d = [
                    to_dvec3(obs.vertices[ot[0] as usize]),
                    to_dvec3(obs.vertices[ot[1] as usize]),
                    to_dvec3(obs.vertices[ot[2] as usize]),
                ];
                let w = continuous_contact::closest_triangles(sock_d, obs_d);
                if w.normal.is_none() || !w.distance_m.is_finite() {
                    uncertified_distance_pairs += 1;
                    min_distance_m = 0.0;
                    penetrating = true;
                    activated = true;
                } else {
                    if w.distance_m < min_distance_m {
                        min_distance_m = w.distance_m;
                    }
                    if w.distance_m < hard_threshold {
                        penetrating = true;
                    }
                    if w.distance_m <= act_threshold {
                        activated = true;
                    }
                }
            }
        }

        if penetrating {
            penetration_area_m2 += area;
        }
        if activated {
            for &vi in sock_tri {
                let disp =
                    to_dvec3(prev_sock[vi as usize]).distance(to_dvec3(sock_verts[vi as usize]));
                if disp > slip_m {
                    slip_m = disp;
                }
            }
        }
    }

    (
        min_distance_m,
        penetration_area_m2,
        thickness_bound_m,
        slip_m,
        max_displacement_m,
        uncertified_distance_pairs,
    )
}
