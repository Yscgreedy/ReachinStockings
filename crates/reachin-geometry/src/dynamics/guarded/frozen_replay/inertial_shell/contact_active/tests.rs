use super::*;
use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, thickness::ThicknessProfile};

fn fixture() -> FrozenRimReplay {
    let mut r = Recipe::default();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleAthletic;
    r.silhouette.cut_type = CutType::KneeHigh;
    r.silhouette.open_toe = true;
    r.silhouette.s_start = 0.065;
    r.silhouette.s_end = 0.48;
    r.silhouette.thigh_squish = 0.;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    let layer = Layer {
        piece_id: 1,
        side: LegSide::Left,
        session: Session::new(ThicknessProfile::coupons(false)[0].clone(), [1.; 2]).unwrap(),
        policy: Policy {
            inner_fraction: 0.5,
            buffer_m: 0.0001,
            air_m: 0.00001,
        },
        stand_off_m: 0.0002,
    };
    FrozenRimReplay::new(&r, layer, DynamicRegion::Ankle, 0.003, &[]).unwrap()
}
fn material() -> ShellMaterial {
    ShellMaterial::new(
        [[44., 4., 1.5], [4., 67., -3.], [1.5, -3., 22.]],
        [
            [1e-5, 2e-6, 1e-6],
            [2e-6, 4e-5, -1.5e-6],
            [1e-6, -1.5e-6, 8e-6],
        ],
    )
    .unwrap()
}
fn l2(a: &[DVec3], b: &[DVec3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.distance_squared(*b))
        .sum::<f64>()
        .sqrt()
}
fn set_velocity(s: &mut FixedBodyState<'_, '_>, speed: f64) {
    for &i in &s.model.free {
        s.velocities_m_s[i] = -s.model.source_normals[i] * speed;
    }
}

fn independent_scene(m: &FixedBodyShell<'_>, a: &[DVec3], b: &[DVec3]) -> Vec<Face> {
    let r = m.replay;
    let mut faces = r
        .proxy
        .source_sweep(
            &r.template,
            r.current().body(),
            r.current().body(),
            Some(&r.current.palette),
            &r.current.palette,
            r.layer.policy.air_m,
        )
        .unwrap();
    let h = r.current.geometry.envelope.offsets();
    let (hard_m, activation_m) = (h.inner_m.max(h.outer_m), h.soft_inner_m.max(h.soft_outer_m));
    for (f, dense) in r.frozen.faces.iter().zip(r.frozen.envelope.faces()) {
        faces.push(Face {
            id: Id {
                piece_id: r.layer.piece_id,
                primitive_id: f.stable_id,
            },
            surface: Surface::Cloth,
            physical_vertex_id: f.stable_vertices,
            start: dense.map(|i| a[i as usize]),
            end: dense.map(|i| b[i as usize]),
            hard_m,
            activation_m,
        });
    }
    faces
}

fn independent_shell(a: &[DVec3], b: &[DVec3], topology: &[[u32; 3]]) -> Report {
    assert_eq!(a.len(), b.len());
    let faces: Vec<_> = topology
        .iter()
        .enumerate()
        .map(|(i, &ids)| Face {
            id: Id {
                piece_id: 1,
                primitive_id: i as u32,
            },
            surface: Surface::Cloth,
            physical_vertex_id: ids,
            start: ids.map(|v| a[v as usize]),
            end: ids.map(|v| b[v as usize]),
            hard_m: 0.,
            activation_m: 0.,
        })
        .collect();
    contact::certify(&faces)
}

fn independent_normals(m: &FixedBodyShell<'_>, positions: &[DVec3], skin: &[DVec3]) {
    assert_eq!(skin.len(), 2 * positions.len());
    let mut normals = vec![DVec3::ZERO; positions.len()];
    for &f in m.replay.frozen.envelope.faces() {
        let [a, b, c] = f.map(|i| positions[i as usize]);
        let area = (b - a).cross(c - a);
        for i in f {
            normals[i as usize] += area;
        }
    }
    let h = m.replay.current.geometry.envelope.offsets();
    for (i, n) in normals.into_iter().enumerate() {
        let n = n.normalize();
        assert!(skin[i].distance(positions[i] - n * h.inner_m) < 1e-13);
        assert!(skin[positions.len() + i].distance(positions[i] + n * h.outer_m) < 1e-13);
    }
}

