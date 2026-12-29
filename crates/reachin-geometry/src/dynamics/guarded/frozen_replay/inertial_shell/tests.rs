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
fn l2_delta(a: &[DVec3], b: &[DVec3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.distance_squared(*b))
        .sum::<f64>()
        .sqrt()
}
fn independent_sweep(model: &FixedBodyShell<'_>, a: &[DVec3], b: &[DVec3]) -> Report {
    let r = model.replay;
    let mut scene = r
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
    let h = r.current().geometry.envelope.offsets();
    assert_eq!(scene.len(), r.template.tri_count());
    let (hard, soft) = (h.inner_m.max(h.outer_m), h.soft_inner_m.max(h.soft_outer_m));
    for (i, &d) in r.frozen.envelope.faces().iter().enumerate() {
        let f = &r.frozen.faces[i];
        scene.push(Face {
            id: Id {
                piece_id: r.layer.piece_id,
                primitive_id: f.stable_id,
            },
            physical_vertex_id: f.stable_vertices,
            surface: Surface::Cloth,
            start: d.map(|v| a[v as usize]),
            end: d.map(|v| b[v as usize]),
            hard_m: hard,
            activation_m: soft,
        });
    }
    contact::certify_scene(&scene, true)
}
fn independent_fd(model: &FixedBodyShell<'_>, start: &[DVec3], probe: &[DVec3], dt: f64) {
    let q = pack(probe, &model.free);
    let predicted = pack(start, &model.free);
    let coef: Vec<_> = model
        .free
        .iter()
        .flat_map(|&i| [model.shell.node_masses()[i].mass_kg / (dt * dt); 3])
        .collect();
    let eval = model.objective(&q, &predicted, &coef).unwrap();
    let mut d: Vec<_> = (0..q.len())
        .map(|i| ((i as f64 + 1.) * 0.731).sin())
        .collect();
    let norm = dot(&d, &d).sqrt();
    d.iter_mut().for_each(|v| *v /= norm);
    let analytic = dot(&eval.gradient_n, &d);
    let inertia_direction: f64 = q
        .iter()
        .zip(&predicted)
        .zip(&coef)
        .zip(&d)
        .map(|(((x, x0), m), d)| m * (x - x0) * d)
        .sum();
    let scalar = |coords: &[f64]| {
        let p = unpack(&model.reference, &model.free, coords);
        let energy = model.shell.energy(&p).unwrap().total_j();
        energy
            + model
                .free
                .iter()
                .map(|&i| {
                    0.5 * model.shell.node_masses()[i].mass_kg * p[i].distance_squared(start[i])
                        / (dt * dt)
                })
                .sum::<f64>()
    };
    if probe != start {
        assert!(inertia_direction.abs() > 1e-10);
    }
    for h in [1e-7, 5e-8] {
        let a: Vec<_> = q.iter().zip(&d).map(|(x, v)| x + h * v).collect();
        let b: Vec<_> = q.iter().zip(&d).map(|(x, v)| x - h * v).collect();
        let fd = (scalar(&a) - scalar(&b)) / (2. * h);
        let err = (fd - analytic).abs();
        eprintln!(
            "C2_FD {} h={h:e} analytic_n={analytic:e} inertia_component_n={inertia_direction:e} fd_n={fd:e} abs_error_n={err:e}",
            if probe == start { "seed" } else { "solved" }
        );
        assert!(err <= 1e-7 && err <= 1e-5 * analytic.abs().max(1e-3));
    }
}

