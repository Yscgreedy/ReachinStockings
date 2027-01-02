//! Opt-in fixed-source, frictionless contact-active implicit experiment.
//! The C2 disabled path remains the original inertial step.
use super::*;
use crate::continuous_contact::endpoint_barrier::{
    self as barrier, EndpointForces, PairStatus, VertexId, VertexRole,
};
use kinematic_targets::KinematicRole;
use optimizer::minimize_guarded;
use std::{cell::Cell, collections::BTreeMap};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContactMode {
    Disabled,
    /// Nominal κ in N/m. Not calibrated textile or pressure data.
    Nominal {
        kappa_n_m: f64,
    },
}

#[derive(Debug, PartialEq)]
pub struct ContactEndpoint {
    pub forces: EndpointForces,
    pub inventory_pairs: usize,
    pub static_certificates: usize,
    pub static_shell_candidates: usize,
    pub static_shell_certificates: usize,
    /// Explicit deformed inner followed by outer positions, stable shell topology.
    pub shell_positions_m: Vec<DVec3>,
    pub shell_faces: Vec<[u32; 3]>,
    pub active_pairs: usize,
    pub active_free_pairs: usize,
    pub min_candidate_gap_m: f64,
    pub free_force_l2_n: f64,
    pub max_free_force_n: f64,
}

/// A numerical optimizer segment, *not* physical time advancement.
/// Read-only coordinates allow independent replay of every admission.
#[derive(Debug, PartialEq)]
pub struct IterateCertificate {
    pub from_m: Vec<DVec3>,
    pub to_m: Vec<DVec3>,
    pub candidates: usize,
    pub certificates: usize,
    pub from_shell_m: Vec<DVec3>,
    pub to_shell_m: Vec<DVec3>,
    pub shell_candidates: usize,
    pub shell_certificates: usize,
}

#[derive(Debug, PartialEq)]
pub struct ContactActiveReceipt {
    pub source_identity: SourceIdentity,
    pub source_region: DynamicRegion,
    pub source_piece_id: u32,
    pub source_side: LegSide,
    pub source_time_sec: f32,
    pub thickness_material: Receipt,
    pub hard_radius_m: f64,
    pub activation_radius_m: f64,
    pub nominal_mass_kg: f64,
    pub nominal_free_mass_kg: f64,
    pub kappa_n_m: f64,
    pub initial_inward_speed_m_s: f64,
    pub advanced_sec: f64,
    pub elapsed_sec: f64,
    pub before: ContactEndpoint,
    pub after: ContactEndpoint,
    pub elastic_before_j: f64,
    pub elastic_after_j: f64,
    pub kinetic_before_j: f64,
    pub kinetic_after_j: f64,
    pub objective_before_j: f64,
    pub objective_after_j: f64,
    pub max_initial_residual_n: f64,
    pub max_free_residual_n: f64,
    pub rms_free_residual_n: f64,
    pub residual_tolerance_n: f64,
    pub net_elastic_gradient_n: DVec3,
    pub net_inertial_force_n: DVec3,
    /// Holding reaction on the prescribed cloth pins, opposing elastic
    /// plus contact forces on those fixed coordinates.
    pub pin_holding_reaction_n: DVec3,
    /// Holding reaction on the fixed body proxy, not a physical skin stress.
    pub body_proxy_holding_reaction_n: DVec3,
    pub force_balance_n: DVec3,
    pub max_displacement_m: f64,
    pub iterations: usize,
    pub line_trials: usize,
    pub objective_evaluations: usize,
    pub objective_refusals: usize,
    pub iterate_sweep_refusals: usize,
    pub accepted_iterates: Vec<IterateCertificate>,
    pub preconditioner_ridge_n_m: f64,
    pub swept: Report,
    pub shell_swept: Report,
}

#[derive(Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum ContactStepReceipt {
    Disabled(InertialReceipt),
    Active(ContactActiveReceipt),
}

pub struct ContactActiveState<'s, 'r> {
    state: FixedBodyState<'s, 'r>,
    mode: ContactMode,
    roles: BTreeMap<VertexId, VertexRole>,
    initial_inward_speed_m_s: f64,
}

const INWARD_SEED_M: f64 = 0.00005;
// Smaller contact-only experimental time step; the original C2 MIN_DT_SEC
// and disabled path are unchanged. This is not a practical time-rate claim.
const CONTACT_MIN_DT_SEC: f64 = 1. / 15360.;
const MAX_INITIAL_INWARD_SPEED_M_S: f64 = 0.05;