fn independent_objective_fd(
    s: &ContactActiveState<'_, '_>,
    positions: &[DVec3],
    velocity: &[DVec3],
    dt: f64,
    kappa: f64,
) {
    let m = s.state.model;
    let q = pack(positions, &m.free);
    let predicted: Vec<_> = q
        .iter()
        .zip(pack(velocity, &m.free))
        .map(|(x, v)| x + dt * v)
        .collect();
    let c: Vec<_> = m
        .free
        .iter()
        .flat_map(|&i| [m.shell.node_masses()[i].mass_kg / (dt * dt); 3])
        .collect();
    let e = s.endpoint(positions, kappa).unwrap();
    let f = s.dense_contact_forces(positions, &e).unwrap();
    let mut direction = pack(&f, &m.free);
    let norm = dot(&direction, &direction).sqrt();
    assert!(norm.is_finite() && norm > 0.);
    for x in &mut direction {
        *x /= norm;
    }
    let analytic = dot(
        &s.objective(&q, &predicted, &c, kappa).unwrap().gradient_n,
        &direction,
    );
    let scalar = |q: &[f64]| {
        let p = unpack(&m.reference, &m.free, q);
        let e = s
            .state
            .envelope
            .deformed_against_body(p.clone(), m.replay.current.body())
            .unwrap();
        let (_, mid, skin) = m.certified_endpoint(&e, p.clone()).unwrap();
        assert_eq!(mid.verdict, Verdict::CertifiedClear);
        assert_eq!(skin.verdict, Verdict::CertifiedClear);
        let b = barrier::evaluate(&independent_scene(m, &p, &p), &s.roles, kappa)
            .unwrap()
            .forces
            .unwrap()
            .energy_j;
        m.shell.energy(&p).unwrap().total_j()
            + b
            + q.iter()
                .zip(&predicted)
                .zip(&c)
                .map(|((&x, &y), &w)| 0.5 * w * (x - y).powi(2))
                .sum::<f64>()
    };
    for h in [1e-8, 5e-9] {
        let a: Vec<_> = q.iter().zip(&direction).map(|(x, d)| x + h * d).collect();
        let b: Vec<_> = q.iter().zip(&direction).map(|(x, d)| x - h * d).collect();
        let fd = (scalar(&a) - scalar(&b)) / (2. * h);
        let err = (fd - analytic).abs();
        eprintln!(
            "C3B_OBJECTIVE_FD h={h:e} analytic_n={analytic:e} fd_n={fd:e} err_n={err:e} contact_component_n={:e}",
            -norm
        );
        assert!(err <= 1e-8_f64.max(analytic.abs() * 1e-5));
    }
}