#[derive(Debug, PartialEq)]
struct ShellSnapshot {
    positions: Vec<DVec3>,
    faces: Vec<[u32; 3]>,
}
fn shell_snapshot(e: &Envelope) -> ShellSnapshot {
    ShellSnapshot {
        positions: [e.inner(), e.outer()].concat(),
        faces: e.shell_faces().to_vec(),
    }
}
fn independent_shell(start: &ShellSnapshot, end: &Envelope) -> Report {
    let positions = [end.inner(), end.outer()].concat();
    assert_eq!(start.faces, end.shell_faces());
    assert_eq!(start.positions.len(), positions.len());
    assert_eq!(positions.len(), 2 * end.middle().len());
    assert_eq!(start.faces.len(), 2 * (end.faces().len() + end.rim().len()));
    let faces: Vec<_> = start
        .faces
        .iter()
        .enumerate()
        .map(|(i, &ids)| Face {
            id: Id {
                piece_id: 1,
                primitive_id: i as u32,
            },
            surface: Surface::Cloth,
            physical_vertex_id: ids,
            start: ids.map(|v| start.positions[v as usize]),
            end: ids.map(|v| positions[v as usize]),
            hard_m: 0.,
            activation_m: 0.,
        })
        .collect();
    contact::certify(&faces)
}
fn audit_deformed_normals(e: &Envelope) {
    let mut n = vec![DVec3::ZERO; e.middle().len()];
    for &ids in e.faces() {
        let [a, b, c] = ids.map(|i| e.middle()[i as usize]);
        let area = (b - a).cross(c - a);
        for i in ids {
            n[i as usize] += area;
        }
    }
    let h = e.offsets();
    for (i, normal) in n.into_iter().enumerate() {
        let normal = normal.normalize();
        assert!(e.inner()[i].distance(e.middle()[i] - normal * h.inner_m) < 1e-13);
        assert!(e.outer()[i].distance(e.middle()[i] + normal * h.outer_m) < 1e-13);
    }
    assert!(e.body_gap_m().is_some());
}
fn audit_step(
    state: &FixedBodyState<'_, '_>,
    start: &[DVec3],
    start_shell: &ShellSnapshot,
    old_velocity: &[DVec3],
    receipt: &InertialReceipt,
) {
    let model = state.model;
    let h = model.replay.current().geometry.envelope.offsets();
    assert_eq!(receipt.source_identity, *model.map.source_identity());
    assert_eq!(receipt.source_region, model.map.region());
    assert_eq!(receipt.source_piece_id, model.replay.layer.piece_id);
    assert_eq!(receipt.source_side, model.replay.layer.side);
    assert_eq!(receipt.source_time_sec, 0.);
    assert_eq!(receipt.thickness_material, h.material);
    assert_eq!(
        (receipt.hard_radius_m, receipt.activation_radius_m),
        radii(h, h)
    );
    assert_eq!(
        receipt.nominal_mass_kg,
        model.shell.material_reference().nominal_mass_kg()
    );
    assert_eq!(
        receipt.nominal_free_mass_kg,
        model
            .free
            .iter()
            .map(|&i| model.shell.node_masses()[i].mass_kg)
            .sum::<f64>()
    );
    let end = state.positions_m();
    let eval = model.shell.evaluate(end).unwrap();
    let mut residual = 0_f64;
    let mut kinetic = 0.;
    let mut initial_kinetic = 0.;
    let mut reaction = DVec3::ZERO;
    let mut mass_force = DVec3::ZERO;
    for (i, (node, mass)) in model
        .map
        .nodes()
        .iter()
        .zip(model.shell.node_masses())
        .enumerate()
    {
        assert_eq!(node.stable_id, mass.stable_id);
        assert!(mass.mass_kg > 0.);
        let v = (end[i] - start[i]) / receipt.advanced_sec;
        assert_eq!(v, state.velocities_m_s()[i]);
        if node.role == kinematic_targets::KinematicRole::Free {
            let m = mass.mass_kg * receipt.nominal_mass_scale;
            kinetic += 0.5 * m * v.length_squared();
            initial_kinetic += 0.5 * m * old_velocity[i].length_squared();
            let acceleration = m * (v - old_velocity[i]) / receipt.advanced_sec;
            mass_force += acceleration;
            residual = residual.max((acceleration + eval.gradient_n[i]).length());
        } else {
            assert_eq!(end[i], model.reference[i]);
            assert_eq!(v, DVec3::ZERO);
            reaction += eval.gradient_n[i];
        }
    }
    assert_eq!(kinetic, receipt.kinetic_after_j);
    assert!((initial_kinetic - receipt.kinetic_before_j).abs() <= 1e-16);
    assert_eq!(state.elapsed_sec(), receipt.elapsed_sec);
    assert!((residual - receipt.max_free_residual_n).abs() < 1e-9);
    assert!(residual <= receipt.residual_tolerance_n * 1.000001);
    assert_eq!(mass_force, receipt.net_inertial_force_n);
    assert_eq!(reaction, receipt.pin_reaction_n);
    assert_eq!(eval.energy.total_j(), receipt.elastic_after_j);
    assert!(
        receipt.elastic_before_j + receipt.kinetic_before_j
            >= receipt.elastic_after_j + receipt.kinetic_after_j
    );
    assert!(receipt.max_displacement_m > 1e-9);
    assert_eq!(receipt.swept, independent_sweep(model, start, end));
    assert_eq!(
        receipt.shell_swept,
        independent_shell(start_shell, &state.envelope)
    );
    assert_eq!(receipt.shell_swept.verdict, Verdict::CertifiedClear);
    audit_deformed_normals(&state.envelope);
    eprintln!(
        "C2_SHELL facets={} wall_triangles={} candidate_pairs={} certificates={}",
        state.envelope.shell_faces().len(),
        2 * state.envelope.rim().len(),
        receipt.shell_swept.candidates.len(),
        receipt.shell_swept.certificates
    );
    assert!(initial_resample::independent_static(
        &state.envelope,
        model.replay.current().body()
    ));
    let ledger = model.shell.material_reference();
    eprintln!(
        "C2_STEP dt={:.9} elapsed={:.9} mass_scale={} free={} mass_all_kg={:.12} elastic_before={:.12e} kinetic_before={:.12e} elastic_after={:.12e} kinetic={:.12e} phi_before={:.12e} phi_after={:.12e} max_initial_force_n={:.9e} max_residual_n={:.9e} rms_n={:.9e} limit_n={:.9e} net_gradient_n={:.9e} force_balance_n={:.9e} displacement_mm={:.9} iter={} line={} ridge={} candidates={} certificates={}",
        receipt.advanced_sec,
        receipt.elapsed_sec,
        receipt.nominal_mass_scale,
        model.free.len(),
        ledger.nominal_mass_kg(),
        receipt.elastic_before_j,
        receipt.kinetic_before_j,
        receipt.elastic_after_j,
        receipt.kinetic_after_j,
        receipt.objective_before_j,
        receipt.objective_after_j,
        receipt.max_initial_residual_n,
        receipt.max_free_residual_n,
        receipt.rms_free_residual_n,
        receipt.residual_tolerance_n,
        receipt.net_elastic_gradient_n.length(),
        receipt.force_balance_n.length(),
        receipt.max_displacement_m * 1000.,
        receipt.iterations,
        receipt.line_trials,
        receipt.preconditioner_ridge_n_m,
        receipt.swept.candidates.len(),
        receipt.swept.certificates
    );
}

