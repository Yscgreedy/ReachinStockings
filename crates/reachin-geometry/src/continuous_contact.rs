//! Pure geometric gate for a complete, initially feasible collection of
//! physical triangles. Positions are metres. Only endpoint-linear trajectories
//! are covered. Keep the accepted positions unless the entire report is clear.
//! Open cloth is two-sided. No global inside or preferred side is inferred.
use glam::DVec3;
use std::collections::{BTreeMap, BTreeSet};

pub mod endpoint_barrier;
mod interval;
mod witness;
pub use witness::{Feature, Witness};

type Tri = [DVec3; 3];
// Guard for roundoff over 12 bisections in the bounded coordinate domain.
const EPS: f64 = 1e-10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id {
    pub piece_id: u32,
    pub primitive_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Cloth,
    /// One connected, closed, outward-oriented shell per piece.
    Body,
}

#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub id: Id,
    pub surface: Surface,
    /// Scoped to piece_id. Seam copies must agree at both endpoints.
    pub physical_vertex_id: [u32; 3],
    pub start: Tri,
    pub end: Tri,
    /// One-sided hard radius. Pair distances add both radii.
    pub hard_m: f64,
    /// Maximum one-sided search radius, including the hard radius.
    pub activation_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    CertifiedClear,
    PotentialContact { toi_lower: f64 },
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Body,
    SelfContact,
    InterPiece,
}

#[derive(Debug, PartialEq)]
pub struct Candidate {
    pub ids: [Id; 2],
    pub class: Class,
    pub hard_m: f64,
    pub activation_m: f64,
    pub start: Witness,
    pub verdict: Verdict,
}

#[derive(Debug, PartialEq)]
pub struct Report {
    pub verdict: Verdict,
    pub candidates: Vec<Candidate>,
    /// Number of successful narrow-phase interval proofs, including prefixes.
    pub certificates: usize,
}

fn valid(faces: &[&Face]) -> bool {
    let mut vertices = BTreeMap::new();
    let mut kinds = BTreeMap::new();
    for f in faces {
        if !(0. ..=100.).contains(&f.activation_m)
            || !(0. ..=f.activation_m).contains(&f.hard_m)
            || kinds
                .insert(f.id.piece_id, f.surface)
                .is_some_and(|k| k != f.surface)
            || f.start
                .iter()
                .chain(&f.end)
                .any(|p| !p.is_finite() || p.abs().max_element() > 100.)
            || !interval::regular(f)
        {
            return false;
        }
        for (i, &id) in f.physical_vertex_id.iter().enumerate() {
            let path = (f.start[i], f.end[i]);
            if vertices
                .insert((f.id.piece_id, id), path)
                .is_some_and(|old| old != path)
            {
                return false;
            }
        }
    }
    !faces.is_empty() && faces.windows(2).all(|w| w[0].id != w[1].id)
}

// With surface crossings already excluded, one start point per connected
// cloth component suffices. A buried component need not have any BVH pairs.
fn outside(faces: &[&Face]) -> bool {
    let mut shells = BTreeMap::<u32, Vec<&Face>>::new();
    for &f in faces {
        if f.surface == Surface::Body {
            shells.entry(f.id.piece_id).or_default().push(f);
        }
    }
    if shells.is_empty() {
        return true;
    }
    let mut cloth = BTreeMap::<_, Vec<_>>::new();
    let mut probes = Vec::new();
    for f in faces.iter().filter(|f| f.surface == Surface::Cloth) {
        let keys = f.physical_vertex_id.map(|v| (f.id.piece_id, v));
        for k in keys {
            cloth.entry(k).or_default().extend(keys);
        }
    }
    for f in faces.iter().filter(|f| f.surface == Surface::Cloth) {
        let key = (f.id.piece_id, f.physical_vertex_id[0]);
        if cloth.contains_key(&key) {
            probes.push(f.start[0]);
            let mut stack = vec![key];
            while let Some(k) = stack.pop() {
                if let Some(neighbors) = cloth.remove(&k) {
                    stack.extend(neighbors);
                }
            }
        }
    }
    shells.values().all(|shell| {
        closed_outward(shell)
            && probes.iter().all(|&p| {
                // Oriented solid angle sums to zero outside and 4π inside.
                // Reject ambiguous sums as well as either sign of containment.
                let angle: f64 = shell
                    .iter()
                    .map(|f| {
                        let [a, b, c] = f.start.map(|x| (x - p).normalize());
                        2. * a.dot(b.cross(c)).atan2(1. + a.dot(b) + b.dot(c) + c.dot(a))
                    })
                    .sum();
                angle.abs() < 1e-6
            })
    })
}