fn audit_step(
    s: &ContactActiveState<'_, '_>,
    start: &[DVec3],
    start_shell: &[DVec3],
    old_velocity: &[DVec3],
    r: &ContactActiveReceipt,
) {
    let m = s.state.model;
    let end = s.positions_m();
    let dt = r.advanced_sec;
    let k = r.kappa_n_m;
    assert_eq!(r.source_identity, *m.map.source_identity());
    assert_eq!(r.source_region, m.map.region());
    assert_eq!(r.source_piece_id, m.replay.layer.piece_id);
    assert_eq!(r.source_side, m.replay.layer.side);
    assert_eq!(r.source_time_sec, 0.);
    assert_eq!(
        r.nominal_free_mass_kg,
        m.free
            .iter()
            .map(|&i| m.shell.node_masses()[i].mass_kg)
            .sum::<f64>()
    );
    assert_eq!(
        r.nominal_mass_kg,
        m.shell.material_reference().nominal_mass_kg()
    );
    assert_eq!(
        r.before.forces,
        barrier::evaluate(&independent_scene(m, start, start), &s.roles, k)
            .unwrap()
            .forces
            .unwrap()
    );
    assert_eq!(
        r.after.forces,
        barrier::evaluate(&independent_scene(m, end, end), &s.roles, k)
            .unwrap()
            .forces
            .unwrap()
    );
    let shell_topology = s.state.envelope.shell_faces();
    assert_eq!(r.before.shell_faces, shell_topology);
    assert_eq!(r.after.shell_faces, shell_topology);
    assert_eq!(r.before.shell_positions_m, start_shell);
    assert_eq!(
        r.after.shell_positions_m,
        [s.state.envelope.inner(), s.state.envelope.outer()].concat()
    );
    assert_eq!(
        shell_topology.len(),
        2 * (s.state.envelope.faces().len() + s.state.envelope.rim().len())
    );
    independent_normals(m, start, &r.before.shell_positions_m);
    independent_normals(m, end, &r.after.shell_positions_m);
    for endpoint in [&r.before, &r.after] {
        let static_shell = independent_shell(
            &endpoint.shell_positions_m,
            &endpoint.shell_positions_m,
            shell_topology,
        );
        assert_eq!(static_shell.verdict, Verdict::CertifiedClear);
        assert_eq!(
            static_shell.candidates.len(),
            endpoint.static_shell_candidates
        );
        assert_eq!(
            static_shell.certificates,
            endpoint.static_shell_certificates
        );
    }
    let mut from = start;
    let mut from_shell = start_shell;
    for iter in &r.accepted_iterates {
        assert_eq!(from, iter.from_m);
        assert_eq!(from_shell, iter.from_shell_m);
        let report = contact::certify_scene(&independent_scene(m, &iter.from_m, &iter.to_m), true);
        assert_eq!(report.verdict, Verdict::CertifiedClear);
        assert_eq!(report.candidates.len(), iter.candidates);
        assert_eq!(report.certificates, iter.certificates);
        let shell = independent_shell(&iter.from_shell_m, &iter.to_shell_m, shell_topology);
        assert_eq!(shell.verdict, Verdict::CertifiedClear);
        assert_eq!(shell.candidates.len(), iter.shell_candidates);
        assert_eq!(shell.certificates, iter.shell_certificates);
        independent_normals(m, &iter.from_m, &iter.from_shell_m);
        independent_normals(m, &iter.to_m, &iter.to_shell_m);
        let envelope = s
            .state
            .envelope
            .deformed_against_body(iter.to_m.clone(), m.replay.current.body())
            .unwrap();
        assert_eq!(
            iter.to_shell_m,
            [envelope.inner(), envelope.outer()].concat()
        );
        assert!(initial_resample::independent_static(
            &envelope,
            m.replay.current.body()
        ));
        from = &iter.to_m;
        from_shell = &iter.to_shell_m;
    }
    assert_eq!(from, end);
    assert_eq!(from_shell, r.after.shell_positions_m);
    assert_eq!(r.accepted_iterates.len(), r.iterations);
    assert!(r.iterations > 0 && r.objective_evaluations >= r.iterations + 1);
    let exact = contact::certify_scene(&independent_scene(m, start, end), true);
    assert_eq!(exact.verdict, Verdict::CertifiedClear);
    assert_eq!(exact, r.swept);
    let exact_shell = independent_shell(start_shell, &r.after.shell_positions_m, shell_topology);
    assert_eq!(exact_shell.verdict, Verdict::CertifiedClear);
    assert_eq!(exact_shell, r.shell_swept);
    assert!(initial_resample::independent_static(
        &s.state.envelope,
        m.replay.current.body()
    ));
    eprintln!(
        "C3B_EXPLICIT_SHELL dt={dt:e} k={k} faces={} cut_walls={} static_before/after_certs={}/{} actual_candidates/certs={}/{} all_iterate_shell_segments={}",
        shell_topology.len(),
        2 * s.state.envelope.rim().len(),
        r.before.static_shell_certificates,
        r.after.static_shell_certificates,
        r.shell_swept.candidates.len(),
        r.shell_swept.certificates,
        r.accepted_iterates.len()
    );
    let g = m.shell.evaluate(end).unwrap();
    let f = s.dense_contact_forces(end, &r.after).unwrap();
    let mut max = 0_f64;
    let mut inertia = DVec3::ZERO;
    let mut pin = DVec3::ZERO;
    for (i, (&x, &grad)) in end.iter().zip(&g.gradient_n).enumerate() {
        if m.free.binary_search(&i).is_ok() {
            let v = (x - start[i]) / dt;
            assert_eq!(v, s.velocities_m_s()[i]);
            let a = m.shell.node_masses()[i].mass_kg * (v - old_velocity[i]) / dt;
            max = max.max((a + grad - f[i]).length());
            inertia += a;
        } else {
            assert_eq!(x, m.reference[i]);
            assert_eq!(s.velocities_m_s()[i], DVec3::ZERO);
            pin += grad - f[i];
        }
    }
    assert!(max <= r.residual_tolerance_n);
    assert_eq!(inertia, r.net_inertial_force_n);
    assert_eq!(pin, r.pin_holding_reaction_n);
    assert_eq!(-r.after.forces.body_n, r.body_proxy_holding_reaction_n);
    assert_eq!(
        inertia - pin - r.body_proxy_holding_reaction_n,
        r.force_balance_n
    );
    assert!(
        r.after.forces.net_force_n.length() < 1e-10
            && r.after.forces.net_torque_about_origin_nm.length() < 1e-10
    );
    assert!(
        r.elastic_after_j + r.kinetic_after_j + r.after.forces.energy_j
            <= r.elastic_before_j + r.kinetic_before_j + r.before.forces.energy_j
    );
    assert!(
        r.objective_after_j <= r.objective_before_j
            && r.max_free_residual_n <= r.residual_tolerance_n
    );
    assert_eq!(r.elapsed_sec, s.elapsed_sec());
    assert_eq!(r.advanced_sec, dt);
    eprintln!(
        "C3B_CONTACT_BALANCE k={k} dt={dt:e} before_net_n={:e} after_net_n={:e} before_torque_nm={:e} after_torque_nm={:e} observed_min_candidate_gap_m={:e}",
        r.before.forces.net_force_n.length(),
        r.after.forces.net_force_n.length(),
        r.before.forces.net_torque_about_origin_nm.length(),
        r.after.forces.net_torque_about_origin_nm.length(),
        r.after.min_candidate_gap_m
    );
    eprintln!(
        "C3B_STEP k={k} dt={dt:e} before_pairs/free={}/{} after_pairs/free={}/{} free_force_before/after_n={:e}/{:e} contact_E_before/after_j={:e}/{:e} objective_before/after_j={:e}/{:e} elastic_before/after_j={:e}/{:e} kinetic_before/after_j={:e}/{:e} residual_n={:e} independent_residual_n={max:e} limit_n={:e} balance_n={:e} pin_holding_n={:?} body_holding_n={:?} iterations={} line_trials={} eval={} objective_refusals={} sweep_refusals={} actual_candidates/certs={}/{}",
        r.before.active_pairs,
        r.before.active_free_pairs,
        r.after.active_pairs,
        r.after.active_free_pairs,
        r.before.free_force_l2_n,
        r.after.free_force_l2_n,
        r.before.forces.energy_j,
        r.after.forces.energy_j,
        r.objective_before_j,
        r.objective_after_j,
        r.elastic_before_j,
        r.elastic_after_j,
        r.kinetic_before_j,
        r.kinetic_after_j,
        r.max_free_residual_n,
        r.residual_tolerance_n,
        r.force_balance_n.length(),
        r.pin_holding_reaction_n,
        r.body_proxy_holding_reaction_n,
        r.iterations,
        r.line_trials,
        r.objective_evaluations,
        r.objective_refusals,
        r.iterate_sweep_refusals,
        r.swept.candidates.len(),
        r.swept.certificates
    );
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    middle: Vec<DVec3>,
    inner: Vec<DVec3>,
    outer: Vec<DVec3>,
    faces: Vec<[u32; 3]>,
    shell_faces: Vec<[u32; 3]>,
    body_gap: Option<[f64; 2]>,
    offsets_bits: [u64; 5],
    rim: Vec<[u32; 2]>,
    vel: Vec<DVec3>,
    elapsed: f64,
    mass_scale: Option<f64>,
    source: SourceIdentity,
    material: Receipt,
    mode: ContactMode,
    initial_inward_speed_m_s: f64,
    roles: BTreeMap<VertexId, VertexRole>,
}
fn snapshot(s: &ContactActiveState<'_, '_>) -> Snapshot {
    let e = &s.state.envelope;
    let h = e.offsets();
    Snapshot {
        middle: e.middle().to_vec(),
        inner: e.inner().to_vec(),
        outer: e.outer().to_vec(),
        faces: e.faces().to_vec(),
        shell_faces: e.shell_faces().to_vec(),
        body_gap: e.body_gap_m(),
        offsets_bits: [
            h.inner_m,
            h.outer_m,
            h.soft_inner_m,
            h.soft_outer_m,
            h.air_m,
        ]
        .map(f64::to_bits),
        rim: e.rim().to_vec(),
        vel: s.velocities_m_s().to_vec(),
        elapsed: s.elapsed_sec(),
        mass_scale: s.state.mass_scale,
        source: s.state.model.map.source_identity().clone(),
        material: e.offsets().material,
        mode: s.mode,
        initial_inward_speed_m_s: s.initial_inward_speed_m_s,
        roles: s.roles.clone(),
    }
}