#[derive(Debug, PartialEq)]
struct StateSnapshot {
    source: SourceIdentity,
    material: Receipt,
    middle: Vec<DVec3>,
    inner: Vec<DVec3>,
    outer: Vec<DVec3>,
    faces: Vec<[u32; 3]>,
    rim: Vec<[u32; 2]>,
    velocities: Vec<DVec3>,
    elapsed: f64,
    mass_scale: Option<f64>,
}
fn snapshot(s: &FixedBodyState<'_, '_>) -> StateSnapshot {
    StateSnapshot {
        source: s.model.map.source_identity().clone(),
        material: s.envelope.offsets().material,
        middle: s.positions_m().to_vec(),
        inner: s.envelope.inner().to_vec(),
        outer: s.envelope.outer().to_vec(),
        faces: s.envelope.faces().to_vec(),
        rim: s.envelope.rim().to_vec(),
        velocities: s.velocities_m_s().to_vec(),
        elapsed: s.elapsed_sec(),
        mass_scale: s.mass_scale,
    }
}

#[test]
#[ignore = "actual frozen-source constrained inertial shell experiment"]
fn genuine_fixed_body_step_mass_and_dt_sensitivity() {
    let replay = fixture();
    let model = FixedBodyShell::new(&replay, material()).unwrap();
    assert_eq!(model.shell.node_masses().len(), 453);
    assert_eq!(model.map.faces().len(), 811);
    assert_eq!(model.free.len(), 174);
    assert_eq!(
        model
            .shell
            .energy(replay.frozen.envelope.middle())
            .unwrap()
            .total_j(),
        0.
    );
    let mut state = model.seed_outward(0.00005).unwrap();
    let seeded = state.positions_m().to_vec();
    let seeded_shell = shell_snapshot(&state.envelope);
    let source_shell = shell_snapshot(&replay.current().geometry.envelope);
    assert_eq!(
        state.seed_shell_sweep(),
        &independent_shell(&source_shell, &state.envelope)
    );
    assert_eq!(state.seed_shell_sweep().verdict, Verdict::CertifiedClear);
    audit_deformed_normals(&state.envelope);
    eprintln!(
        "C2_SHELL_SEED facets={} wall_triangles={} candidates={} certs={}",
        state.envelope.shell_faces().len(),
        2 * state.envelope.rim().len(),
        state.seed_shell_sweep().candidates.len(),
        state.seed_shell_sweep().certificates
    );
    let zero_velocity = state.velocities_m_s().to_vec();
    assert_eq!(
        state.seed_sweep(),
        &independent_sweep(&model, &model.reference, &seeded)
    );
    eprintln!(
        "C2_SEED free={} max_mm={:.9} candidates={} certs={}",
        model.free.len(),
        model
            .free
            .iter()
            .map(|&i| seeded[i].distance(model.reference[i]))
            .fold(0., f64::max)
            * 1000.,
        state.seed_sweep().candidates.len(),
        state.seed_sweep().certificates
    );
    independent_fd(&model, &seeded, &seeded, 1. / 60.);
    let step = state.advance(1. / 60., 200).unwrap();
    audit_step(&state, &seeded, &seeded_shell, &zero_velocity, &step);
    independent_fd(&model, &seeded, state.positions_m(), 1. / 60.);
    let away_from_kinematic = model
        .free
        .iter()
        .map(|&i| state.positions_m()[i].distance(model.reference[i]))
        .fold(0., f64::max);
    assert!(away_from_kinematic > 1e-6);
    eprintln!(
        "C2_FREE_REFERENCE max_distance_mm={:.9}",
        away_from_kinematic * 1000.
    );
    assert!(l2_delta(&model.reference, state.positions_m()) > 1e-7);
    assert_eq!(replay.current().time_sec, 0.);
    assert_eq!(replay.current().geometry.envelope.middle(), model.reference);
    assert_eq!(model.map.source_identity(), replay.source_identity());
    let mut repeat = model.seed_outward(0.00005).unwrap();
    assert_eq!(repeat.advance(1. / 60., 200).unwrap(), step);
    assert_eq!(repeat.positions_m(), state.positions_m());
    assert_eq!(repeat.velocities_m_s(), state.velocities_m_s());
    let normal = l2_delta(&seeded, state.positions_m());
    let mut doubled = model.seed_outward(0.00005).unwrap();
    let mass_step = doubled.advance_scaled(1. / 60., 200, 2.).unwrap();
    audit_step(&doubled, &seeded, &seeded_shell, &zero_velocity, &mass_step);
    let heavier = l2_delta(&seeded, doubled.positions_m());
    assert!(heavier < normal && l2_delta(doubled.positions_m(), state.positions_m()) > 1e-8);
    let mut small = model.seed_outward(0.00005).unwrap();
    let smaller = small.advance(1. / 120., 200).unwrap();
    audit_step(&small, &seeded, &seeded_shell, &zero_velocity, &smaller);
    let mut tiny = model.seed_outward(0.00005).unwrap();
    let tiniest = tiny.advance(1. / 240., 200).unwrap();
    audit_step(&tiny, &seeded, &seeded_shell, &zero_velocity, &tiniest);
    let d120 = l2_delta(&seeded, small.positions_m());
    let d240 = l2_delta(&seeded, tiny.positions_m());
    eprintln!(
        "C2_SENSITIVITY displacement_l2_m dt60={normal:e} mass2={heavier:e} dt120={d120:e} dt240={d240:e}"
    );
    assert!(d240 < d120 && d120 < normal);
    // These are different durations from the same initial condition, not
    // whole-trajectory resolution convergence. Quantify the distance between
    // each endpoint's average acceleration and the initial force acceleration.
    let initial_gradient = model.shell.evaluate(&seeded).unwrap().gradient_n;
    let a0: Vec<_> = model
        .free
        .iter()
        .map(|&i| -initial_gradient[i] / model.shell.node_masses()[i].mass_kg)
        .collect();
    let norm = a0.iter().map(|a| a.length_squared()).sum::<f64>().sqrt();
    let accel_error = |p: &[DVec3], dt: f64| {
        model
            .free
            .iter()
            .zip(&a0)
            .map(|(&i, a)| ((p[i] - seeded[i]) / (dt * dt) - *a).length_squared())
            .sum::<f64>()
            .sqrt()
            / norm
    };
    let errors = [
        accel_error(state.positions_m(), 1. / 60.),
        accel_error(small.positions_m(), 1. / 120.),
        accel_error(tiny.positions_m(), 1. / 240.),
    ];
    assert!(errors.iter().all(|v| v.is_finite()));
    eprintln!(
        "C2_DT initial_acceleration_relative_error={errors:?} trend_decreasing={} max_displacement_mm={:?}; no common-horizon convergence claimed",
        errors[2] < errors[1] && errors[1] < errors[0],
        [
            step.max_displacement_m,
            smaller.max_displacement_m,
            tiniest.max_displacement_m
        ]
        .map(|x| x * 1000.)
    );
    // Compare the same horizon, carrying the previously certified velocity.
    // Any failed trial must leave every bit of state unchanged, not silently
    // consume the unadvanced remainder.
    let advance_remaining = |s: &mut FixedBodyState<'_, '_>, dt: f64, count: usize| {
        for _ in 0..count {
            let x = s.positions_m().to_vec();
            let v = s.velocities_m_s().to_vec();
            let actual_old_shell = shell_snapshot(&s.envelope);
            let t = s.elapsed_sec();
            let saved = snapshot(s);
            assert!(s.advance(dt, 0).is_err());
            assert_eq!(snapshot(s), saved);
            assert!(s.advance_scaled(dt, 200, 2.).is_err());
            assert_eq!(snapshot(s), saved);
            assert!(
                v.iter().any(|v| *v != DVec3::ZERO),
                "carried velocity must be nonzero"
            );
            match s.advance(dt, 200) {
                Ok(receipt) => audit_step(s, &x, &actual_old_shell, &v, &receipt),
                Err(reason) => {
                    assert_eq!(snapshot(s), saved);
                    panic!("same-horizon trial refused at {t}: {reason:?}");
                }
            }
        }
    };
    advance_remaining(&mut small, 1. / 120., 1);
    advance_remaining(&mut tiny, 1. / 240., 3);
    assert_eq!(state.elapsed_sec(), MAX_HORIZON_SEC);
    assert_eq!(small.elapsed_sec(), MAX_HORIZON_SEC);
    assert_eq!(tiny.elapsed_sec(), MAX_HORIZON_SEC);
    let saved = snapshot(&state);
    assert!(state.advance(MIN_DT_SEC, 200).is_err());
    assert_eq!(snapshot(&state), saved);
    let pos_diff = [
        l2_delta(state.positions_m(), small.positions_m()),
        l2_delta(small.positions_m(), tiny.positions_m()),
    ];
    let vel_diff = [
        l2_delta(state.velocities_m_s(), small.velocities_m_s()),
        l2_delta(small.velocities_m_s(), tiny.velocities_m_s()),
    ];
    assert!(pos_diff.iter().chain(&vel_diff).all(|v| v.is_finite()));
    eprintln!(
        "C2_EQUAL_HORIZON t={} accepted_counts=[1,2,4] position_l2_difference_m={pos_diff:?} velocity_l2_difference_m_s={vel_diff:?} position_refining={} velocity_refining={} no_full_motion_convergence_claim",
        MAX_HORIZON_SEC,
        pos_diff[1] < pos_diff[0],
        vel_diff[1] < vel_diff[0]
    );
    assert_eq!(replay.current().time_sec, 0.);
    assert_eq!(replay.current().geometry.envelope.middle(), model.reference);
    assert_eq!(
        model
            .shell
            .energy(replay.frozen.envelope.middle())
            .unwrap()
            .total_j(),
        0.
    );
}

