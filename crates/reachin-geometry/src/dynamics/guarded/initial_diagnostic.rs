//! Necessary fixed-rim clearance under the existing guarded cloth hard bound.
//! This diagnostic never certifies a scene as clear.
use crate::envelope::Envelope;
use glam::DVec3;
use std::collections::BTreeSet;

// Same bounded-coordinate domain and numerical reserve as the contact gate.
// A witness must be strictly inside the hard distance after this reserve.
const RESERVE_M: f64 = 1e-10;

#[derive(Debug, Clone, PartialEq)]
pub struct FixedRimWitness {
    pub face_ordinals: [usize; 2],
    pub physical_vertices: [[u32; 3]; 2],
    /// Nonnegative barycentric weights supported only on fixed vertices.
    pub weights: [[f64; 3]; 2],
    pub points_m: [DVec3; 2],
    pub distance_m: f64,
    pub hard_m: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FixedRimReport {
    pub fixed_vertices: usize,
    pub boundary_faces: usize,
    pub nonincident_pairs: usize,
    /// At most one strict witness per nonincident face pair.
    pub violations: Vec<FixedRimWitness>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixedRimVerdict {
    /// At least one immutable pair violates the current hard bound.
    ProvenInfeasible,
    /// No witness found by this diagnostic. This is never a clearance proof.
    NoCertificate,
}

impl FixedRimReport {
    pub fn verdict(&self) -> FixedRimVerdict {
        if self.violations.is_empty() {
            FixedRimVerdict::NoCertificate
        } else {
            FixedRimVerdict::ProvenInfeasible
        }
    }
}

#[derive(Clone, Copy)]
struct FixedFace {
    ordinal: usize,
    ids: [u32; 3],
    p: [DVec3; 3],
    fixed: [bool; 3],
}

impl FixedFace {
    fn vertices(self) -> impl Iterator<Item = usize> {
        (0..3).filter(move |&i| self.fixed[i])
    }

    fn edges(self) -> impl Iterator<Item = [usize; 2]> {
        [[0, 1], [1, 2], [2, 0]]
            .into_iter()
            .filter(move |&[i, j]| self.fixed[i] && self.fixed[j])
    }

    fn point(self, w: [f64; 3]) -> DVec3 {
        self.p.into_iter().zip(w).map(|(p, w)| p * w).sum()
    }
}

fn vertex(i: usize) -> [f64; 3] {
    let mut w = [0.; 3];
    w[i] = 1.;
    w
}

fn edge([i, j]: [usize; 2], t: f64) -> [f64; 3] {
    let mut w = [0.; 3];
    w[i] = 1. - t;
    w[j] = t;
    w
}

fn closest_edge(point: DVec3, [a, b]: [DVec3; 2]) -> Option<f64> {
    let d = b - a;
    let t = (point - a).dot(d) / d.length_squared();
    t.is_finite().then(|| t.clamp(0., 1.))
}

fn edge_pair([a, b]: [DVec3; 2], [c, d]: [DVec3; 2]) -> Option<[f64; 2]> {
    let u = b - a;
    let v = d - c;
    let n = u.cross(v);
    let q = c - a;
    let s = q.cross(v).dot(n) / n.length_squared();
    let t = q.cross(u).dot(n) / n.length_squared();
    ((0. ..=1.).contains(&s) && (0. ..=1.).contains(&t)).then_some([s, t])
}

fn closest(a: FixedFace, b: FixedFace, hard_m: f64) -> Option<FixedRimWitness> {
    let mut best: Option<FixedRimWitness> = None;
    let mut consider = |wa, wb| {
        let points_m = [a.point(wa), b.point(wb)];
        let distance_m = points_m[0].distance(points_m[1]);
        if distance_m + RESERVE_M < hard_m
            && best.as_ref().is_none_or(|r| distance_m < r.distance_m)
        {
            best = Some(FixedRimWitness {
                face_ordinals: [a.ordinal, b.ordinal],
                physical_vertices: [a.ids, b.ids],
                weights: [wa, wb],
                points_m,
                distance_m,
                hard_m,
            });
        }
    };
    for i in a.vertices() {
        let wa = vertex(i);
        for j in b.vertices() {
            consider(wa, vertex(j));
        }
        for e in b.edges() {
            if let Some(t) = closest_edge(a.p[i], e.map(|j| b.p[j])) {
                consider(wa, edge(e, t));
            }
        }
    }
    for j in b.vertices() {
        for e in a.edges() {
            if let Some(t) = closest_edge(b.p[j], e.map(|i| a.p[i])) {
                consider(edge(e, t), vertex(j));
            }
        }
    }
    for ea in a.edges() {
        for eb in b.edges() {
            if let Some([s, t]) = edge_pair(ea.map(|i| a.p[i]), eb.map(|j| b.p[j])) {
                consider(edge(ea, s), edge(eb, t));
            }
        }
    }
    best
}

fn inspect(
    points: &[DVec3],
    faces: &[[u32; 3]],
    fixed: &BTreeSet<u32>,
    hard_m: f64,
) -> Result<FixedRimReport, &'static str> {
    if points.is_empty()
        || faces.is_empty()
        || !(0. ..=100.).contains(&hard_m)
        || points
            .iter()
            .any(|p| !p.is_finite() || p.abs().max_element() > 100.)
        || fixed.iter().any(|&i| i as usize >= points.len())
    {
        return Err("invalid fixed-rim diagnostic input");
    }
    let mut rim_faces = Vec::new();
    for (ordinal, &ids) in faces.iter().enumerate() {
        if ids.iter().any(|&i| i as usize >= points.len()) {
            return Err("invalid fixed-rim face identity");
        }
        let mask = ids.map(|i| fixed.contains(&i));
        if mask.contains(&true) {
            rim_faces.push(FixedFace {
                ordinal,
                ids,
                p: ids.map(|i| points[i as usize]),
                fixed: mask,
            });
        }
    }

    let mut report = FixedRimReport {
        fixed_vertices: fixed.len(),
        boundary_faces: rim_faces.len(),
        nonincident_pairs: 0,
        violations: Vec::new(),
    };
    for (i, &a) in rim_faces.iter().enumerate() {
        for &b in &rim_faces[i + 1..] {
            if a.ids.iter().any(|id| b.ids.contains(id)) {
                continue;
            }
            report.nonincident_pairs += 1;
            if let Some(w) = closest(a, b, hard_m) {
                report.violations.push(w);
            }
        }
    }
    Ok(report)
}

/// Inspect the exact evaluated middle surface assuming every physical rim
/// vertex (as in the guarded solver) is held fixed. The hard threshold is the
/// existing conservative sum of the two larger half-thicknesses. No broader
/// activity-band pins or body contacts are considered. An empty witness list
/// means unknown, not feasible: interior, non-rim faces, and motion still
/// require the original complete scene gate. No mutation or acceptance occurs.
pub fn fixed_rim_clearance(env: &Envelope) -> Result<FixedRimReport, &'static str> {
    let fixed = env.rim().iter().flatten().copied().collect();
    let offsets = env.offsets();
    let hard_m = 2. * super::radii(offsets, offsets).0;
    inspect(env.middle(), env.faces(), &fixed, hard_m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_interior_is_an_immutable_witness() {
        let p = [
            DVec3::new(-0.001, 0., 0.),
            DVec3::new(0.001, 0., 0.),
            DVec3::new(0., -0.001, 0.),
            DVec3::new(0., -0.001, 0.00005),
            DVec3::new(0., 0.001, 0.00005),
            DVec3::new(0.001, 0., 0.00005),
        ];
        let f = [[0, 1, 2], [3, 4, 5]];
        let r = inspect(&p, &f, &BTreeSet::from([0, 1, 3, 4]), 0.0001).unwrap();
        assert_eq!(r.nonincident_pairs, 1);
        assert_eq!(r.verdict(), FixedRimVerdict::ProvenInfeasible);
        let w = &r.violations[0];
        assert_eq!(w.weights, [[0.5, 0.5, 0.], [0.5, 0.5, 0.]]);
        assert!((w.distance_m - 0.00005).abs() < 1e-13);
    }

    #[test]
    fn point_edge_witness_keeps_free_corner_out() {
        let p = [
            DVec3::new(0., 0., 0.),
            DVec3::new(0., 0.001, 0.),
            DVec3::new(0.001, 0., 0.),
            DVec3::new(-0.001, 0., 0.00004),
            DVec3::new(0.001, 0., 0.00004),
            DVec3::new(0., -0.001, 0.00004),
        ];
        let r = inspect(
            &p,
            &[[0, 1, 2], [3, 4, 5]],
            &BTreeSet::from([0, 3, 4]),
            0.0001,
        )
        .unwrap();
        assert_eq!(r.verdict(), FixedRimVerdict::ProvenInfeasible);
        let w = &r.violations[0];
        assert_eq!(w.weights, [[1., 0., 0.], [0.5, 0.5, 0.]]);
        assert!((w.distance_m - 0.00004).abs() < 1e-13);
    }

    #[test]
    fn absence_is_unknown_when_only_free_corners_violate() {
        use crate::continuous_contact::{self as c, Face, Id, Surface, Verdict};
        let p = [
            DVec3::new(0., 0., 0.),
            DVec3::new(0.01, 0., 0.),
            DVec3::new(0., 0.01, 0.),
            DVec3::new(0.002, 0.002, 0.00005),
            DVec3::new(0.02, 0.01, 0.00005),
            DVec3::new(0.01, 0.02, 0.00005),
        ];
        let f = [[0, 1, 2], [3, 4, 5]];
        let r = inspect(&p, &f, &BTreeSet::from([0, 4]), 0.0001).unwrap();
        assert_eq!(r.verdict(), FixedRimVerdict::NoCertificate);
        let scene = std::array::from_fn::<_, 2, _>(|i| Face {
            id: Id {
                piece_id: 1,
                primitive_id: i as u32,
            },
            physical_vertex_id: f[i],
            surface: Surface::Cloth,
            start: f[i].map(|j| p[j as usize]),
            end: f[i].map(|j| p[j as usize]),
            hard_m: 0.00005,
            activation_m: 0.00005,
        });
        assert_ne!(c::certify(&scene).verdict, Verdict::CertifiedClear);
        let r = inspect(&p, &f, &BTreeSet::from([0, 1, 2, 3, 4, 5]), 0.0001).unwrap();
        // The same blocked geometry becomes provably infeasible if its
        // relevant corners are also fixed (the projected edges cross).
        assert_eq!(r.verdict(), FixedRimVerdict::ProvenInfeasible);
    }

    #[test]
    fn incident_pairs_and_equality_do_not_prove_infeasibility() {
        let p = [
            DVec3::ZERO,
            DVec3::X,
            DVec3::Y,
            DVec3::new(0., 0., 0.0001),
            DVec3::new(1., 0., 0.0001),
            DVec3::new(0., 1., 0.0001),
        ];
        let fixed = BTreeSet::from([0, 1, 2, 3, 4, 5]);
        let equal = inspect(&p, &[[0, 1, 2], [3, 4, 5]], &fixed, 0.0001).unwrap();
        assert_eq!(equal.nonincident_pairs, 1);
        assert_eq!(equal.verdict(), FixedRimVerdict::NoCertificate);
        let near_equal = inspect(
            &p,
            &[[0, 1, 2], [3, 4, 5]],
            &fixed,
            0.0001 + RESERVE_M * 0.5,
        )
        .unwrap();
        assert_eq!(near_equal.verdict(), FixedRimVerdict::NoCertificate);
        let incident = inspect(&p, &[[0, 1, 2], [0, 4, 5]], &fixed, 0.0001).unwrap();
        assert_eq!(incident.nonincident_pairs, 0);
        assert_eq!(incident.verdict(), FixedRimVerdict::NoCertificate);
    }
}