fn closed_outward(shell: &[&Face]) -> bool {
    let mut edges = BTreeMap::new();
    let mut fans = BTreeMap::<u32, (usize, u32)>::new();
    let mut volume = 0.;
    let origin = shell[0].start[0];
    for (i, f) in shell.iter().enumerate() {
        let [a, b, c] = f.start.map(|p| p - origin);
        volume += a.dot(b.cross(c));
        let [u, v, w] = f.physical_vertex_id;
        for (from, to) in [(u, v), (v, w), (w, u)] {
            if edges.insert((from, to), i).is_some() {
                return false;
            }
            fans.entry(from)
                .and_modify(|(degree, _)| *degree += 1)
                .or_insert((1, to));
        }
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        if !seen.insert(i) {
            continue;
        }
        let [u, v, w] = shell[i].physical_vertex_id;
        for e in [(v, u), (w, v), (u, w)] {
            let Some(&j) = edges.get(&e) else {
                return false;
            };
            stack.push(j);
        }
    }
    seen.len() == shell.len()
        && volume > 0.
        && fans.into_iter().all(|(vertex, (degree, first))| {
            // Cross each reversed edge incident to this vertex. The walk must
            // visit its whole fan before closing, not just one of several fans.
            let mut next = first;
            for visited in 1..=degree {
                let Some(&neighbor) = edges.get(&(next, vertex)) else {
                    return false;
                };
                let ids = shell[neighbor].physical_vertex_id;
                let Some(corner) = ids.iter().position(|&id| id == vertex) else {
                    return false;
                };
                next = ids[(corner + 1) % 3];
                if next == first {
                    return visited == degree;
                }
            }
            false
        })
}

/// Check all pairs, including body-body, in stable physical identity order.
/// No caller-supplied candidate mask or shading normals are trusted.
/// Invalid, empty or unresolved inputs fail closed. Coordinates and radii
/// outside the supported ±100 m scene domain are rejected.
pub fn certify(input: &[Face]) -> Report {
    certify_scene(input, false)
}

/// Exact closest-point witness between two non-degenerate triangles.
/// `Witness::normal` is `Some` only when a verified separating hyperplane exists.
pub(crate) fn closest_triangles(a: [DVec3; 3], b: [DVec3; 3]) -> Witness {
    witness::closest(a, b)
}

/// A repaired collider carries a displacement bound for cloth queries only.
/// The proxy itself still has to pass all shell and self-intersection tests.
pub(crate) fn certify_scene(input: &[Face], body_padding: bool) -> Report {
    let mut report = Report {
        verdict: Verdict::Unknown,
        candidates: Vec::new(),
        certificates: 0,
    };
    let mut faces: Vec<_> = input.iter().collect();
    faces.sort_by_key(|f| f.id);
    if !valid(&faces) {
        return report;
    }
    let boxes: Vec<_> = faces
        .iter()
        .map(|f| {
            let pad = DVec3::splat(f.activation_m + EPS);
            let points = f.start.iter().chain(&f.end).copied();
            (
                points.clone().reduce(DVec3::min).unwrap() - pad,
                points.reduce(DVec3::max).unwrap() + pad,
            )
        })
        .collect();
    report.verdict = Verdict::CertifiedClear;
    for (i, j) in crate::conformal_clearance::swept_pairs(&boxes) {
        let (a, b) = (faces[i], faces[j]);
        let class = if a.surface == Surface::Body || b.surface == Surface::Body {
            Class::Body
        } else if a.id.piece_id == b.id.piece_id {
            Class::SelfContact
        } else {
            Class::InterPiece
        };
        let unpadded;
        let (a, b) = if body_padding && a.surface == Surface::Body && b.surface == Surface::Body {
            unpadded = [a, b].map(|f| Face { hard_m: 0., ..*f });
            (&unpadded[0], &unpadded[1])
        } else {
            (a, b)
        };
        let start = witness::closest(a.start, b.start);
        let verdict = interval::pair(a, b, start, &mut report.certificates);
        report.candidates.push(Candidate {
            ids: [a.id, b.id],
            class,
            hard_m: a.hard_m + b.hard_m,
            activation_m: a.activation_m + b.activation_m,
            start,
            verdict,
        });
        report.verdict = match (report.verdict, verdict) {
            (Verdict::Unknown, _) | (_, Verdict::Unknown) => Verdict::Unknown,
            (
                Verdict::PotentialContact { toi_lower: x },
                Verdict::PotentialContact { toi_lower: y },
            ) => Verdict::PotentialContact {
                toi_lower: x.min(y),
            },
            (Verdict::CertifiedClear, v) | (v, Verdict::CertifiedClear) => v,
        };
    }
    if !outside(&faces) {
        report.verdict = Verdict::Unknown;
    }
    report
}

/// Atomically advance accepted faces to their proposed endpoints. The caller
/// retains the complete original slice (including proposals) on rejection.
pub fn try_step(faces: &mut [Face]) -> Report {
    let report = certify(faces);
    if report.verdict == Verdict::CertifiedClear {
        for f in faces {
            f.start = f.end;
        }
    }
    report
}