/// Use a real static closest-feature witness on the complete accepted
/// seeded topology, then move an all-free cloth face until the two witness
/// points meet at a strict interior time. The entire proposed scene goes
/// through the very same swept gate as a solved step.
fn crossing_probe(model: &FixedBodyShell<'_>, envelope: &Envelope, ee: bool) {
    use contact::{Class, Feature};
    let start = envelope.middle();
    let faces = model.scene_faces(start, start).unwrap();
    let report = contact::certify_scene(&faces, true);
    assert_eq!(report.verdict, Verdict::CertifiedClear);
    let cloth_piece = model.replay.layer.piece_id;
    let find_dense = |id: Id| {
        model
            .map
            .faces()
            .iter()
            .find(|f| f.stable_id == id.primitive_id && id.piece_id == cloth_piece)
            .map(|f| f.dense_vertices)
    };
    let all_free = |ids: [u32; 3]| {
        ids.iter()
            .all(|&v| model.free.binary_search(&(v as usize)).is_ok())
    };
    let (candidate, moving, dense) = report
        .candidates
        .iter()
        .filter_map(|c| {
            if c.start.normal.is_none()
                || c.start.distance_m <= c.hard_m
                || !c.start.distance_m.is_finite()
            {
                return None;
            }
            match (ee, c.class, c.start.feature) {
                (false, Class::Body, Feature::VertexTriangle { vertex_on_a, .. }) => {
                    let idx = if vertex_on_a { 0 } else { 1 };
                    find_dense(c.ids[idx])
                        .filter(|&d| all_free(d))
                        .map(|d| (c, idx, d))
                }
                (true, Class::SelfContact, Feature::EdgeEdge { .. }) => {
                    let a = find_dense(c.ids[0])?;
                    let b = find_dense(c.ids[1])?;
                    if a.iter().any(|v| b.contains(v)) {
                        return None;
                    }
                    if all_free(a) {
                        Some((c, 0, a))
                    } else if all_free(b) {
                        Some((c, 1, b))
                    } else {
                        None
                    }
                }
                _ => None,
            }
        })
        .next()
        .expect("actual free-face closest-feature witness");
    let normal = candidate.start.normal.unwrap();
    let shift = candidate.start.distance_m + 2. * candidate.hard_m + 0.0001;
    let delta = normal * if moving == 0 { shift } else { -shift };
    let t = candidate.start.distance_m / shift;
    let from = |idx: usize| {
        faces
            .iter()
            .find(|f| f.id == candidate.ids[idx])
            .unwrap()
            .start
    };
    let interpolate =
        |tri: [DVec3; 3], w: [f64; 3]| tri.into_iter().zip(w).map(|(x, w)| x * w).sum::<DVec3>();
    let pa = interpolate(from(0), candidate.start.weights_a);
    let pb = interpolate(from(1), candidate.start.weights_b);
    let a = if moving == 0 { pa + t * delta } else { pa };
    let b = if moving == 1 { pb + t * delta } else { pb };
    assert!(t > 0. && t < 1. && a.distance(b) < 1e-9);
    let mut trial = start.to_vec();
    for v in dense {
        trial[v as usize] += delta;
    }
    assert!(model.check_positions(&trial).is_ok());
    let bad = contact::certify_scene(&model.scene_faces(start, &trial).unwrap(), true);
    assert_ne!(bad.verdict, Verdict::CertifiedClear);
    if let Some(pair) = bad.candidates.iter().find(|c| c.ids == candidate.ids) {
        assert_ne!(pair.verdict, Verdict::CertifiedClear);
    }
    assert_eq!(
        model.certified_endpoint(envelope, trial).unwrap_err(),
        InertialError::Sweep(bad.verdict)
    );
    eprintln!(
        "C2_CCD_FAULT feature={:?} ids={:?} crossing_t={:.9} gap_at_crossing_m={:e} full_scene={:?}",
        candidate.start.feature,
        candidate.ids,
        t,
        a.distance(b),
        bad.verdict
    );
}