fn role_map(model: &FixedBodyShell<'_>) -> Result<BTreeMap<VertexId, VertexRole>, InertialError> {
    let mut roles = BTreeMap::new();
    for f in &model.body_faces {
        for vertex_id in f.physical_vertex_id {
            roles.insert(
                VertexId {
                    piece_id: f.id.piece_id,
                    vertex_id,
                },
                VertexRole::Body,
            );
        }
    }
    for n in model.map.nodes() {
        let role = if n.role == KinematicRole::Free {
            VertexRole::FreeCloth
        } else {
            VertexRole::FixedCloth
        };
        if roles
            .insert(
                VertexId {
                    piece_id: model.replay.layer.piece_id,
                    vertex_id: n.stable_id,
                },
                role,
            )
            .is_some()
        {
            return Err(InertialError::Source("contact physical identity collision"));
        }
    }
    Ok(roles)
}

fn seed_inner<'s, 'r>(
    model: &'s FixedBodyShell<'r>,
) -> Result<FixedBodyState<'s, 'r>, InertialError> {
    let mut p = model.reference.clone();
    for &i in &model.free {
        p[i] -= model.source_normals[i] * INWARD_SEED_M;
    }
    let (envelope, seed_sweep, seed_shell_sweep) =
        model.certified_endpoint(&model.replay.current().geometry.envelope, p)?;
    Ok(FixedBodyState {
        model,
        envelope,
        velocities_m_s: vec![DVec3::ZERO; model.reference.len()],
        elapsed_sec: 0.,
        mass_scale: None,
        seed_sweep,
        seed_shell_sweep,
    })
}

impl<'r> FixedBodyShell<'r> {
    /// Exact 0.050 mm certified inward source-normal free-node seed from
    /// the C3a real probe. Pins and initial velocity are unchanged/zero.
    /// This does not apply contact forces or step time.
    pub fn seed_contact_inward(
        &self,
        mode: ContactMode,
    ) -> Result<ContactActiveState<'_, 'r>, InertialError> {
        self.seed_contact_inward_with_speed(mode, 0.)
    }

    /// Optional prescribed initial inward velocity, not a continuously
    /// enforced target. Pins remain fixed; following velocity comes only
    /// from accepted mechanical steps. Bounded to the explicit 0.05 m/s
    /// incoming diagnostic control.
    pub fn seed_contact_inward_with_speed(
        &self,
        mode: ContactMode,
        inward_speed_m_s: f64,
    ) -> Result<ContactActiveState<'_, 'r>, InertialError> {
        if !(0. ..=MAX_INITIAL_INWARD_SPEED_M_S).contains(&inward_speed_m_s) {
            return Err(InertialError::Invalid("contact initial speed"));
        }
        if let ContactMode::Nominal { kappa_n_m } = mode
            && (!kappa_n_m.is_finite() || kappa_n_m <= 0.) {
                return Err(InertialError::Invalid("contact kappa"));
            }
        let mut state = seed_inner(self)?;
        if inward_speed_m_s != 0. {
            for &i in &self.free {
                state.velocities_m_s[i] = -self.source_normals[i] * inward_speed_m_s;
            }
        }
        let roles = role_map(self)?;
        let experiment = ContactActiveState {
            state,
            mode,
            roles,
            initial_inward_speed_m_s: inward_speed_m_s,
        };
        if let ContactMode::Nominal { kappa_n_m } = mode {
            let eval = experiment.endpoint(experiment.positions_m(), kappa_n_m)?;
            if eval.active_free_pairs == 0 || eval.free_force_l2_n <= 0. {
                return Err(InertialError::Contact("no supported initial free contact"));
            }
        }
        Ok(experiment)
    }
}

impl ContactActiveState<'_, '_> {
    pub fn positions_m(&self) -> &[DVec3] {
        self.state.positions_m()
    }
    pub fn velocities_m_s(&self) -> &[DVec3] {
        self.state.velocities_m_s()
    }
    pub fn elapsed_sec(&self) -> f64 {
        self.state.elapsed_sec()
    }
    pub fn seed_sweep(&self) -> &Report {
        self.state.seed_sweep()
    }
    pub fn seed_shell_sweep(&self) -> &Report {
        self.state.seed_shell_sweep()
    }
    pub fn mode(&self) -> ContactMode {
        self.mode
    }