#[test]
fn guarded_optimizer_rejects_then_retries_from_same_iterate() {
    let matrix = vec![vec![1., 0., 0.], vec![0., 1., 0.], vec![0., 0., 1.]];
    let inertia = [1.; 3];
    let start = vec![1., 0., 0.];
    let eval = |q: &[f64]| {
        Ok(Objective {
            value_j: 0.5 * dot(q, q),
            gradient_n: q.to_vec(),
        })
    };
    let mut calls = Vec::new();
    let mut accepted = Vec::new();
    let solved = minimize_guarded(start.clone(), &matrix, &inertia, 20, eval, |a, b| {
        calls.push((a.to_vec(), b.to_vec()));
        if calls.len() == 1 {
            return Err(InertialError::Contact("deliberate inadmissible trial"));
        }
        accepted.push((a.to_vec(), b.to_vec()));
        Ok(())
    })
    .unwrap();
    assert_eq!(calls[0].0, start);
    assert_eq!(calls[1].0, start);
    assert_ne!(calls[0].1, calls[1].1);
    assert_eq!(accepted.len(), solved.iterations);
    for p in accepted.windows(2) {
        assert_eq!(p[0].1, p[1].0);
    }
    assert_eq!(accepted.last().unwrap().1, solved.coordinates);
    let none = minimize_guarded(start, &matrix, &inertia, 20, eval, |_, _| {
        Err(InertialError::Contact("all trial segments refused"))
    });
    assert!(matches!(
        none,
        Err(InertialError::NonConverged("Armijo descent"))
    ));
}

