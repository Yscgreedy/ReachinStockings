//! Experimental static endpoint barrier. This is not the continuous gate:
//! neither certificates, adjacency rules nor the source proxy are changed.
//! Only a complete, unambiguous endpoint inventory has an assembled gradient.
use super::{DVec3, EPS, Face, Id, Surface, Tri, valid};
use std::collections::BTreeMap;

mod closest;
use closest::closest;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VertexId {
    pub piece_id: u32,
    pub vertex_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexRole {
    FreeCloth,
    FixedCloth,
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PhysicalFeature {
    Vertex(VertexId),
    Edge([VertexId; 2]),
    Face(Id),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Support {
    /// The original stable face ID and the actual ordered physical corners.
    pub face: Id,
    pub corners: [VertexId; 3],
    pub feature: PhysicalFeature,
    pub weights: [f64; 3],
    pub point_m: DVec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndpointWitness {
    pub a: Support,
    pub b: Support,
    /// Feasible upper bound; equals the distance for a resolved witness.
    pub distance_m: f64,
    /// Direction A to B, recomputed from these endpoint supports; present
    /// only with positive separating projections, not necessarily above hard.
    pub normal_a_to_b: Option<DVec3>,
    /// Minimum of all nine separating projections (a lower bound).
    pub separating_lower_m: f64,
    /// Multiple numerically distinct near-minimal supports, if any.
    pub tied_supports: usize,
    /// Ill-conditioned interior near-parallel minimizer, if encountered.
    pub near_parallel: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarrierValue {
    pub energy_j: f64,
    /// dE/dd, N. Negative inside the activation band.
    pub radial_gradient_n: f64,
    /// d²E/dd², N/m. Positive in the active band; never a full Hessian.
    pub radial_curvature_n_m: f64,
}

impl BarrierValue {
    const ZERO: Self = Self {
        energy_j: 0.,
        radial_gradient_n: 0.,
        radial_curvature_n_m: 0.,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointError {
    InvalidScene,
    InvalidRoles,
    InvalidStiffness,
    InvalidBarrier,
    HardGap,
    NonFinite,
}

/// Nominal kappa in N/m; no physical textile stiffness is inferred. The
/// energy and its first two radial derivatives vanish at activation.
/// A zero-width band has no force, but still requires a positive hard gap.
pub fn barrier_value(
    distance_m: f64,
    hard_m: f64,
    activation_m: f64,
    kappa_n_m: f64,
) -> Result<BarrierValue, EndpointError> {
    if !(kappa_n_m.is_finite() && kappa_n_m > 0.) {
        return Err(EndpointError::InvalidStiffness);
    }
    if !distance_m.is_finite()
        || !hard_m.is_finite()
        || !activation_m.is_finite()
        || hard_m < 0.
        || activation_m < hard_m
    {
        return Err(EndpointError::InvalidBarrier);
    }
    let gap = distance_m - hard_m;
    if gap <= EPS {
        return Err(EndpointError::HardGap);
    }
    if distance_m >= activation_m {
        return Ok(BarrierValue::ZERO);
    }
    let width = activation_m - hard_m;
    let q = gap / width;
    let t = (activation_m - distance_m) / width;
    // Keep the subtraction from the activation boundary accurate as q tends
    // to one, without taking log1p(-1) near the hard boundary.
    let log = if t < 0.5 { (-t).ln_1p() } else { q.ln() };
    let value = BarrierValue {
        energy_j: -kappa_n_m * width * width * t * t * log,
        radial_gradient_n: kappa_n_m * width * (2. * t * log - t * t / q),
        radial_curvature_n_m: kappa_n_m * (-2. * log + 4. * t / q + (t / q).powi(2)),
    };
    if value.energy_j.is_finite()
        && value.energy_j >= 0.
        && value.radial_gradient_n.is_finite()
        && value.radial_gradient_n <= 0.
        && value.radial_curvature_n_m.is_finite()
        && value.radial_curvature_n_m >= 0.
    {
        Ok(value)
    } else {
        Err(EndpointError::NonFinite)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairStatus {
    BodyBody,
    SamePieceIncident,
    Inactive,
    Active,
    HardViolation,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambiguity {
    HardGapNotSeparated,
    ActivationBoundaryUnresolved,
    DistinctClosestSupports,
    NearParallelUnresolved,
    ProjectionDistanceUnresolved,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndpointPair {
    pub ids: [Id; 2],
    pub hard_m: f64,
    pub activation_m: f64,
    pub status: PairStatus,
    pub ambiguity: Option<Ambiguity>,
    pub witness: Option<EndpointWitness>,
    pub barrier: Option<BarrierValue>,
}

impl EndpointPair {
    /// PSD rank-one Gauss–Newton **preconditioner** quadratic form
    /// φ''(d) (∇d·δx)^2, not the full Cartesian contact Hessian.
    /// For an active resolved pair only. All six ordered corner directions
    /// are supplied, including those held fixed by the caller.
    pub fn gn_preconditioner_quadratic(&self, da: Tri, db: Tri) -> Option<f64> {
        if self.status != PairStatus::Active {
            return None;
        }
        let w = self.witness?;
        let n = w.normal_a_to_b?;
        let radial = self.barrier?.radial_curvature_n_m;
        let dd = (weighted_point(db, w.b.weights) - weighted_point(da, w.a.weights)).dot(n);
        let value = radial * dd * dd;
        (value.is_finite() && value >= 0.).then_some(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VertexForce {
    pub id: VertexId,
    pub role: VertexRole,
    pub position_m: DVec3,
    /// Mechanical force, the negative derivative of energy with respect to position.
    /// For fixed and body coordinates this is the force on that constraint/shell,
    /// not an integration update; the holding reaction is its opposite.
    pub force_n: DVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndpointForces {
    pub energy_j: f64,
    pub vertices: Vec<VertexForce>,
    pub free_cloth_n: DVec3,
    pub fixed_cloth_n: DVec3,
    pub body_n: DVec3,
    pub net_force_n: DVec3,
    pub net_torque_about_origin_nm: DVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndpointReport {
    pub kappa_n_m: f64,
    pub pairs: Vec<EndpointPair>,
    /// None when any eligible pair is unresolved. Never provide a partial
    /// assembled energy/force as an admissible endpoint.
    pub forces: Option<EndpointForces>,
}

fn corner_ids(f: &Face) -> [VertexId; 3] {
    f.physical_vertex_id.map(|vertex_id| VertexId {
        piece_id: f.id.piece_id,
        vertex_id,
    })
}

fn weighted_point(t: Tri, w: [f64; 3]) -> DVec3 {
    t[0] * w[0] + t[1] * w[1] + t[2] * w[2]
}

fn support(f: &Face, weights: [f64; 3]) -> Support {
    let corners = corner_ids(f);
    let mut active: Vec<_> = corners
        .into_iter()
        .zip(weights)
        .filter_map(|(id, w)| (w > 0.).then_some(id))
        .collect();
    active.sort_unstable();
    let feature = match active.as_slice() {
        &[a] => PhysicalFeature::Vertex(a),
        &[a, b] => PhysicalFeature::Edge([a, b]),
        _ => PhysicalFeature::Face(f.id),
    };
    Support {
        face: f.id,
        corners,
        feature,
        weights,
        point_m: weighted_point(f.end, weights),
    }
}

/// Complete static candidate inventory with the same sorted, padded BVH as
/// the continuous gate. Requires exact start=end and an exhaustive physical
/// vertex role map. Body-body and same-piece incident pairs are excluded
/// from energy *only*. The caller must still enforce the unchanged full
/// scene CCD, body shell and independent endpoint checks before acceptance.
/// A separate contribution is associated with each stable face pair; this
/// nominal experiment does not assert mesh-invariant contact pressure.
pub fn evaluate(
    input: &[Face],
    roles: &BTreeMap<VertexId, VertexRole>,
    kappa_n_m: f64,
) -> Result<EndpointReport, EndpointError> {
    if !(kappa_n_m.is_finite() && kappa_n_m > 0.) {
        return Err(EndpointError::InvalidStiffness);
    }
    let mut faces: Vec<_> = input.iter().collect();
    faces.sort_by_key(|f| f.id);
    if !valid(&faces) || faces.iter().any(|f| f.start != f.end) {
        return Err(EndpointError::InvalidScene);
    }
    let mut vertices = BTreeMap::new();
    for f in &faces {
        for (id, position_m) in corner_ids(f).into_iter().zip(f.end) {
            let role = *roles.get(&id).ok_or(EndpointError::InvalidRoles)?;
            if (role == VertexRole::Body) != (f.surface == Surface::Body) {
                return Err(EndpointError::InvalidRoles);
            }
            vertices.insert(
                id,
                VertexForce {
                    id,
                    role,
                    position_m,
                    force_n: DVec3::ZERO,
                },
            );
        }
    }
    if vertices.len() != roles.len() {
        return Err(EndpointError::InvalidRoles);
    }
    let boxes: Vec<_> = faces
        .iter()
        .map(|f| {
            let pad = DVec3::splat(f.activation_m + EPS);
            (
                f.end.into_iter().reduce(DVec3::min).unwrap() - pad,
                f.end.into_iter().reduce(DVec3::max).unwrap() + pad,
            )
        })
        .collect();
    let mut pairs = Vec::new();
    let mut energy_j = 0.;
    let mut complete = true;
    for (i, j) in crate::conformal_clearance::swept_pairs(&boxes) {
        let (a, b) = (faces[i], faces[j]);
        let hard_m = a.hard_m + b.hard_m;
        let activation_m = a.activation_m + b.activation_m;
        let ids = [a.id, b.id];
        let mut pair = EndpointPair {
            ids,
            hard_m,
            activation_m,
            status: PairStatus::Ambiguous,
            ambiguity: None,
            witness: None,
            barrier: None,
        };
        if a.surface == Surface::Body && b.surface == Surface::Body {
            pair.status = PairStatus::BodyBody;
        } else if a.id.piece_id == b.id.piece_id
            && a.physical_vertex_id
                .iter()
                .any(|v| b.physical_vertex_id.contains(v))
        {
            pair.status = PairStatus::SamePieceIncident;
        } else {
            let w = closest(a, b);
            pair.witness = Some(w);
            if w.distance_m <= hard_m + EPS {
                pair.status = PairStatus::HardViolation;
            } else if !w.separating_lower_m.is_finite() || w.separating_lower_m <= hard_m + EPS {
                pair.ambiguity = Some(Ambiguity::HardGapNotSeparated);
            } else if w.separating_lower_m > w.distance_m + EPS {
                pair.ambiguity = Some(Ambiguity::ProjectionDistanceUnresolved);
            } else if w.separating_lower_m >= activation_m {
                pair.status = PairStatus::Inactive;
                pair.barrier = Some(BarrierValue::ZERO);
            } else if w.distance_m >= activation_m {
                pair.ambiguity = Some(Ambiguity::ActivationBoundaryUnresolved);
            } else if w.tied_supports != 1 {
                pair.ambiguity = Some(Ambiguity::DistinctClosestSupports);
            } else if w.near_parallel {
                pair.ambiguity = Some(Ambiguity::NearParallelUnresolved);
            } else if w.normal_a_to_b.is_none() || (w.distance_m - w.separating_lower_m).abs() > EPS
            {
                pair.ambiguity = Some(Ambiguity::ProjectionDistanceUnresolved);
            } else {
                let value = barrier_value(w.distance_m, hard_m, activation_m, kappa_n_m)?;
                let n = w.normal_a_to_b.unwrap();
                let f = n * value.radial_gradient_n;
                // d(distance)/dx_a = -wa*n; d(distance)/dx_b = wb*n.
                for (support, force) in [(w.a, f), (w.b, -f)] {
                    for (id, weight) in support.corners.into_iter().zip(support.weights) {
                        vertices.get_mut(&id).unwrap().force_n += force * weight;
                    }
                }
                energy_j += value.energy_j;
                pair.status = PairStatus::Active;
                pair.barrier = Some(value);
            }
            if matches!(
                pair.status,
                PairStatus::HardViolation | PairStatus::Ambiguous
            ) {
                complete = false;
            }
        }
        pairs.push(pair);
    }
    let forces = if complete {
        let vertices: Vec<_> = vertices.into_values().collect();
        let force_of = |role| {
            vertices
                .iter()
                .filter(|x| x.role == role)
                .map(|x| x.force_n)
                .sum()
        };
        let forces = EndpointForces {
            energy_j,
            free_cloth_n: force_of(VertexRole::FreeCloth),
            fixed_cloth_n: force_of(VertexRole::FixedCloth),
            body_n: force_of(VertexRole::Body),
            net_force_n: vertices.iter().map(|x| x.force_n).sum(),
            net_torque_about_origin_nm: vertices
                .iter()
                .map(|x| x.position_m.cross(x.force_n))
                .sum(),
            vertices,
        };
        if !forces.energy_j.is_finite()
            || !forces.net_force_n.is_finite()
            || !forces.net_torque_about_origin_nm.is_finite()
            || [forces.free_cloth_n, forces.fixed_cloth_n, forces.body_n]
                .iter()
                .any(|v| !v.is_finite())
            || forces.vertices.iter().any(|v| !v.force_n.is_finite())
        {
            return Err(EndpointError::NonFinite);
        }
        Some(forces)
    } else {
        None
    };
    Ok(EndpointReport {
        kappa_n_m,
        pairs,
        forces,
    })
}

#[cfg(test)]
mod tests;