    fn endpoint(&self, p: &[DVec3], kappa: f64) -> Result<ContactEndpoint, InertialError> {
        let model = self.state.model;
        // Rebuild actual area-weighted deformed normals and explicit shell
        // at this trial endpoint. A static call has that same geometry at
        // both ends, not a swept kinematic source-to-trial substitution.
        model.check_positions(p)?;
        let candidate = self
            .state
            .envelope
            .deformed_against_body(p.to_vec(), model.replay.current().body())
            .map_err(InertialError::Endpoint)?;
        let (verified, hard, shell) = model.certified_endpoint(&candidate, p.to_vec())?;
        if verified.middle() != p
            || verified.inner() != candidate.inner()
            || verified.outer() != candidate.outer()
            || verified.shell_faces() != candidate.shell_faces()
        {
            return Err(InertialError::Endpoint(
                "static deformed contact envelope changed",
            ));
        }
        let faces = model.scene_faces(p, p)?;
        let report =
            barrier::evaluate(&faces, &self.roles, kappa).map_err(InertialError::ContactBarrier)?;
        if report.pairs.len() != hard.candidates.len()
            || report.pairs.iter().zip(&hard.candidates).any(|(a, b)| {
                a.ids != b.ids
                    || a.activation_m != b.activation_m
                    || (a.status != PairStatus::BodyBody && a.hard_m != b.hard_m)
            })
        {
            return Err(InertialError::Contact(
                "contact inventory differs from full hard gate",
            ));
        }
        let forces = match report.forces {
            Some(forces) => forces,
            None => {
                let p = report
                    .pairs
                    .iter()
                    .find(|p| matches!(p.status, PairStatus::HardViolation | PairStatus::Ambiguous))
                    .ok_or(InertialError::Contact("endpoint refused without witness"))?;
                return Err(InertialError::ContactPair {
                    ids: p.ids,
                    status: p.status,
                    ambiguity: p.ambiguity,
                });
            }
        };
        let active_pairs = report
            .pairs
            .iter()
            .filter(|p| p.status == PairStatus::Active)
            .count();
        let active_free_pairs = report
            .pairs
            .iter()
            .filter(|p| {
                p.status == PairStatus::Active
                    && p.witness.is_some_and(|w| {
                        [w.a, w.b].iter().any(|s| {
                            s.corners
                                .iter()
                                .zip(s.weights)
                                .any(|(id, w)| w > 0. && self.roles[id] == VertexRole::FreeCloth)
                        })
                    })
            })
            .count();
        let min_candidate_gap_m = report
            .pairs
            .iter()
            .filter_map(|p| p.witness.map(|w| w.distance_m - p.hard_m))
            .fold(f64::INFINITY, f64::min);
        let free_force_l2_n = forces
            .vertices
            .iter()
            .filter(|v| v.role == VertexRole::FreeCloth)
            .map(|v| v.force_n.length_squared())
            .sum::<f64>()
            .sqrt();
        let max_free_force_n = forces
            .vertices
            .iter()
            .filter(|v| v.role == VertexRole::FreeCloth)
            .map(|v| v.force_n.length())
            .fold(0., f64::max);
        if !free_force_l2_n.is_finite()
            || !max_free_force_n.is_finite()
            || forces.net_force_n.length() > 1e-10
            || forces.net_torque_about_origin_nm.length() > 1e-10
        {
            return Err(InertialError::EnergyOrForceBalance);
        }
        Ok(ContactEndpoint {
            forces,
            inventory_pairs: hard.candidates.len(),
            static_certificates: hard.certificates,
            static_shell_candidates: shell.candidates.len(),
            static_shell_certificates: shell.certificates,
            shell_positions_m: [verified.inner(), verified.outer()].concat(),
            shell_faces: verified.shell_faces().to_vec(),
            active_pairs,
            active_free_pairs,
            min_candidate_gap_m,
            free_force_l2_n,
            max_free_force_n,
        })
    }

    fn dense_contact_forces(
        &self,
        p: &[DVec3],
        e: &ContactEndpoint,
    ) -> Result<Vec<DVec3>, InertialError> {
        let model = self.state.model;
        let mut out = Vec::with_capacity(model.reference.len());
        for (i, n) in model.map.nodes().iter().enumerate() {
            let key = VertexId {
                piece_id: model.replay.layer.piece_id,
                vertex_id: n.stable_id,
            };
            let v = &e.forces.vertices[e
                .forces
                .vertices
                .binary_search_by_key(&key, |v| v.id)
                .map_err(|_| InertialError::Source("missing physical contact force"))?];
            if n.dense_index as usize != i
                || v.position_m != p[i]
                || self.roles[&key] != v.role
                || v.role == VertexRole::Body
            {
                return Err(InertialError::Source("contact force identity mismatch"));
            }
            out.push(v.force_n);
        }
        Ok(out)
    }