#[test]
fn contact_step_hard_trial_and_nonconvergence_are_atomic() {
    let replay = fixture();
    let m = FixedBodyShell::new(&replay, material()).unwrap();
    let mut s = m
        .seed_contact_inward(ContactMode::Nominal { kappa_n_m: 20. })
        .unwrap();
    let before = snapshot(&s);
    for (dt, iters) in [(f64::NAN, 200), (0., 200), (1. / 60., 0), (1. / 60., 1)] {
        assert!(s.advance(dt, iters).is_err());
        assert_eq!(snapshot(&s), before);
    }
    let p = s.positions_m().to_vec();
    let pair = barrier::evaluate(&independent_scene(&m, &p, &p), &s.roles, 20.)
        .unwrap()
        .pairs
        .into_iter()
        .find(|p| {
            p.status == PairStatus::Active
                && p.ids[0].piece_id == 0
                && p.witness.is_some_and(|w| {
                    w.b.corners
                        .iter()
                        .zip(w.b.weights)
                        .any(|(id, w)| w > 0. && s.roles[id] == VertexRole::FreeCloth)
                })
        })
        .unwrap();
    let w = pair.witness.unwrap();
    let sum =
        w.b.corners
            .iter()
            .zip(w.b.weights)
            .filter(|(id, _)| s.roles[id] == VertexRole::FreeCloth)
            .map(|(_, w)| w)
            .sum::<f64>();
    let shift = -w.normal_a_to_b.unwrap() * (w.distance_m - pair.hard_m + 2e-7) / sum;
    let mut bad = p.clone();
    for (id, w) in w.b.corners.into_iter().zip(w.b.weights) {
        if w > 0. && s.roles[&id] == VertexRole::FreeCloth {
            let i = m
                .map
                .nodes()
                .iter()
                .find(|n| n.stable_id == id.vertex_id)
                .unwrap()
                .dense_index as usize;
            bad[i] += shift;
        }
    }
    let q0 = pack(&p, &m.free);
    let q = pack(&bad, &m.free);
    let coef: Vec<_> = m
        .free
        .iter()
        .flat_map(|&i| [m.shell.node_masses()[i].mass_kg * 3600.; 3])
        .collect();
    assert!(s.objective(&q, &q0, &coef, 20.).is_err());
    assert!(s.certify_iterate_from(&s.state.envelope, &q0, &q).is_err());
    let mut stale = q0.clone();
    stale[0] += 1e-8;
    assert!(matches!(
        s.certify_iterate_from(&s.state.envelope, &stale, &q0),
        Err(InertialError::Invalid(
            "stale accepted numerical contact envelope"
        ))
    ));
    let rejected = contact::certify_scene(&independent_scene(&m, &p, &bad), true);
    assert_ne!(rejected.verdict, Verdict::CertifiedClear);
    assert_eq!(snapshot(&s), before);
    let e = barrier::evaluate(&independent_scene(&m, &bad, &bad), &s.roles, 20.).unwrap();
    assert!(e.forces.is_none());
    assert_eq!(
        e.pairs.iter().find(|p| p.ids == pair.ids).unwrap().status,
        PairStatus::HardViolation
    );
    eprintln!(
        "C3B_HARD_TRIAL ids={:?} actual_sweep={:?} unchanged=true",
        pair.ids, rejected.verdict
    );
    // Invalid injected velocity/pin controls exercise the step entry and
    // compare the exact malicious pre-state as well as the valid original.
    let pin = (0..p.len())
        .find(|i| m.free.binary_search(i).is_err())
        .unwrap();
    s.state.velocities_m_s[pin] = DVec3::X;
    let bad_pin = snapshot(&s);
    assert!(s.advance(1. / 60., 200).is_err());
    assert_eq!(snapshot(&s), bad_pin);
    s.state.velocities_m_s[pin] = DVec3::ZERO;
    assert_eq!(snapshot(&s), before);
}

