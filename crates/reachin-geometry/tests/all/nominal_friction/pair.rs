//! One nominal pair in SI units. Rigid translational DOFs per side, so
//! J M^-1 J^T reduces to the sum of inverse sheet masses (weights sum to one).
//! No deformation, spin dynamics, contact detection or pressure inference.
use glam::{DMat3, DVec3 as V};
use reachin_geometry::continuous_contact::Id;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feature {
    pub face: Id,
    pub vertices: [u32; 3],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pair {
    pub features: [Feature; 2],
    pub inverse_kg: [f64; 2],
    pub mu_s: f64,
    pub mu_k: f64,
    // Bump on remesh or material/boundary replacement.
    pub generation: u64,
}
pub type Tri = [V; 3];
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub pair: Pair,
    pub weights: [[f64; 3]; 2],
    pub local_offset: V,
    pub path_m: f64,
}
#[derive(Debug)]
pub struct Reaction {
    pub nodes_n: [Tri; 2],
    pub sticking: bool,
    pub slip_m: V,
    pub friction_j: f64,
    pub next: Option<Anchor>,
}

fn frame([a, b, c]: Tri) -> Option<DMat3> {
    let x = (b - a).try_normalize()?;
    let z = x.cross(c - a).try_normalize()?;
    Some(DMat3::from_cols(x, z.cross(x), z))
}
fn offset(points: [Tri; 2], weights: [[f64; 3]; 2]) -> V {
    let point = |i: usize| (0..3).map(|j| points[i][j] * weights[i][j]).sum::<V>();
    point(0) - point(1)
}

pub struct Trial {
    pub start: [Tri; 2],
    /// Predicted positions under external drive alone, with balanced normal load.
    pub free: [Tri; 2],
    pub weights: [[f64; 3]; 2],
    pub nominal_normal_n: f64,
    pub dt_s: f64,
    /// Initial relative tangential velocity in the rotating frame, world axes at end.
    pub relative_m_s: V,
}

impl Pair {
    // Each call evaluates a single pair once. A caller must discard next on rejection.
    pub fn solve(self, old: Option<Anchor>, t: Trial) -> Result<Reaction, &'static str> {
        let n = t.nominal_normal_n;
        let dt = t.dt_s;
        let inv = self.inverse_kg.iter().sum::<f64>();
        let mobility = 0.5 * dt * dt * inv;
        let [a, b] = self.features;
        if a.face == b.face
            || (a.face.piece_id == b.face.piece_id
                && a.vertices.iter().any(|v| b.vertices.contains(v)))
            || self.features.iter().any(|f| {
                let [i, j, k] = f.vertices;
                i == j || j == k || k == i
            })
            || self.inverse_kg.iter().any(|m| *m < 0.)
            || !mobility.is_finite()
            || mobility <= 0.
            || dt <= 0.
            || !n.is_finite()
            || n < 0.
            || !self.mu_s.is_finite()
            || !(0. ..=self.mu_s).contains(&self.mu_k)
            || !(self.mu_s * n).is_finite()
            || !t.relative_m_s.is_finite()
            || t.weights.iter().any(|w| {
                w.iter().any(|x| !(0. ..=1.).contains(x))
                    || (w.iter().sum::<f64>() - 1.).abs() > 1e-12
            })
        {
            return Err("invalid pair or load");
        }
        for points in [t.start, t.free] {
            let upper = frame(points[0]).ok_or("invalid upper frame")?;
            let lower = frame(points[1]).ok_or("invalid lower frame")?;
            if upper.z_axis.dot(lower.z_axis) < 1. - 1e-10 {
                return Err("inconsistent sheet orientation");
            }
        }
        let before = frame(t.start[1]).ok_or("invalid frame")?;
        let after = frame(t.free[1]).ok_or("invalid frame")?;
        let normal = after.z_axis;
        let tangent = |x: V| x - normal * x.dot(normal);
        let ongoing = old.filter(|h| h.pair == self);
        let weights = ongoing.map_or(t.weights, |h| h.weights);
        let local = before.transpose() * offset(t.start, weights);
        if ongoing.is_some_and(|h| h.local_offset.distance(local) > 1e-10) {
            return Err("stale pose");
        }
        let predicted = tangent(offset(t.free, weights) - after * local);
        let v = t.relative_m_s;
        let trial = -predicted / mobility;
        if !trial.is_finite() || v.dot(normal).abs() > 1e-10 {
            return Err("invalid prediction");
        }
        let moving = v.length() > 1e-12;
        // Barycentric subtraction followed by division by dt² loses a few
        // digits at equality. Resolve a narrow relative tie in favour of
        // stick, always capping the force at the exact cone boundary.
        let limit = self.mu_s * n;
        let sticking = n > 0. && !moving && trial.length() <= limit * (1. + 1e-11);
        let friction = if sticking {
            trial.clamp_length_max(limit)
        } else {
            -(if moving { v } else { predicted }).normalize_or_zero() * (self.mu_k * n)
        };
        let slip = if sticking {
            V::ZERO
        } else {
            predicted + mobility * friction
        };
        // Even at zero friction an active anchor records distance, so its
        // chord must not span a stop or turn. Only zero load discards history.
        let end_v = 2. * slip / dt - v;
        if moving
            && n > 0.
            && (end_v.dot(v.normalize()) < -1e-10 || end_v.cross(v.normalize()).length() > 1e-10)
        {
            return Err("split sliding interval");
        }
        let force = normal * n + friction;
        let work = friction.dot(slip);
        if !force.is_finite() || !slip.is_finite() || !work.is_finite() || work > 0. {
            return Err("invalid reaction");
        }
        // Hold both material points in stick. On slip rebase to the supplied
        // witness, storing its offset after applying the pair correction.
        let retained = if sticking { weights } else { t.weights };
        let next = (n > 0.).then(|| Anchor {
            pair: self,
            weights: retained,
            local_offset: after.transpose() * (offset(t.free, retained) + mobility * friction),
            path_m: ongoing.map_or(0., |h| h.path_m) + slip.length(),
        });
        Ok(Reaction {
            nodes_n: [
                retained[0].map(|w| w * force),
                retained[1].map(|w| -w * force),
            ],
            sticking,
            slip_m: slip,
            friction_j: work,
            next,
        })
    }
}
