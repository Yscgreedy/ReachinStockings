//! Pure 3D distance, distortion-tracking, and summary-statistic helpers used by
//! [`crate::toe_contact_audit`]. All dimensions are metres.

use crate::{
    GeneratedMesh,
    conformal_clearance::BodySurface,
    toe_contact::{area, point},
};
use glam::DVec3;

pub(super) struct DistortionTracker {
    pub(super) min_area_ratio: f64,
    pub(super) max_area_ratio: f64,
    pub(super) min_projected_area_ratio: f64,
    pub(super) min_normal_cos: f64,
    pub(super) count: usize,
}

impl DistortionTracker {
    pub(super) fn new() -> Self {
        Self {
            min_area_ratio: f64::INFINITY,
            max_area_ratio: 0.0,
            min_projected_area_ratio: f64::INFINITY,
            min_normal_cos: f64::INFINITY,
            count: 0,
        }
    }

    pub(super) fn record(&mut self, old: [DVec3; 3], new: [DVec3; 3]) -> (DVec3, DVec3, f64, f64) {
        self.count += 1;
        let n = area(old);
        let new_n = area(new);
        let n_len = n.length();
        let new_n_len = new_n.length();
        if n_len > 0.0 {
            let ratio = new_n_len / n_len;
            let proj = new_n.dot(n) / n.length_squared();
            let cos = if new_n_len > 0.0 {
                new_n.dot(n) / (new_n_len * n_len)
            } else {
                -1.0
            };
            self.min_area_ratio = self.min_area_ratio.min(ratio);
            self.max_area_ratio = self.max_area_ratio.max(ratio);
            self.min_projected_area_ratio = self.min_projected_area_ratio.min(proj);
            self.min_normal_cos = self.min_normal_cos.min(cos);
        } else {
            self.min_area_ratio = 0.0;
            self.min_projected_area_ratio = 0.0;
            self.min_normal_cos = -1.0;
        }
        (n, new_n, n_len, new_n_len)
    }

    pub(super) fn finish(&self) -> (f64, f64, f64, f64) {
        if self.count == 0 {
            (1.0, 1.0, 1.0, 1.0)
        } else {
            (
                finite_or(self.min_area_ratio, 0.0),
                finite_or(self.max_area_ratio, 0.0),
                finite_or(self.min_projected_area_ratio, 0.0),
                finite_or(self.min_normal_cos, -1.0),
            )
        }
    }
}

pub(super) fn triangle_sample_skin_clearance(body: &BodySurface, [a, b, c]: [DVec3; 3]) -> f64 {
    let samples = [
        a,
        b,
        c,
        (a + b) * 0.5,
        (b + c) * 0.5,
        (c + a) * 0.5,
        (a + b + c) / 3.0,
    ];
    samples
        .into_iter()
        .map(|p| p.distance(body.closest(p).0))
        .fold(f64::INFINITY, f64::min)
}

pub(super) fn min_mesh_chords_distance(mesh: &GeneratedMesh, bridges: &[[DVec3; 2]]) -> f64 {
    if bridges.is_empty() {
        return 0.0;
    }
    let chord_bounds: Vec<(DVec3, DVec3)> =
        bridges.iter().map(|&[p, q]| (p.min(q), p.max(q))).collect();
    let mut best = f64::INFINITY;
    for &ids in mesh.indices.as_chunks::<3>().0 {
        let tri = ids.map(|i| point(mesh, i));
        let t_min = tri[0].min(tri[1]).min(tri[2]);
        let t_max = tri[0].max(tri[1]).max(tri[2]);
        for (&[p, q], &(c_min, c_max)) in bridges.iter().zip(&chord_bounds) {
            let gap = (t_min - c_max).max(c_min - t_max).max(DVec3::ZERO);
            if gap.length_squared() >= best * best {
                continue;
            }
            let d = segment_triangle_distance(p, q, tri);
            if d < best {
                best = d;
            }
        }
    }
    finite_or_zero(best)
}