#[test]
fn disabled_original_c2_bit_identity() {
    let replay = fixture();
    let m = FixedBodyShell::new(&replay, material()).unwrap();
    let dt = 1. / 960.;
    let speed = 0.05;
    let mut original = seed_inner(&m).unwrap();
    set_velocity(&mut original, speed);
    let mut disabled = m
        .seed_contact_inward_with_speed(ContactMode::Disabled, speed)
        .unwrap();
    assert_eq!(original.positions_m(), disabled.positions_m());
    assert_eq!(original.velocities_m_s(), disabled.velocities_m_s());
    assert_eq!(original.seed_sweep(), disabled.seed_sweep());
    assert_eq!(original.seed_shell_sweep(), disabled.seed_shell_sweep());
    let before = snapshot(&disabled);
    assert!(disabled.advance(1. / 15360., 32).is_err());
    assert_eq!(snapshot(&disabled), before);
    let legacy = original.advance(dt, 32).unwrap();
    let off = disabled.advance(dt, 32).unwrap();
    assert_eq!(off, ContactStepReceipt::Disabled(legacy));
    assert_eq!(original.positions_m(), disabled.positions_m());
    assert_eq!(original.velocities_m_s(), disabled.velocities_m_s());
    assert_eq!(original.envelope.inner(), disabled.state.envelope.inner());
    assert_eq!(original.envelope.outer(), disabled.state.envelope.outer());
    assert_eq!(
        original.envelope.shell_faces(),
        disabled.state.envelope.shell_faces()
    );
    eprintln!(
        "C3B_DISABLED_BIT_IDENTITY dt={dt:e} speed={speed:e} positions_velocity_receipt_exact=true original_fine_dt_refuses=true"
    );
}