#[test]
#[ignore = "actual frozen-source inertial rollback gate"]
fn inertial_step_refuses_invalid_or_contacting_trials_atomically() {
    let mut replay = fixture();
    let model = FixedBodyShell::new(&replay, material()).unwrap();
    let mut state = model.seed_outward(0.00005).unwrap();
    let before = state.positions_m().to_vec();
    let saved = snapshot(&state);
    for (dt, iters) in [
        (0., 100),
        (f64::NAN, 100),
        (f64::INFINITY, 100),
        (0.0000001, 100),
        (1., 100),
        (1. / 60., 0),
        (1. / 60., 1),
    ] {
        assert!(state.advance(dt, iters).is_err());
        assert_eq!(snapshot(&state), saved);
    }
    assert!(state.advance_scaled(1. / 60., 100, f64::NAN).is_err());
    let pin = model
        .map
        .nodes()
        .iter()
        .position(|n| n.role != kinematic_targets::KinematicRole::Free)
        .unwrap();
    state.velocities_m_s[pin] = DVec3::X * 0.001;
    let wrong_velocity = snapshot(&state);
    assert_eq!(
        state.advance(1. / 60., 200).unwrap_err(),
        InertialError::Invalid("inertial velocity or pin mismatch")
    );
    assert_eq!(snapshot(&state), wrong_velocity);
    state.velocities_m_s[pin] = DVec3::ZERO;
    assert_eq!(snapshot(&state), saved);
    let mut moved = before.clone();
    moved[pin] += DVec3::X * 0.000001;
    assert_eq!(
        model
            .certified_endpoint(&state.envelope, moved)
            .unwrap_err(),
        InertialError::Invalid("moved pin")
    );
    let mut bad = before.clone();
    bad[model.free[0]].x = f64::NAN;
    assert!(model.certified_endpoint(&state.envelope, bad).is_err());
    let mut inward = before.clone();
    let i = model.free[0];
    inward[i] -= model.source_normals[i] * 0.002;
    assert!(model.certified_endpoint(&state.envelope, inward).is_err());
    crossing_probe(&model, &state.envelope, false);
    crossing_probe(&model, &state.envelope, true);
    assert!(model.seed_outward(f64::NAN).is_err());
    assert!(model.seed_outward(0.00004).is_err());
    assert_eq!(snapshot(&state), saved);
    drop(state);
    drop(model);
    assert!(replay.advance(1. / 60.).unwrap().advanced_sec > 0.);
    assert!(matches!(
        FixedBodyShell::new(&replay, material()),
        Err(InertialError::Invalid(
            "fixed-body experiment requires accepted neutral motion start"
        ))
    ));
    eprintln!(
        "C2_ROLLBACK invalid time/zero+one iterations/mass/pin position+velocity/nonfinite+contact trials preserved full state; nonzero source-time model refused"
    );
}