    fn objective(
        &self,
        q: &[f64],
        predicted: &[f64],
        coef: &[f64],
        kappa: f64,
    ) -> Result<Objective, InertialError> {
        let m = self.state.model;
        if q.len() != m.free.len() * 3
            || predicted.len() != q.len()
            || coef.len() != q.len()
            || q.iter().any(|v| !v.is_finite())
        {
            return Err(InertialError::Invalid("contact objective coordinates"));
        }
        let p = unpack(&m.reference, &m.free, q);
        let e = self.endpoint(&p, kappa)?;
        let f = self.dense_contact_forces(&p, &e)?;
        let mut obj = m.objective(q, predicted, coef)?;
        obj.value_j += e.forces.energy_j;
        for (g, f) in obj.gradient_n.iter_mut().zip(pack(&f, &m.free)) {
            *g -= f;
        }
        if !obj.value_j.is_finite() || obj.gradient_n.iter().any(|x| !x.is_finite()) {
            return Err(InertialError::Invalid("nonfinite contact objective"));
        }
        Ok(obj)
    }

    fn certify_iterate_from(
        &self,
        base: &Envelope,
        from: &[f64],
        to: &[f64],
    ) -> Result<(Envelope, IterateCertificate), InertialError> {
        let m = self.state.model;
        if from.len() != m.free.len() * 3 || to.len() != from.len() {
            return Err(InertialError::Invalid("contact trial coordinates"));
        }
        let from_m = unpack(&m.reference, &m.free, from);
        let to_m = unpack(&m.reference, &m.free, to);
        // Never rebuild the previous numerical shell from the source or use
        // a rejected trial as its starting point. Carry its actual envelope.
        if base.middle() != from_m {
            return Err(InertialError::Invalid(
                "stale accepted numerical contact envelope",
            ));
        }
        let (candidate, r, shell) = m.certified_endpoint(base, to_m.clone())?;
        let receipt = IterateCertificate {
            from_m,
            to_m,
            candidates: r.candidates.len(),
            certificates: r.certificates,
            from_shell_m: [base.inner(), base.outer()].concat(),
            to_shell_m: [candidate.inner(), candidate.outer()].concat(),
            shell_candidates: shell.candidates.len(),
            shell_certificates: shell.certificates,
        };
        Ok((candidate, receipt))
    }

    /// Transactional step. Disabled delegates directly to the old C2 path;
    /// active mode certifies every objective endpoint, every accepted Armijo
    /// segment, and the physical start-to-solution segment independently.
    pub fn advance(
        &mut self,
        dt: f64,
        max_iterations: usize,
    ) -> Result<ContactStepReceipt, InertialError> {
        let ContactMode::Nominal { kappa_n_m: kappa } = self.mode else {
            return self
                .state
                .advance(dt, max_iterations)
                .map(ContactStepReceipt::Disabled);
        };
        self.advance_contact(dt, max_iterations, kappa)
            .map(ContactStepReceipt::Active)
    }