/// Same fine-dt C2 inertia+shell objective without contact, with the same
/// independent gates as the active trial. This is an experimental numerical
/// comparison, NOT an invocation of the public C2 step outside its dt support.
fn fine_no_contact_control(
    s: &ContactActiveState<'_, '_>,
    dt: f64,
) -> Result<Vec<DVec3>, InertialError> {
    let m = s.state.model;
    let start = s.positions_m();
    let q0 = pack(start, &m.free);
    let pred: Vec<_> = q0
        .iter()
        .zip(pack(s.velocities_m_s(), &m.free))
        .map(|(x, v)| x + dt * v)
        .collect();
    let coef: Vec<_> = m
        .free
        .iter()
        .flat_map(|&i| [m.shell.node_masses()[i].mass_kg / (dt * dt); 3])
        .collect();
    let mut numerical_base: Option<Envelope> = None;
    let solved = minimize_guarded(
        q0,
        &m.elastic_hessian,
        &coef,
        16,
        |q| {
            let p = unpack(&m.reference, &m.free, q);
            let endpoint = s
                .state
                .envelope
                .deformed_against_body(p.clone(), m.replay.current.body())
                .map_err(InertialError::Endpoint)?;
            m.certified_endpoint(&endpoint, p)?;
            m.objective(q, &pred, &coef)
        },
        |a, b| {
            let (candidate, _) =
                s.certify_iterate_from(numerical_base.as_ref().unwrap_or(&s.state.envelope), a, b)?;
            numerical_base = Some(candidate);
            Ok(())
        },
    )?;
    let end = unpack(&m.reference, &m.free, &solved.coordinates);
    let (envelope, r, shell) = m.certified_endpoint(&s.state.envelope, end.clone())?;
    assert_eq!(r.verdict, Verdict::CertifiedClear);
    assert_eq!(shell.verdict, Verdict::CertifiedClear);
    let numerical = numerical_base.unwrap();
    assert_eq!(envelope.inner(), numerical.inner());
    assert_eq!(envelope.outer(), numerical.outer());
    let residual = max_force(&solved.objective.gradient_n);
    assert!(residual <= solved.tolerance_n);
    let energy_before = m.shell.energy(start)?.total_j()
        + m.free
            .iter()
            .map(|&i| {
                0.5 * m.shell.node_masses()[i].mass_kg * s.velocities_m_s()[i].length_squared()
            })
            .sum::<f64>();
    let energy_after = m.shell.energy(&end)?.total_j()
        + m.free
            .iter()
            .map(|&i| {
                0.5 * m.shell.node_masses()[i].mass_kg * ((end[i] - start[i]) / dt).length_squared()
            })
            .sum::<f64>();
    assert!(energy_after <= energy_before);
    eprintln!(
        "C3B_FINE_OFF_CONTROL dt={dt:e} residual_n={residual:e} energy_before/after_j={energy_before:e}/{energy_after:e} candidates/certs={}/{} shell_candidates/certs={}/{}",
        r.candidates.len(),
        r.certificates,
        shell.candidates.len(),
        shell.certificates
    );
    Ok(end)
}

