//! Opt-in moving-source extension of the worn-incremental inertial proof.
//! A source proposal and its dynamic endpoint form one transaction.
use super::*;
use kinematic_targets::{KinematicRole, KinematicTargetFrame};

#[derive(Debug, PartialEq)]
pub enum MovingError {
    Invalid(&'static str),
    SourceTrial(String),
    SourceSweep(Verdict),
    SourceShellSweep(&'static str),
    SourceEndpoint(&'static str),
    Inertial(InertialError),
}

impl From<InertialError> for MovingError {
    fn from(error: InertialError) -> Self {
        Self::Inertial(error)
    }
}
impl From<ShellError> for MovingError {
    fn from(error: ShellError) -> Self {
        InertialError::from(error).into()
    }
}
impl From<PeriodicShellError> for MovingError {
    fn from(error: PeriodicShellError) -> Self {
        InertialError::from(error).into()
    }
}

/// Both the source-time frame and the independent dynamic positions/velocity
/// are owned here. No exposed mutable source or target state.
pub struct MovingBodyState {
    replay: FrozenRimReplay,
    shell: PeriodicSourceShell,
    map: KinematicTargetMap,
    free: Vec<usize>,
    elastic_hessian: Vec<Vec<f64>>,
    targets: KinematicTargetFrame,
    envelope: Envelope,
    velocities_m_s: Vec<DVec3>,
    accepted_pin_velocities_m_s: Vec<DVec3>,
    initial_source_time_sec: f32,
    elapsed_sec: f64,
    seed_sweep: Report,
    seed_shell_sweep: Report,
}

#[derive(Debug, PartialEq)]
pub struct MovingReceipt {
    pub source_identity: SourceIdentity,
    pub source_region: DynamicRegion,
    pub source_piece_id: u32,
    pub source_side: LegSide,
    pub source_start_time_sec: f32,
    pub source_end_time_sec: f32,
    pub initial_source_time_sec: f32,
    pub dt_sec: f64,
    pub dynamic_elapsed_sec: f64,
    pub thickness_material: Receipt,
    pub hard_radius_m: f64,
    pub activation_radius_m: f64,
    pub max_body_proxy_radius_with_air_m: f64,
    pub nominal_relaxed_scale_m: [f64; 2],
    pub nominal_density_kg_m2: f64,
    pub nominal_mass_kg: f64,
    pub nominal_free_mass_kg: f64,
    pub body_displacement_m: f64,
    pub pin_displacement_m: f64,
    pub free_displacement_m: f64,
    pub free_reference_gap_m: f64,
    pub elastic_before_j: f64,
    pub elastic_after_j: f64,
    pub kinetic_free_before_j: f64,
    pub kinetic_free_after_j: f64,
    pub kinetic_pin_before_j: f64,
    pub kinetic_pin_after_j: f64,
    /// Energy change of old free positions after imposing new pins, not
    /// physical work along a resolved trajectory.
    pub imposed_pin_energy_shift_j: f64,
    /// Endpoint prescribed reaction dot pin displacement, an explicitly
    /// discrete work estimate, not exact integrated actuator work.
    pub endpoint_pin_work_estimate_j: f64,
    /// Both objective values hold the new pins fixed.
    pub objective_before_j: f64,
    pub objective_after_j: f64,
    pub max_initial_residual_n: f64,
    pub max_free_residual_n: f64,
    pub independently_computed_residual_n: f64,
    pub residual_tolerance_n: f64,
    pub net_elastic_gradient_n: DVec3,
    pub net_free_inertial_force_n: DVec3,
    pub net_pin_inertial_force_n: DVec3,
    pub pin_elastic_gradient_n: DVec3,
    pub endpoint_pin_reaction_n: DVec3,
    pub force_balance_n: DVec3,
    pub iterations: usize,
    pub line_trials: usize,
    pub preconditioner_ridge_n_m: f64,
    pub source_swept: Report,
    pub source_shell_swept: Report,
    pub dynamic_swept: Report,
    pub dynamic_shell_swept: Report,
}

struct SourceTrial {
    start_sec: f32,
    frame: ReplayFrame,
    targets: KinematicTargetFrame,
    body_faces: Vec<Face>,
    swept: Report,
    shell_swept: Report,
}

fn target_positions(frame: &KinematicTargetFrame) -> Vec<DVec3> {
    frame
        .targets
        .iter()
        .map(|t| match t.placement {
            KinematicPlacement::Pinned { position_m }
            | KinematicPlacement::FreeReference { position_m } => position_m,
        })
        .collect()
}

fn check_positions(
    map: &KinematicTargetMap,
    frame: &KinematicTargetFrame,
    positions: &[DVec3],
) -> Result<(), MovingError> {
    if positions.len() != map.nodes().len()
        || positions.len() != frame.targets.len()
        || positions.iter().any(|p| !p.is_finite())
    {
        return Err(MovingError::Invalid(
            "moving inertial position count or values",
        ));
    }
    for (i, (node, target)) in map.nodes().iter().zip(&frame.targets).enumerate() {
        if target.dense_index as usize != i
            || node.dense_index as usize != i
            || node.stable_id != target.stable_id
        {
            return Err(MovingError::Invalid("moving target ordering"));
        }
        match (node.role, target.placement) {
            (KinematicRole::Free, KinematicPlacement::FreeReference { .. }) => {}
            (
                KinematicRole::PinnedRim | KinematicRole::PinnedOutsideRegion,
                KinematicPlacement::Pinned { position_m },
            ) if positions[i] == position_m => {}
            _ => return Err(MovingError::Invalid("moving pin position or role mismatch")),
        }
    }
    Ok(())
}

fn body_sweep(
    replay: &FrozenRimReplay,
    a: &ReplayFrame,
    b: &ReplayFrame,
) -> Result<Vec<Face>, MovingError> {
    let faces = replay
        .proxy
        .source_sweep(
            &replay.template,
            a.body(),
            b.body(),
            Some(&a.palette),
            &b.palette,
            replay.layer.policy.air_m,
        )
        .map_err(MovingError::SourceTrial)?;
    if faces.len() != replay.template.tri_count()
        || faces.iter().any(|f| f.surface != Surface::Body)
    {
        return Err(MovingError::Invalid("incomplete moving source scene"));
    }
    Ok(faces)
}

fn scene_faces(
    replay: &FrozenRimReplay,
    map: &KinematicTargetMap,
    body_faces: &[Face],
    start: &[DVec3],
    end: &[DVec3],
) -> Vec<Face> {
    let mut faces = body_faces.to_vec();
    let h = replay.frozen.envelope.offsets();
    let (hard_m, activation_m) = radii(h, h);
    for f in map.faces() {
        faces.push(Face {
            id: Id {
                piece_id: replay.layer.piece_id,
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
    faces
}

#[allow(clippy::too_many_arguments)]
fn certified_segment(
    replay: &FrozenRimReplay,
    map: &KinematicTargetMap,
    base: &Envelope,
    start_targets: &KinematicTargetFrame,
    end_targets: &KinematicTargetFrame,
    start: &[DVec3],
    end: Vec<DVec3>,
    end_body: &GeneratedMesh,
    body_faces: &[Face],
) -> Result<(Envelope, Report, Report), MovingError> {
    if base.middle() != start
        || base.faces() != replay.frozen.envelope.faces()
        || base.rim() != replay.frozen.envelope.rim()
        || base.shell_faces() != replay.frozen.envelope.shell_faces()
        || !same_offsets(base.offsets(), replay.frozen.envelope.offsets())
    {
        return Err(MovingError::Invalid("stale actual start envelope"));
    }
    check_positions(map, start_targets, start)?;
    check_positions(map, end_targets, &end)?;
    let report = contact::certify_scene(&scene_faces(replay, map, body_faces, start, &end), true);
    if report.verdict != Verdict::CertifiedClear {
        return Err(InertialError::Sweep(report.verdict).into());
    }
    // Actual deformed cloth normals, retaining original-body side and
    // explicit offset checks. Source normals are target/seed data only.
    let envelope = base
        .deformed_against_body(end, end_body)
        .map_err(InertialError::Endpoint)?;
    if envelope.rim() != base.rim()
        || envelope.faces() != base.faces()
        || !same_offsets(envelope.offsets(), replay.frozen.envelope.offsets())
        || !initial_resample::independent_static(&envelope, end_body)
    {
        return Err(InertialError::Endpoint(
            "moving independent original body/nonincident cloth margin",
        )
        .into());
    }
    let shell_report = base
        .certify_linear_report(&envelope)
        .map_err(InertialError::EnvelopeSweep)?;
    Ok((envelope, report, shell_report))
}

impl MovingBodyState {
    /// Start from an already accepted source motion frame with a bounded
    /// outward free-node seed and initially zero dynamic velocity.
    pub fn new(
        replay: FrozenRimReplay,
        material: ShellMaterial,
        seed_amplitude_m: f64,
    ) -> Result<Self, MovingError> {
        if replay.region != DynamicRegion::Ankle
            || !(0.25..=0.85).contains(&replay.current.time_sec)
            || !(0.00005..=0.00010).contains(&seed_amplitude_m)
        {
            return Err(MovingError::Invalid(
                "unsupported moving-body experiment seed",
            ));
        }
        let shell = PeriodicSourceShell::from_replay(&replay, material)?;
        let map = replay
            .kinematic_target_map()
            .map_err(InertialError::Source)?;
        let targets = map.targets(&replay).map_err(InertialError::Source)?;
        let ledger = shell.material_reference();
        if ledger.source_identity() != map.source_identity()
            || ledger.nodes().len() != map.nodes().len()
            || ledger.nodes().iter().zip(map.nodes()).any(|(a, b)| {
                a.stable_id != b.stable_id || !a.mass_kg.is_finite() || a.mass_kg <= 0.
            })
            || ledger.physical_faces().len() != map.faces().len()
            || ledger
                .physical_faces()
                .iter()
                .zip(map.faces())
                .any(|(a, b)| {
                    a.stable_id != b.stable_id
                        || a.dense_vertices != b.dense_vertices
                        || a.triangle.stable_vertices != b.stable_vertices
                })
        {
            return Err(InertialError::Source("moving material and target identity").into());
        }
        let free: Vec<_> = map
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(i, n)| (n.role == KinematicRole::Free).then_some(i))
            .collect();
        let reference = target_positions(&targets);
        if free.is_empty()
            || free.len() * 3 > MAX_FREE_DOFS
            || reference != replay.current.geometry.envelope.middle()
        {
            return Err(MovingError::Invalid(
                "unsupported moving free dimension or reference",
            ));
        }
        let worn = replay.frozen.envelope.middle();
        let hessian = elastic_hessian(&pack(worn, &free), |q| {
            Ok(pack(
                &shell.evaluate(&unpack(worn, &free, q))?.gradient_n,
                &free,
            ))
        })?;
        let mut p = reference.clone();
        for &i in &free {
            p[i] += targets.targets[i].source_normal * seed_amplitude_m;
        }
        let body_faces = body_sweep(&replay, &replay.current, &replay.current)?;
        let (envelope, seed_sweep, seed_shell_sweep) = certified_segment(
            &replay,
            &map,
            &replay.current.geometry.envelope,
            &targets,
            &targets,
            &reference,
            p,
            replay.current.body(),
            &body_faces,
        )?;
        let initial_source_time_sec = replay.current.time_sec;
        let velocities = vec![DVec3::ZERO; reference.len()];
        Ok(Self {
            replay,
            shell,
            map,
            free,
            elastic_hessian: hessian,
            targets,
            envelope,
            velocities_m_s: velocities.clone(),
            accepted_pin_velocities_m_s: velocities,
            initial_source_time_sec,
            elapsed_sec: 0.,
            seed_sweep,
            seed_shell_sweep,
        })
    }

    pub fn replay(&self) -> &FrozenRimReplay {
        &self.replay
    }
    pub fn shell(&self) -> &PeriodicSourceShell {
        &self.shell
    }
    pub fn targets(&self) -> &KinematicTargetFrame {
        &self.targets
    }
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

    fn validate_current(&self) -> Result<(), MovingError> {
        let fresh = self
            .map
            .targets(&self.replay)
            .map_err(InertialError::Source)?;
        let material = self
            .replay
            .nominal_material_reference()
            .map_err(InertialError::Source)?;
        if fresh != self.targets
            || &material != self.shell.material_reference()
            || !same_offsets(
                self.envelope.offsets(),
                self.replay.frozen.envelope.offsets(),
            )
            || self.envelope.rim() != self.map.rim()
            || self.envelope.faces() != self.replay.frozen.envelope.faces()
            || self.elapsed_sec
                != (f64::from(self.replay.current.time_sec)
                    - f64::from(self.initial_source_time_sec))
        {
            return Err(MovingError::Invalid(
                "stale moving source, material, topology or clock receipt",
            ));
        }
        check_positions(&self.map, &fresh, self.positions_m())?;
        if self.velocities_m_s.len() != self.positions_m().len()
            || self.accepted_pin_velocities_m_s.len() != self.positions_m().len()
            || self.velocities_m_s.iter().enumerate().any(|(i, v)| {
                !v.is_finite()
                    || (self.map.nodes()[i].role != KinematicRole::Free
                        && *v != self.accepted_pin_velocities_m_s[i])
            })
        {
            return Err(MovingError::Invalid(
                "moving velocity or accepted pin velocity mismatch",
            ));
        }
        Ok(())
    }

    fn prepare_source(&self, end_sec: f32) -> Result<SourceTrial, MovingError> {
        let frame = self
            .replay
            .trial(end_sec)
            .map_err(MovingError::SourceTrial)?;
        let body_faces = body_sweep(&self.replay, &self.replay.current, &frame)?;
        let swept = self.replay.certify(
            body_faces.clone(),
            &self.replay.current.geometry.envelope,
            &frame.geometry.envelope,
        );
        if swept.verdict != Verdict::CertifiedClear {
            return Err(MovingError::SourceSweep(swept.verdict));
        }
        if !initial_resample::independent_static(&frame.geometry.envelope, frame.body()) {
            return Err(MovingError::SourceEndpoint(
                "moving source independent endpoint margin",
            ));
        }
        // This opt-in source proposal also checks its actual represented
        // source inner/outer/cut walls. The earlier public replay contract
        // remains unchanged.
        let shell_swept = self
            .replay
            .current
            .geometry
            .envelope
            .certify_linear_report(&frame.geometry.envelope)
            .map_err(MovingError::SourceShellSweep)?;
        let targets = self
            .map
            .targets_for_frame(&self.replay, &frame)
            .map_err(InertialError::Source)?;
        if targets.time_sec.to_bits() != end_sec.to_bits()
            || targets.source_identity != self.targets.source_identity
        {
            return Err(MovingError::Invalid("stale adjacent source target"));
        }
        Ok(SourceTrial {
            start_sec: self.replay.current.time_sec,
            frame,
            targets,
            body_faces,
            swept,
            shell_swept,
        })
    }

    fn objective(
        &self,
        end_pin_reference: &[DVec3],
        q: &[f64],
        predicted: &[f64],
        inertia: &[f64],
    ) -> Result<Objective, InertialError> {
        let energy = self
            .shell
            .evaluate(&unpack(end_pin_reference, &self.free, q))?;
        let mut gradient_n = pack(&energy.gradient_n, &self.free);
        let mut value_j = energy.energy.total_j();
        for (i, &x) in q.iter().enumerate() {
            let delta = x - predicted[i];
            value_j += 0.5 * inertia[i] * delta * delta;
            gradient_n[i] += inertia[i] * delta;
        }
        if !value_j.is_finite() || gradient_n.iter().any(|v| !v.is_finite()) {
            return Err(InertialError::Invalid(
                "nonfinite moving inertial objective",
            ));
        }
        Ok(Objective {
            value_j,
            gradient_n,
        })
    }

    fn certified_dynamic(
        &self,
        trial: &SourceTrial,
        end: Vec<DVec3>,
    ) -> Result<(Envelope, Report, Report), MovingError> {
        if trial.start_sec.to_bits() != self.replay.current.time_sec.to_bits()
            || trial.frame.time_sec.to_bits() != trial.targets.time_sec.to_bits()
            || !(MIN_DT_SEC..=MAX_HORIZON_SEC)
                .contains(&(f64::from(trial.frame.time_sec) - f64::from(trial.start_sec)))
            || trial.swept.verdict != Verdict::CertifiedClear
            || trial.shell_swept.verdict != Verdict::CertifiedClear
        {
            return Err(MovingError::Invalid(
                "stale or uncertified moving source trial",
            ));
        }
        let attested = self
            .map
            .targets_for_frame(&self.replay, &trial.frame)
            .map_err(InertialError::Source)?;
        if attested != trial.targets {
            return Err(MovingError::Invalid("stale moving endpoint targets"));
        }
        let body_faces = body_sweep(&self.replay, &self.replay.current, &trial.frame)?;
        if body_faces.len() != trial.body_faces.len()
            || body_faces.iter().zip(&trial.body_faces).any(|(a, b)| {
                a.id != b.id
                    || a.surface != b.surface
                    || a.physical_vertex_id != b.physical_vertex_id
                    || a.start != b.start
                    || a.end != b.end
                    || a.hard_m.to_bits() != b.hard_m.to_bits()
                    || a.activation_m.to_bits() != b.activation_m.to_bits()
            })
        {
            return Err(MovingError::Invalid("stale moving body sweep"));
        }
        // Tie both stored source certificates to the exact current and
        // proposed source geometry before advancing the dynamic state.
        let fresh_source = self.replay.certify(
            body_faces.clone(),
            &self.replay.current.geometry.envelope,
            &trial.frame.geometry.envelope,
        );
        if fresh_source != trial.swept {
            return Err(MovingError::Invalid(
                "stale moving source mid-sweep receipt",
            ));
        }
        let fresh_shell = self
            .replay
            .current
            .geometry
            .envelope
            .certify_linear_report(&trial.frame.geometry.envelope)
            .map_err(MovingError::SourceShellSweep)?;
        if fresh_shell != trial.shell_swept {
            return Err(MovingError::Invalid("stale moving source shell receipt"));
        }
        certified_segment(
            &self.replay,
            &self.map,
            &self.envelope,
            &self.targets,
            &trial.targets,
            self.positions_m(),
            end,
            trial.frame.body(),
            &trial.body_faces,
        )
    }

    /// Exact synchronized endpoints; dt is their f64 difference, not a
    /// nominal f32 request or a separately advanced source simulation.
    pub fn advance(
        &mut self,
        expected_start_sec: f32,
        end_sec: f32,
        dt: f64,
        max_iterations: usize,
    ) -> Result<MovingReceipt, MovingError> {
        let next_elapsed = self.elapsed_sec + dt;
        if self.replay.current.time_sec.to_bits() != expected_start_sec.to_bits()
            || !(0.25..=0.85).contains(&end_sec)
            || !(MIN_DT_SEC..=MAX_HORIZON_SEC).contains(&dt)
            || dt != f64::from(end_sec) - f64::from(expected_start_sec)
            || next_elapsed > MAX_HORIZON_SEC
            || next_elapsed != f64::from(end_sec) - f64::from(self.initial_source_time_sec)
            || max_iterations == 0
            || max_iterations > MAX_ITERATIONS
        {
            return Err(MovingError::Invalid(
                "unsynchronized or unsupported moving step",
            ));
        }
        self.validate_current()?;
        let trial = self.prepare_source(end_sec)?;
        let end_reference = target_positions(&trial.targets);
        let start = self.positions_m();
        let masses = self.shell.node_masses();
        let coef: Vec<_> = self
            .free
            .iter()
            .flat_map(|&i| [masses[i].mass_kg / (dt * dt); 3])
            .collect();
        if coef.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Err(InertialError::Invalid("moving inertia coefficients").into());
        }
        let q0 = pack(start, &self.free);
        let velocity = pack(&self.velocities_m_s, &self.free);
        let predicted: Vec<_> = q0.iter().zip(velocity).map(|(x, v)| x + dt * v).collect();
        let elastic_before = self.shell.energy(start)?.total_j();
        let shifted_elastic = self
            .shell
            .energy(&unpack(&end_reference, &self.free, &q0))?
            .total_j();
        let objective_before = self
            .objective(&end_reference, &q0, &predicted, &coef)?
            .value_j;
        let solution = minimize(q0, &self.elastic_hessian, &coef, max_iterations, |q| {
            self.objective(&end_reference, q, &predicted, &coef)
        })?;
        let end = unpack(&end_reference, &self.free, &solution.coordinates);
        check_positions(&self.map, &trial.targets, &end)?;
        let evaluated = self.shell.evaluate(&end)?;
        let velocities: Vec<_> = end.iter().zip(start).map(|(q, p)| (*q - *p) / dt).collect();
        let mut k_free = [0.; 2];
        let mut k_pin = [0.; 2];
        let mut inertia_free = DVec3::ZERO;
        let mut inertia_pin = DVec3::ZERO;
        let mut elastic_net = DVec3::ZERO;
        let mut pin_gradient = DVec3::ZERO;
        let mut pin_reaction = DVec3::ZERO;
        let mut work = 0.;
        let mut independent_residual: f64 = 0.;
        let mut free_move: f64 = 0.;
        let mut pin_move: f64 = 0.;
        let mut reference_gap: f64 = 0.;
        let mut pin_velocities = vec![DVec3::ZERO; end.len()];
        for (i, &g) in evaluated.gradient_n.iter().enumerate() {
            let mass = masses[i].mass_kg;
            let va = self.velocities_m_s[i];
            let vb = velocities[i];
            let inertia = mass * (vb - va) / dt;
            let kinetic = [
                0.5 * mass * va.length_squared(),
                0.5 * mass * vb.length_squared(),
            ];
            elastic_net += g;
            if self.map.nodes()[i].role == KinematicRole::Free {
                k_free[0] += kinetic[0];
                k_free[1] += kinetic[1];
                inertia_free += inertia;
                independent_residual = independent_residual.max((inertia + g).length());
                free_move = free_move.max(start[i].distance(end[i]));
                reference_gap = reference_gap.max(end[i].distance(end_reference[i]));
            } else {
                k_pin[0] += kinetic[0];
                k_pin[1] += kinetic[1];
                inertia_pin += inertia;
                pin_gradient += g;
                let reaction = inertia + g;
                pin_reaction += reaction;
                work += reaction.dot(end[i] - start[i]);
                pin_move = pin_move.max(start[i].distance(end[i]));
                pin_velocities[i] = vb;
            }
        }
        let body_move = self
            .replay
            .current
            .body()
            .vertices
            .iter()
            .zip(&trial.frame.body().vertices)
            .map(|(a, b)| {
                Vec3::from(a.position)
                    .as_dvec3()
                    .distance(Vec3::from(b.position).as_dvec3())
            })
            .fold(0., f64::max);
        let residual = max_force(&solution.objective.gradient_n);
        let balance = inertia_free + inertia_pin - pin_reaction;
        if ![
            elastic_before,
            shifted_elastic,
            objective_before,
            evaluated.energy.total_j(),
            work,
            body_move,
            pin_move,
            free_move,
            reference_gap,
            residual,
            independent_residual,
        ]
        .iter()
        .chain(&k_free)
        .chain(&k_pin)
        .all(|v| v.is_finite())
            || !velocities.iter().all(|v| v.is_finite())
            || ![
                elastic_net,
                inertia_free,
                inertia_pin,
                pin_gradient,
                pin_reaction,
                balance,
            ]
            .iter()
            .all(|v| v.is_finite())
            || solution.objective.value_j > objective_before
            || residual > solution.tolerance_n
            || independent_residual > solution.tolerance_n
            || elastic_net.length() > 1e-8
            || balance.length()
                > self.free.len() as f64 * solution.tolerance_n + elastic_net.length() + 1e-12
            || body_move <= 1e-9
            || pin_move <= 1e-9
            || free_move <= 1e-9
            || reference_gap <= 1e-9
        {
            return Err(InertialError::EnergyOrForceBalance.into());
        }
        let (envelope, dynamic_swept, dynamic_shell_swept) = self.certified_dynamic(&trial, end)?;
        let h = self.replay.frozen.envelope.offsets();
        let (hard_radius_m, activation_radius_m) = radii(h, h);
        let receipt = MovingReceipt {
            source_identity: self.targets.source_identity.clone(),
            source_region: self.targets.region,
            source_piece_id: self.targets.piece_id,
            source_side: self.targets.side,
            source_start_time_sec: expected_start_sec,
            source_end_time_sec: end_sec,
            initial_source_time_sec: self.initial_source_time_sec,
            dt_sec: dt,
            dynamic_elapsed_sec: next_elapsed,
            thickness_material: h.material,
            hard_radius_m,
            activation_radius_m,
            max_body_proxy_radius_with_air_m: trial
                .body_faces
                .iter()
                .map(|f| f.hard_m)
                .fold(0., f64::max),
            nominal_relaxed_scale_m: self.shell.material_reference().relaxed_scale_m(),
            nominal_density_kg_m2: self
                .shell
                .material_reference()
                .estimated_areal_density_kg_m2(),
            nominal_mass_kg: self.shell.material_reference().nominal_mass_kg(),
            nominal_free_mass_kg: self.free.iter().map(|&i| masses[i].mass_kg).sum(),
            body_displacement_m: body_move,
            pin_displacement_m: pin_move,
            free_displacement_m: free_move,
            free_reference_gap_m: reference_gap,
            elastic_before_j: elastic_before,
            elastic_after_j: evaluated.energy.total_j(),
            kinetic_free_before_j: k_free[0],
            kinetic_free_after_j: k_free[1],
            kinetic_pin_before_j: k_pin[0],
            kinetic_pin_after_j: k_pin[1],
            imposed_pin_energy_shift_j: shifted_elastic - elastic_before,
            endpoint_pin_work_estimate_j: work,
            objective_before_j: objective_before,
            objective_after_j: solution.objective.value_j,
            max_initial_residual_n: solution.initial_residual_n,
            max_free_residual_n: residual,
            independently_computed_residual_n: independent_residual,
            residual_tolerance_n: solution.tolerance_n,
            net_elastic_gradient_n: elastic_net,
            net_free_inertial_force_n: inertia_free,
            net_pin_inertial_force_n: inertia_pin,
            pin_elastic_gradient_n: pin_gradient,
            endpoint_pin_reaction_n: pin_reaction,
            force_balance_n: balance,
            iterations: solution.iterations,
            line_trials: solution.line_trials,
            preconditioner_ridge_n_m: solution.preconditioner_ridge_n_m,
            source_swept: trial.swept,
            source_shell_swept: trial.shell_swept,
            dynamic_swept,
            dynamic_shell_swept,
        };
        // All fallible checks finished. Commit both clocks and both physical
        // and source states together; no shortened or kinematic fallback.
        self.replay.current = trial.frame;
        self.targets = trial.targets;
        self.envelope = envelope;
        self.velocities_m_s = velocities;
        self.accepted_pin_velocities_m_s = pin_velocities;
        self.elapsed_sec = next_elapsed;
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests;