    fn advance_contact(
        &mut self,
        dt: f64,
        max_iterations: usize,
        kappa: f64,
    ) -> Result<ContactActiveReceipt, InertialError> {
        let next_elapsed = self.state.elapsed_sec + dt;
        if !(0. ..=MAX_HORIZON_SEC).contains(&self.state.elapsed_sec)
            || !(CONTACT_MIN_DT_SEC..=MAX_HORIZON_SEC).contains(&dt)
            || next_elapsed > MAX_HORIZON_SEC
            || max_iterations == 0
            || max_iterations > MAX_ITERATIONS
            || !kappa.is_finite()
            || kappa <= 0.
            || self.state.mass_scale.is_some_and(|m| m != 1.)
        {
            return Err(InertialError::Invalid("unsupported contact step"));
        }
        let m = self.state.model;
        let start = self.positions_m();
        m.check_positions(start)?;
        let velocity = self.velocities_m_s();
        if velocity.len() != start.len()
            || velocity.iter().enumerate().any(|(i, v)| {
                !v.is_finite() || (m.free.binary_search(&i).is_err() && *v != DVec3::ZERO)
            })
        {
            return Err(InertialError::Invalid("contact velocity or pin mismatch"));
        }
        let masses = m.shell.node_masses();
        let coef: Vec<_> = m
            .free
            .iter()
            .flat_map(|&i| [masses[i].mass_kg / (dt * dt); 3])
            .collect();
        if coef.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Err(InertialError::Invalid("contact inertia coefficients"));
        }
        let q0 = pack(start, &m.free);
        let predicted: Vec<_> = q0
            .iter()
            .zip(pack(velocity, &m.free))
            .map(|(x, v)| x + dt * v)
            .collect();
        let before = self.endpoint(start, kappa)?;
        let objective_before = self.objective(&q0, &predicted, &coef, kappa)?.value_j;
        let elastic_before = m.shell.energy(start)?.total_j();
        let kinetic_before = m
            .free
            .iter()
            .map(|&i| 0.5 * masses[i].mass_kg * velocity[i].length_squared())
            .sum::<f64>();
        let n_eval = Cell::new(0);
        let n_refused = Cell::new(0);
        let mut accepted_iterates = Vec::new();
        let mut numerical_base: Option<Envelope> = None;
        let mut iterate_sweep_refusals = 0;
        #[cfg(test)]
        let latest = Cell::new((f64::NAN, f64::NAN));
        #[cfg(test)]
        let last_refusal = std::cell::RefCell::new(None::<String>);
        let solution_result = minimize_guarded(
            q0,
            &m.elastic_hessian,
            &coef,
            max_iterations,
            |q| {
                n_eval.set(n_eval.get() + 1);
                let result = self.objective(q, &predicted, &coef, kappa);
                if result.is_err() {
                    n_refused.set(n_refused.get() + 1);
                    #[cfg(test)]
                    {
                        *last_refusal.borrow_mut() =
                            Some(format!("{:?}", result.as_ref().err().unwrap()));
                    }
                }
                #[cfg(test)]
                if let Ok(o) = &result {
                    latest.set((o.value_j, max_force(&o.gradient_n)));
                }
                result
            },
            |from, to| match self.certify_iterate_from(
                numerical_base.as_ref().unwrap_or(&self.state.envelope),
                from,
                to,
            ) {
                Ok((candidate, c)) => {
                    numerical_base = Some(candidate);
                    accepted_iterates.push(c);
                    #[cfg(test)]
                    eprintln!(
                        "C3B_ITER dt={dt:e} k={kappa} accepted={} objective_j={:e} max_residual_n={:e} evals={} eval_refused={} sweep_refused={}",
                        accepted_iterates.len(),
                        latest.get().0,
                        latest.get().1,
                        n_eval.get(),
                        n_refused.get(),
                        iterate_sweep_refusals
                    );
                    Ok(())
                }
                Err(e) => {
                    iterate_sweep_refusals += 1;
                    Err(e)
                }
            },
        );
        #[cfg(test)]
        if let Err(e) = &solution_result {
            eprintln!(
                "C3B_SOLVE_REFUSED dt={dt:e} k={kappa} error={e:?} accepted={} last_objective/residual={:?} evals={} eval_refused={} sweep_refused={} last_refusal={:?}",
                accepted_iterates.len(),
                latest.get(),
                n_eval.get(),
                n_refused.get(),
                iterate_sweep_refusals,
                last_refusal.borrow()
            );
        }
        let solution = solution_result?;
        let end = unpack(&m.reference, &m.free, &solution.coordinates);
        m.check_positions(&end)?;
        let after = self.endpoint(&end, kappa)?;
        let f = self.dense_contact_forces(&end, &after)?;
        let evaluated = m.shell.evaluate(&end)?;
        let elastic_after = evaluated.energy.total_j();
        let velocities: Vec<_> = end.iter().zip(start).map(|(q, p)| (*q - *p) / dt).collect();
        let mut kinetic_after = 0.;
        let mut net_inertia = DVec3::ZERO;
        let mut pin_holding = DVec3::ZERO;
        let mut elastic_net = DVec3::ZERO;
        let mut independent_residual = Vec::new();
        for (i, &g) in evaluated.gradient_n.iter().enumerate() {
            elastic_net += g;
            if m.free.binary_search(&i).is_ok() {
                let mass = masses[i].mass_kg;
                kinetic_after += 0.5 * mass * velocities[i].length_squared();
                let inertia = mass * (velocities[i] - velocity[i]) / dt;
                net_inertia += inertia;
                independent_residual.extend((inertia + g - f[i]).to_array());
            } else {
                pin_holding += g - f[i];
            }
        }
        let body_holding = -after.forces.body_n;
        let balance = net_inertia - pin_holding - body_holding;
        let residual = max_force(&solution.objective.gradient_n);
        let residual_ref = max_force(&independent_residual);
        let rms = (dot(
            &solution.objective.gradient_n,
            &solution.objective.gradient_n,
        ) / m.free.len() as f64)
            .sqrt();
        let max_disp = end
            .iter()
            .zip(start)
            .map(|(a, b)| a.distance(*b))
            .fold(0., f64::max);
        let total_before = elastic_before + kinetic_before + before.forces.energy_j;
        let total_after = elastic_after + kinetic_after + after.forces.energy_j;
        if [
            total_before,
            total_after,
            residual,
            residual_ref,
            rms,
            max_disp,
        ]
        .iter()
        .any(|v| !v.is_finite())
            || !balance.is_finite()
            || total_after > total_before
            || solution.objective.value_j > objective_before
            || residual > solution.tolerance_n
            || residual_ref > solution.tolerance_n
            || elastic_net.length() > 1e-8
            || balance.length()
                > m.free.len() as f64 * solution.tolerance_n
                    + elastic_net.length()
                    + after.forces.net_force_n.length()
                    + 1e-12
            || max_disp <= 1e-9
            || accepted_iterates.len() != solution.iterations
        {
            return Err(InertialError::EnergyOrForceBalance);
        }
        // This direct segment, not the optimizer path, is the actual time step.
        let (envelope, swept, shell_swept) = m.certified_endpoint(&self.state.envelope, end)?;
        let final_numerical = numerical_base.as_ref().ok_or(InertialError::NonConverged(
            "no accepted numerical contact segment",
        ))?;
        if final_numerical.middle() != envelope.middle()
            || final_numerical.inner() != envelope.inner()
            || final_numerical.outer() != envelope.outer()
            || final_numerical.shell_faces() != envelope.shell_faces()
            || after.shell_positions_m != [envelope.inner(), envelope.outer()].concat()
            || after.shell_faces != envelope.shell_faces()
        {
            return Err(InertialError::Endpoint(
                "contact terminal shell differs from physical commit",
            ));
        }
        let h = m.replay.current().geometry.envelope.offsets();
        let (hard_radius_m, activation_radius_m) = radii(h, h);
        let receipt = ContactActiveReceipt {
            source_identity: m.map.source_identity().clone(),
            source_region: m.map.region(),
            source_piece_id: m.replay.layer.piece_id,
            source_side: m.replay.layer.side,
            source_time_sec: m.replay.current().time_sec,
            thickness_material: h.material,
            hard_radius_m,
            activation_radius_m,
            nominal_mass_kg: m.shell.material_reference().nominal_mass_kg(),
            nominal_free_mass_kg: m.free.iter().map(|&i| masses[i].mass_kg).sum(),
            kappa_n_m: kappa,
            initial_inward_speed_m_s: self.initial_inward_speed_m_s,
            advanced_sec: dt,
            elapsed_sec: next_elapsed,
            before,
            after,
            elastic_before_j: elastic_before,
            elastic_after_j: elastic_after,
            kinetic_before_j: kinetic_before,
            kinetic_after_j: kinetic_after,
            objective_before_j: objective_before,
            objective_after_j: solution.objective.value_j,
            max_initial_residual_n: solution.initial_residual_n,
            max_free_residual_n: residual,
            rms_free_residual_n: rms,
            residual_tolerance_n: solution.tolerance_n,
            net_elastic_gradient_n: elastic_net,
            net_inertial_force_n: net_inertia,
            pin_holding_reaction_n: pin_holding,
            body_proxy_holding_reaction_n: body_holding,
            force_balance_n: balance,
            max_displacement_m: max_disp,
            iterations: solution.iterations,
            line_trials: solution.line_trials,
            objective_evaluations: n_eval.get(),
            objective_refusals: n_refused.get(),
            iterate_sweep_refusals,
            accepted_iterates,
            preconditioner_ridge_n_m: solution.preconditioner_ridge_n_m,
            swept,
            shell_swept,
        };
        self.state.envelope = envelope;
        self.state.velocities_m_s = velocities;
        self.state.elapsed_sec = next_elapsed;
        self.state.mass_scale = Some(1.);
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests;