#[test]
fn finer_fixed_budget_actual_contact_response() {
    let replay = fixture();
    let m = FixedBodyShell::new(&replay, material()).unwrap();
    // All six predeclared combinations are attempted; no stiffness tuning,
    // no contact threshold relaxation, no claimed temporal convergence.
    let results: Vec<(bool, bool, bool)> = std::thread::scope(|scope| {
        let handles: Vec<_> = [1. / 15360., 1. / 7680., 1. / 3840.]
            .into_iter()
            .map(|dt| {
                let m = &m;
                scope.spawn(move || {
                    let neutral = m
                        .seed_contact_inward(ContactMode::Nominal { kappa_n_m: 20. })
                        .unwrap();
                    let off = fine_no_contact_control(&neutral, dt);
                    eprintln!(
                        "C3B_FINE_OFF dt={dt:e} result={:?}",
                        off.as_ref().map(|p| l2(neutral.positions_m(), p))
                    );
                    let mut endpoints = Vec::new();
                    let mut exact_repeat = false;
                    for k in [20., 40.] {
                        let mut s = m
                            .seed_contact_inward(ContactMode::Nominal { kappa_n_m: k })
                            .unwrap();
                        let start = s.positions_m().to_vec();
                        let start_shell = [s.state.envelope.inner(), s.state.envelope.outer()].concat();
                        let source = &m.replay.current.geometry.envelope;
                        let source_shell = [source.inner(), source.outer()].concat();
                        let seed_shell = independent_shell(&source_shell, &start_shell, source.shell_faces());
                        assert_eq!(&seed_shell, s.seed_shell_sweep());
                        assert_eq!(seed_shell.verdict, Verdict::CertifiedClear);
                        eprintln!(
                            "C3B_SEED_SHELL dt={dt:e} k={k} candidates/certs={}/{}",
                            seed_shell.candidates.len(),
                            seed_shell.certificates
                        );
                        let velocity = s.velocities_m_s().to_vec();
                        let before = snapshot(&s);
                        eprintln!("C3B_FINE_BEGIN dt={dt:e} k={k} budget=16 speed=0");
                        if dt == 1. / 15360. {
                            independent_objective_fd(&s, &start, &velocity, dt, k);
                        }
                        match s.advance(dt, 16) {
                            Ok(ContactStepReceipt::Active(r)) => {
                                audit_step(&s, &start, &start_shell, &velocity, &r);
                                assert!(r.before.active_free_pairs > 0 && r.before.free_force_l2_n > 0.);
                                assert_eq!(r.initial_inward_speed_m_s, 0.);
                                let terminal = r.after.active_free_pairs > 0 && r.after.free_force_l2_n > 0.;
                                let delta_off = off.as_ref().ok().map(|p| l2(s.positions_m(), p));
                                eprintln!(
                                    "C3B_FINE_OUTCOME dt={dt:e} k={k} accepted=true active_terminal={terminal} delta_off_m={delta_off:?}"
                                );
                                if terminal {
                                    if dt == 1. / 15360. && !exact_repeat {
                                        let mut repeat = m
                                            .seed_contact_inward(ContactMode::Nominal { kappa_n_m: k })
                                            .unwrap();
                                        assert_eq!(
                                            repeat.advance(dt, 16).unwrap(),
                                            ContactStepReceipt::Active(r)
                                        );
                                        assert_eq!(snapshot(&s), snapshot(&repeat));
                                        exact_repeat = true;
                                    }
                                    endpoints.push(s.positions_m().to_vec());
                                }
                            }
                            Err(e) => {
                                assert_eq!(snapshot(&s), before);
                                eprintln!(
                                    "C3B_FINE_OUTCOME dt={dt:e} k={k} accepted=false error={e:?} exact_rollback=true"
                                );
                            }
                            _ => panic!("wrong contact mode"),
                        }
                    }
                    let mut success = false;
                    let mut compared = false;
                    if endpoints.len() == 2 {
                        let delta = l2(&endpoints[0], &endpoints[1]);
                        assert!(delta.is_finite() && delta > 0.);
                        if let Ok(p) = &off {
                            assert!(endpoints.iter().all(|e| l2(e, p) > 0.));
                            compared = true;
                        }
                        eprintln!("C3B_FINE_KAPPA_PAIR dt={dt:e} l2_20_vs40_m={delta:e}");
                        success = true;
                    }
                    (success, compared, exact_repeat)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let success_pairs = results.iter().filter(|r| r.0).count();
    let compared_pairs = results.iter().filter(|r| r.1).count();
    let exact_repeat = results.iter().any(|r| r.2);
    assert_eq!(
        success_pairs, 3,
        "predeclared grid needs both terminal-active κ steps at each dt"
    );
    assert_eq!(
        compared_pairs, 3,
        "all same-dt no-contact diagnostic controls need comparison"
    );
    assert!(exact_repeat);
}