fn segment_triangle_distance(p0: DVec3, p1: DVec3, tri: [DVec3; 3]) -> f64 {
    if segment_intersects_triangle(p0, p1, tri) {
        return 0.0;
    }
    let mut best = point_triangle_distance(p0, tri).min(point_triangle_distance(p1, tri));
    for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
        best = best.min(segment_segment_distance(p0, p1, u, v));
    }
    best
}

fn segment_intersects_triangle(p0: DVec3, p1: DVec3, [a, b, c]: [DVec3; 3]) -> bool {
    let dir = p1 - p0;
    let e1 = b - a;
    let e2 = c - a;
    let h = dir.cross(e2);
    let det = e1.dot(h);
    // det is cubic in length. An absolute cutoff mistakes small, well-
    // conditioned triangles and chords for parallel geometry.
    let scale = e1.length() * e2.length() * dir.length();
    if !scale.is_finite() || scale == 0.0 || det.abs() <= 16.0 * f64::EPSILON * scale {
        return false;
    }
    let inv_det = 1.0 / det;
    let s = p0 - a;
    let u = inv_det * s.dot(h);
    if !(-1e-12..=1.0 + 1e-12).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = inv_det * dir.dot(q);
    if v < -1e-12 || u + v > 1.0 + 1e-12 {
        return false;
    }
    let t = inv_det * e2.dot(q);
    (-1e-12..=1.0 + 1e-12).contains(&t)
}

fn point_triangle_distance(p: DVec3, [a, b, c]: [DVec3; 3]) -> f64 {
    let n = (b - a).cross(c - a);
    let edges = [(a, b), (b, c), (c, a)];
    if n.length_squared() > 0.0
        && edges
            .iter()
            .all(|&(x, y)| (y - x).cross(p - x).dot(n) >= 0.0)
    {
        return ((p - a).dot(n) / n.length()).abs();
    }
    edges
        .into_iter()
        .map(|(x, y)| point_segment_distance(p, x, y))
        .fold(f64::INFINITY, f64::min)
}

fn point_segment_distance(p: DVec3, a: DVec3, b: DVec3) -> f64 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= 1e-30 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn segment_segment_distance(p0: DVec3, p1: DVec3, q0: DVec3, q1: DVec3) -> f64 {
    let (d1, d2, r) = (p1 - p0, q1 - q0, p0 - q0);
    let (a, e, f) = (d1.length_squared(), d2.length_squared(), d2.dot(r));
    let (s, t) = if a <= 1e-30 && e <= 1e-30 {
        (0.0, 0.0)
    } else if a <= 1e-30 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-30 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = d1.cross(d2).length_squared();
            let mut s = if denom > 16.0 * f64::EPSILON * a * e {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t_nom = b * s + f;
            let t = if t_nom < 0.0 {
                s = (-c / a).clamp(0.0, 1.0);
                0.0
            } else if t_nom > e {
                s = ((b - c) / a).clamp(0.0, 1.0);
                1.0
            } else {
                t_nom / e
            };
            (s, t)
        }
    };
    (p0 + d1 * s).distance(q0 + d2 * t)
}

pub(super) fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

pub(super) fn min_of(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().copied().fold(f64::INFINITY, f64::min)
    }
}

pub(super) fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    let frac = pos - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

pub(super) fn finite_or_zero(value: f64) -> f64 {
    finite_or(value, 0.0)
}

pub(super) fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

#[cfg(test)]
mod tests {
    use super::segment_triangle_distance;
    use glam::DVec3;

    #[test]
    fn segment_distance_detects_small_well_conditioned_face_crossings() {
        for side in [5e-7, 5e-4, 5e-2] {
            let tri = [DVec3::ZERO, DVec3::X * side, DVec3::Y * side];
            let center = DVec3::new(0.4 * side, 0.4 * side, 0.0);
            let d = DVec3::Z * (0.5 * side);
            assert_eq!(segment_triangle_distance(center - d, center + d, tri), 0.0);
            let clear = segment_triangle_distance(center + d, center + 2.0 * d, tri);
            assert!((clear - d.z).abs() <= side * 1e-12, "{side}: {clear}");
        }
    }
}
