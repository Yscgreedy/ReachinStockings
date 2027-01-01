//! Opt-in diagnostic: bounded fixed-body constrained inertial steps of the
//! source-backed worn-incremental shell. C2 is non-contact; the separate
//! `contact_active` child is an opt-in frictionless contact experiment.
use super::*;
use crate::envelope::Envelope;
use crate::reference_shell::{PeriodicShellError, PeriodicSourceShell, ShellError, ShellMaterial};
use kinematic_targets::{KinematicPlacement, KinematicTargetMap};
pub mod contact_active;
pub mod moving_body;
mod optimizer;
use optimizer::{Objective, dot, elastic_hessian, max_force, minimize};

const MAX_FREE_DOFS: usize = 600;
const MAX_ITERATIONS: usize = 200;
const MAX_HORIZON_SEC: f64 = 1. / 60.;
const MIN_DT_SEC: f64 = 1. / 960.;

#[derive(Debug, PartialEq)]
pub enum InertialError {
    Invalid(&'static str),
    Source(&'static str),
    Shell(ShellError),
    Periodic(PeriodicShellError),
    NonConverged(&'static str),
    Sweep(Verdict),
    Endpoint(&'static str),
    EnvelopeSweep(&'static str),
    EnergyOrForceBalance,
    Contact(&'static str),
    ContactBarrier(crate::continuous_contact::endpoint_barrier::EndpointError),
    ContactPair {
        ids: [Id; 2],
        status: crate::continuous_contact::endpoint_barrier::PairStatus,
        ambiguity: Option<crate::continuous_contact::endpoint_barrier::Ambiguity>,
    },
}
impl From<ShellError> for InertialError {
    fn from(value: ShellError) -> Self {
        Self::Shell(value)
    }
}
impl From<PeriodicShellError> for InertialError {
    fn from(value: PeriodicShellError) -> Self {
        Self::Periodic(value)
    }
}

/// Borrow the immutable source replay for this experiment; the original
/// body, source pose, material ledger and targets cannot change under it.
pub struct FixedBodyShell<'r> {
    replay: &'r FrozenRimReplay,
    shell: PeriodicSourceShell,
    map: KinematicTargetMap,
    free: Vec<usize>,
    reference: Vec<DVec3>,
    source_normals: Vec<DVec3>,
    body_faces: Vec<Face>,
    elastic_hessian: Vec<Vec<f64>>,
}

#[derive(Debug, PartialEq)]
pub struct InertialReceipt {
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
    pub advanced_sec: f64,
    pub elapsed_sec: f64,
    pub nominal_mass_scale: f64,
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
    pub pin_reaction_n: DVec3,
    pub force_balance_n: DVec3,
    pub max_displacement_m: f64,
    pub iterations: usize,
    pub line_trials: usize,
    pub preconditioner_ridge_n_m: f64,
    pub swept: Report,
    pub shell_swept: Report,
}

pub struct FixedBodyState<'s, 'r> {
    model: &'s FixedBodyShell<'r>,
    envelope: Envelope,
    velocities_m_s: Vec<DVec3>,
    elapsed_sec: f64,
    mass_scale: Option<f64>,
    seed_sweep: Report,
    seed_shell_sweep: Report,
}

impl<'r> FixedBodyShell<'r> {
    pub fn new(
        replay: &'r FrozenRimReplay,
        material: ShellMaterial,
    ) -> Result<Self, InertialError> {
        if replay.current().time_sec != 0. {
            return Err(InertialError::Invalid(
                "fixed-body experiment requires accepted neutral motion start",
            ));
        }
        let shell = PeriodicSourceShell::from_replay(replay, material)?;
        let map = replay
            .kinematic_target_map()
            .map_err(InertialError::Source)?;
        let frame = map.targets(replay).map_err(InertialError::Source)?;
        let masses = shell.node_masses();
        if shell.material_reference().source_identity() != map.source_identity()
            || frame.source_identity != *map.source_identity()
            || masses.len() != map.nodes().len()
            || masses.iter().zip(map.nodes()).any(|(m, n)| {
                m.stable_id != n.stable_id || !m.mass_kg.is_finite() || m.mass_kg <= 0.
            })
            || shell.material_reference().physical_faces().len() != map.faces().len()
            || shell
                .material_reference()
                .physical_faces()
                .iter()
                .zip(map.faces())
                .any(|(a, b)| {
                    a.stable_id != b.stable_id
                        || a.dense_vertices != b.dense_vertices
                        || a.triangle.stable_vertices != b.stable_vertices
                })
        {
            return Err(InertialError::Source(
                "inertial material and pin identity mismatch",
            ));
        }
        let mut free = Vec::new();
        let mut reference = Vec::new();
        let mut source_normals = Vec::new();
        for (i, target) in frame.targets.iter().enumerate() {
            if target.dense_index as usize != i
                || target.stable_id != masses[i].stable_id
                || matches!(target.placement, KinematicPlacement::FreeReference { .. })
                    != (map.nodes()[i].role == kinematic_targets::KinematicRole::Free)
            {
                return Err(InertialError::Source("inertial target order"));
            }
            reference.push(match target.placement {
                KinematicPlacement::Pinned { position_m } => position_m,
                KinematicPlacement::FreeReference { position_m } => {
                    free.push(i);
                    position_m
                }
            });
            source_normals.push(target.source_normal);
        }
        if free.is_empty()
            || free.len() * 3 > MAX_FREE_DOFS
            || reference != replay.current().geometry.envelope.middle()
        {
            return Err(InertialError::Invalid(
                "unsupported free dimension or source position",
            ));
        }
        let body = replay.current().body();
        let palette = &replay.current.palette;
        let body_faces = replay
            .proxy
            .source_sweep(
                &replay.template,
                body,
                body,
                Some(palette),
                palette,
                replay.layer.policy.air_m,
            )
            .map_err(|_| InertialError::Source("fixed source proxy"))?;
        let worn = replay.frozen.envelope.middle();
        let hessian = elastic_hessian(&pack(worn, &free), |q| {
            let p = unpack(worn, &free, q);
            Ok(pack(&shell.evaluate(&p)?.gradient_n, &free))
        })?;
        Ok(Self {
            replay,
            shell,
            map,
            free,
            reference,
            source_normals,
            body_faces,
            elastic_hessian: hessian,
        })
    }

    pub fn shell(&self) -> &PeriodicSourceShell {
        &self.shell
    }
    pub fn targets(&self) -> &KinematicTargetMap {
        &self.map
    }

    fn check_positions(&self, positions: &[DVec3]) -> Result<(), InertialError> {
        if positions.len() != self.reference.len() || positions.iter().any(|p| !p.is_finite()) {
            return Err(InertialError::Invalid("inertial positions"));
        }
        for (i, p) in positions.iter().enumerate() {
            if self.free.binary_search(&i).is_err() && *p != self.reference[i] {
                return Err(InertialError::Invalid("moved pin"));
            }
        }
        Ok(())
    }

    fn scene_faces(&self, start: &[DVec3], end: &[DVec3]) -> Result<Vec<Face>, InertialError> {
        self.check_positions(start)?;
        self.check_positions(end)?;
        let mut faces = self.body_faces.clone();
        let h = self.replay.current().geometry.envelope.offsets();
        let (hard_m, activation_m) = radii(h, h);
        for f in self.map.faces() {
            faces.push(Face {
                id: Id {
                    piece_id: self.replay.layer.piece_id,
                    primitive_id: f.stable_id,
                },
                physical_vertex_id: f.stable_vertices,
                surface: Surface::Cloth,
                start: f.dense_vertices.map(|v| start[v as usize]),
                end: f.dense_vertices.map(|v| end[v as usize]),
                hard_m,
                activation_m,
            });
        }
        Ok(faces)
    }

    fn certified_endpoint(
        &self,
        start: &Envelope,
        end: Vec<DVec3>,
    ) -> Result<(Envelope, Report, Report), InertialError> {
        let source = &self.replay.current().geometry.envelope;
        if start.faces() != source.faces()
            || start.rim() != source.rim()
            || start.shell_faces() != source.shell_faces()
            || !same_offsets(start.offsets(), source.offsets())
        {
            return Err(InertialError::Invalid("changed inertial envelope identity"));
        }
        let report = contact::certify_scene(&self.scene_faces(start.middle(), &end)?, true);
        if report.verdict != Verdict::CertifiedClear {
            return Err(InertialError::Sweep(report.verdict));
        }
        let candidate = start
            .deformed_against_body(end, self.replay.current().body())
            .map_err(InertialError::Endpoint)?;
        if candidate.rim() != start.rim()
            || candidate.faces() != start.faces()
            || !initial_resample::independent_static(&candidate, self.replay.current().body())
        {
            return Err(InertialError::Endpoint(
                "independent original body/nonincident cloth margin",
            ));
        }
        let shell_report = start
            .certify_linear_report(&candidate)
            .map_err(InertialError::EnvelopeSweep)?;
        Ok((candidate, report, shell_report))
    }

    /// A bounded, independently certified outward initial perturbation;
    /// not a solution profile. All free velocities start at zero.
    pub fn seed_outward(&self, amplitude_m: f64) -> Result<FixedBodyState<'_, 'r>, InertialError> {
        if !(0.00005..=0.00010).contains(&amplitude_m) {
            return Err(InertialError::Invalid("outward seed amplitude"));
        }
        let mut p = self.reference.clone();
        for &i in &self.free {
            p[i] += self.source_normals[i] * amplitude_m;
        }
        let (envelope, seed_sweep, seed_shell_sweep) =
            self.certified_endpoint(&self.replay.current().geometry.envelope, p)?;
        Ok(FixedBodyState {
            model: self,
            envelope,
            velocities_m_s: vec![DVec3::ZERO; self.reference.len()],
            elapsed_sec: 0.,
            mass_scale: None,
            seed_sweep,
            seed_shell_sweep,
        })
    }

    fn objective(
        &self,
        q: &[f64],
        predicted: &[f64],
        inertia: &[f64],
    ) -> Result<Objective, InertialError> {
        let energy = self
            .shell
            .evaluate(&unpack(&self.reference, &self.free, q))?;
        let mut gradient_n = pack(&energy.gradient_n, &self.free);
        let mut value_j = energy.energy.total_j();
        for (i, &x) in q.iter().enumerate() {
            let delta = x - predicted[i];
            value_j += 0.5 * inertia[i] * delta * delta;
            gradient_n[i] += inertia[i] * delta;
        }
        if !value_j.is_finite() || gradient_n.iter().any(|v| !v.is_finite()) {
            return Err(InertialError::Invalid("nonfinite inertial objective"));
        }
        Ok(Objective {
            value_j,
            gradient_n,
        })
    }
}

fn same_offsets(a: Offsets, b: Offsets) -> bool {
    a.material == b.material
        && [
            a.inner_m,
            a.outer_m,
            a.soft_inner_m,
            a.soft_outer_m,
            a.air_m,
        ]
        .map(f64::to_bits)
            == [
                b.inner_m,
                b.outer_m,
                b.soft_inner_m,
                b.soft_outer_m,
                b.air_m,
            ]
            .map(f64::to_bits)
}

fn pack(p: &[DVec3], free: &[usize]) -> Vec<f64> {
    free.iter().flat_map(|&i| p[i].to_array()).collect()
}
fn unpack(base: &[DVec3], free: &[usize], q: &[f64]) -> Vec<DVec3> {
    let mut p = base.to_vec();
    for (&i, v) in free.iter().zip(q.as_chunks::<3>().0) {
        p[i] = DVec3::new(v[0], v[1], v[2]);
    }
    p
}

impl FixedBodyState<'_, '_> {
    pub fn positions_m(&self) -> &[DVec3] {
        self.envelope.middle()
    }
    pub fn velocities_m_s(&self) -> &[DVec3] {
        &self.velocities_m_s
    }
    pub fn elapsed_sec(&self) -> f64 {
        self.elapsed_sec
    }
    pub fn seed_sweep(&self) -> &Report {
        &self.seed_sweep
    }
    pub fn seed_shell_sweep(&self) -> &Report {
        &self.seed_shell_sweep
    }

    /// Advance one accepted, endpoint-linear step inside the fixed 1/60 s
    /// experiment horizon, carrying accepted velocity. On refusal or numerical
    /// nonconvergence, positions, velocities and elapsed time stay put.
    pub fn advance(
        &mut self,
        dt: f64,
        max_iterations: usize,
    ) -> Result<InertialReceipt, InertialError> {
        self.advance_scaled(dt, max_iterations, 1.)
    }

    // Mass-scale variation is an explicit test sensitivity only; normal public
    // stepping uses the unmodified nominal physical masses from the A ledger.
    fn advance_scaled(
        &mut self,
        dt: f64,
        max_iterations: usize,
        mass_scale: f64,
    ) -> Result<InertialReceipt, InertialError> {
        let next_elapsed = self.elapsed_sec + dt;
        if !(0.0..=MAX_HORIZON_SEC).contains(&self.elapsed_sec)
            || !(MIN_DT_SEC..=MAX_HORIZON_SEC).contains(&dt)
            || next_elapsed > MAX_HORIZON_SEC
            || max_iterations == 0
            || max_iterations > MAX_ITERATIONS
            || !(1.0..=2.0).contains(&mass_scale)
            || self
                .mass_scale
                .is_some_and(|old| old.to_bits() != mass_scale.to_bits())
        {
            return Err(InertialError::Invalid("unsupported inertial step"));
        }
        let model = self.model;
        let start = self.positions_m();
        model.check_positions(start)?;
        if self.velocities_m_s.len() != start.len()
            || self.velocities_m_s.iter().enumerate().any(|(i, v)| {
                !v.is_finite() || (model.free.binary_search(&i).is_err() && *v != DVec3::ZERO)
            })
        {
            return Err(InertialError::Invalid("inertial velocity or pin mismatch"));
        }
        let masses = model.shell.node_masses();
        let coef: Vec<_> = model
            .free
            .iter()
            .flat_map(|&i| [masses[i].mass_kg * mass_scale / (dt * dt); 3])
            .collect();
        if coef.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Err(InertialError::Invalid("invalid inertial mass coefficient"));
        }
        let q0 = pack(start, &model.free);
        let velocity = pack(&self.velocities_m_s, &model.free);
        let predicted: Vec<_> = q0.iter().zip(velocity).map(|(x, v)| x + dt * v).collect();
        let objective_before_j = model.objective(&q0, &predicted, &coef)?.value_j;
        let elastic_before_j = model.shell.energy(start)?.total_j();
        let kinetic_before_j = model
            .free
            .iter()
            .map(|&i| {
                0.5 * masses[i].mass_kg * mass_scale * self.velocities_m_s[i].length_squared()
            })
            .sum::<f64>();
        let solution = minimize(q0, &model.elastic_hessian, &coef, max_iterations, |q| {
            model.objective(q, &predicted, &coef)
        })?;
        let end = unpack(&model.reference, &model.free, &solution.coordinates);
        model.check_positions(&end)?;
        let evaluated = model.shell.evaluate(&end)?;
        let velocities: Vec<_> = end.iter().zip(start).map(|(q, p)| (*q - *p) / dt).collect();
        let mut kinetic_after_j = 0.;
        let mut inertia = DVec3::ZERO;
        let mut reaction = DVec3::ZERO;
        let mut elastic_net = DVec3::ZERO;
        for (i, &g) in evaluated.gradient_n.iter().enumerate() {
            elastic_net += g;
            if model.free.binary_search(&i).is_ok() {
                let m = masses[i].mass_kg * mass_scale;
                kinetic_after_j += 0.5 * m * velocities[i].length_squared();
                inertia += m * (velocities[i] - self.velocities_m_s[i]) / dt;
            } else {
                reaction += g;
            }
        }
        let elastic_after_j = evaluated.energy.total_j();
        let residual = max_force(&solution.objective.gradient_n);
        let rms = (dot(
            &solution.objective.gradient_n,
            &solution.objective.gradient_n,
        ) / model.free.len() as f64)
            .sqrt();
        let force_balance = inertia - reaction;
        let max_displacement = end
            .iter()
            .zip(start)
            .map(|(a, b)| a.distance(*b))
            .fold(0., f64::max);
        if !kinetic_before_j.is_finite()
            || !kinetic_after_j.is_finite()
            || !residual.is_finite()
            || !force_balance.is_finite()
            || elastic_after_j + kinetic_after_j > elastic_before_j + kinetic_before_j
            || solution.objective.value_j > objective_before_j
            || residual > solution.tolerance_n
            || elastic_net.length() > 1e-8
            || force_balance.length()
                > model.free.len() as f64 * solution.tolerance_n + elastic_net.length() + 1e-12
            || max_displacement <= 1e-9
        {
            return Err(InertialError::EnergyOrForceBalance);
        }
        // Only the actual physical start→solution segment is a time step.
        let (envelope, swept, shell_swept) = model.certified_endpoint(&self.envelope, end)?;
        let h = model.replay.current().geometry.envelope.offsets();
        let (hard_radius_m, activation_radius_m) = radii(h, h);
        let receipt = InertialReceipt {
            source_identity: model.map.source_identity().clone(),
            source_region: model.map.region(),
            source_piece_id: model.replay.layer.piece_id,
            source_side: model.replay.layer.side,
            source_time_sec: model.replay.current().time_sec,
            thickness_material: h.material,
            hard_radius_m,
            activation_radius_m,
            nominal_mass_kg: model.shell.material_reference().nominal_mass_kg(),
            nominal_free_mass_kg: model.free.iter().map(|&i| masses[i].mass_kg).sum(),
            advanced_sec: dt,
            elapsed_sec: next_elapsed,
            nominal_mass_scale: mass_scale,
            elastic_before_j,
            elastic_after_j,
            kinetic_before_j,
            kinetic_after_j,
            objective_before_j,
            objective_after_j: solution.objective.value_j,
            max_initial_residual_n: solution.initial_residual_n,
            max_free_residual_n: residual,
            rms_free_residual_n: rms,
            residual_tolerance_n: solution.tolerance_n,
            net_elastic_gradient_n: elastic_net,
            net_inertial_force_n: inertia,
            pin_reaction_n: reaction,
            force_balance_n: force_balance,
            max_displacement_m: max_displacement,
            iterations: solution.iterations,
            line_trials: solution.line_trials,
            preconditioner_ridge_n_m: solution.preconditioner_ridge_n_m,
            swept,
            shell_swept,
        };
        self.envelope = envelope;
        self.velocities_m_s = velocities;
        self.elapsed_sec = next_elapsed;
        self.mass_scale = Some(mass_scale);
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests;
