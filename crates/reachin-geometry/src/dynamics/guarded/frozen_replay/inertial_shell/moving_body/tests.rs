use super::*;
use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, thickness::ThicknessProfile};
fn fixture(start: f32) -> FrozenRimReplay {
    let mut r = Recipe::default();
    r.pose.mannequin = BuiltinMannequin::Cc0FemaleAthletic;
    r.silhouette.cut_type = CutType::KneeHigh;
    r.silhouette.open_toe = true;
    r.silhouette.s_start = 0.065;
    r.silhouette.s_end = 0.48;
    r.silhouette.thigh_squish = 0.;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    let l = Layer {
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
    let mut replay = FrozenRimReplay::new(&r, l, DynamicRegion::Ankle, 0.003, &[]).unwrap();
    while replay.current.time_sec < start {
        let dt = (start - replay.current.time_sec).min(1. / 30.);
        assert!(replay.advance(dt).unwrap().advanced_sec > 0.);
    }
    assert_eq!(replay.current.time_sec, start);
    replay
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
fn state() -> MovingBodyState {
    MovingBodyState::new(fixture(0.26666668), material(), 0.00005).unwrap()
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    source: SourceIdentity,
    time: f32,
    pose: PoseParams,
    palette: [[f32; 16]; 16],
    source_body_sha: [u8; 32],
    source_middle: Vec<DVec3>,
    source_inner: Vec<DVec3>,
    source_outer: Vec<DVec3>,
    source_shell_faces: Vec<[u32; 3]>,
    source_anchors: Vec<DVec3>,
    source_errors: [[f64; 4]; 4],
    middle: Vec<DVec3>,
    inner: Vec<DVec3>,
    outer: Vec<DVec3>,
    shell_faces: Vec<[u32; 3]>,
    faces: Vec<[u32; 3]>,
    rim: Vec<[u32; 2]>,
    offsets: [u64; 5],
    material: NominalMaterialReference,
    targets: KinematicTargetFrame,
    v: Vec<DVec3>,
    pin_v: Vec<DVec3>,
    initial_time: f32,
    elapsed: f64,
}
fn snapshot(s: &MovingBodyState) -> Snapshot {
    let f = s.replay.current();
    let h = s.envelope.offsets();
    Snapshot {
        source: s.replay.identity.clone(),
        time: f.time_sec,
        pose: f.pose.clone(),
        palette: f.palette.map(|m| m.to_cols_array()),
        source_body_sha: body_hash(f.body()),
        source_middle: f.geometry.envelope.middle().to_vec(),
        source_inner: f.geometry.envelope.inner().to_vec(),
        source_outer: f.geometry.envelope.outer().to_vec(),
        source_shell_faces: f.geometry.envelope.shell_faces().to_vec(),
        source_anchors: f.geometry.retained_anchors_m.clone(),
        source_errors: [
            f.geometry.max_rim_error_m,
            f.geometry.max_patch_error_m,
            f.geometry.max_patch_area_relative,
            f.geometry.whole_area_relative,
        ],
        middle: s.positions_m().to_vec(),
        inner: s.envelope.inner().to_vec(),
        outer: s.envelope.outer().to_vec(),
        shell_faces: s.envelope.shell_faces().to_vec(),
        faces: s.envelope.faces().to_vec(),
        rim: s.envelope.rim().to_vec(),
        offsets: [
            h.inner_m,
            h.outer_m,
            h.soft_inner_m,
            h.soft_outer_m,
            h.air_m,
        ]
        .map(f64::to_bits),
        material: s.shell.material_reference().clone(),
        targets: s.targets.clone(),
        v: s.velocities_m_s.clone(),
        pin_v: s.accepted_pin_velocities_m_s.clone(),
        initial_time: s.initial_source_time_sec,
        elapsed: s.elapsed_sec,
    }
}

struct Before {
    snapshot: Snapshot,
    body: GeneratedMesh,
    palette: [Mat4; 16],
}
fn before(s: &MovingBodyState) -> Before {
    Before {
        snapshot: snapshot(s),
        body: s.replay.current.body.clone(),
        palette: s.replay.current.palette,
    }
}
fn close(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.),
        "{a:e} != {b:e}"
    );
}
fn independent_sweep(s: &MovingBodyState, old: &Before, source: bool) -> Report {
    let mut faces = s
        .replay
        .proxy
        .source_sweep(
            &s.replay.template,
            &old.body,
            s.replay.current.body(),
            Some(&old.palette),
            &s.replay.current.palette,
            s.replay.layer.policy.air_m,
        )
        .unwrap();
    assert_eq!(faces.len(), s.replay.template.tri_count());
    let h = s.replay.frozen.envelope.offsets();
    let hard = h.inner_m.max(h.outer_m);
    let activation = h.soft_inner_m.max(h.soft_outer_m);
    let start = if source {
        &old.snapshot.source_middle[..]
    } else {
        &old.snapshot.middle[..]
    };
    let end = if source {
        s.replay.current.geometry.envelope.middle()
    } else {
        s.positions_m()
    };
    for (dense, f) in s
        .replay
        .frozen
        .envelope
        .faces()
        .iter()
        .zip(&s.replay.frozen.faces)
    {
        faces.push(Face {
            id: Id {
                piece_id: s.replay.layer.piece_id,
                primitive_id: f.stable_id,
            },
            surface: Surface::Cloth,
            physical_vertex_id: f.stable_vertices,
            start: dense.map(|i| start[i as usize]),
            end: dense.map(|i| end[i as usize]),
            hard_m: hard,
            activation_m: activation,
        });
    }
    contact::certify_scene(&faces, true)
}

fn independent_explicit_shell(
    inner: &[DVec3],
    outer: &[DVec3],
    shell_faces: &[[u32; 3]],
    end: &Envelope,
) -> Report {
    let start = [inner, outer].concat();
    let positions = [end.inner(), end.outer()].concat();
    assert_eq!(start.len(), positions.len());
    assert_eq!(shell_faces, end.shell_faces());
    assert_eq!(shell_faces.len(), 2 * (end.faces().len() + end.rim().len()));
    let faces: Vec<_> = shell_faces
        .iter()
        .enumerate()
        .map(|(i, &ids)| Face {
            id: Id {
                piece_id: 1,
                primitive_id: i as u32,
            },
            surface: Surface::Cloth,
            physical_vertex_id: ids,
            start: ids.map(|v| start[v as usize]),
            end: ids.map(|v| positions[v as usize]),
            hard_m: 0.,
            activation_m: 0.,
        })
        .collect();
    contact::certify(&faces)
}
fn audit_actual_deformed_skin(e: &Envelope) {
    let mut n = vec![DVec3::ZERO; e.middle().len()];
    for &ids in e.faces() {
        let [a, b, c] = ids.map(|v| e.middle()[v as usize]);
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
fn audit_step(s: &MovingBodyState, old: &Before, r: &MovingReceipt) {
    let snap = &old.snapshot;
    let dt = r.dt_sec;
    assert_eq!(r.source_start_time_sec, snap.time);
    assert_eq!(r.source_end_time_sec, s.replay.current.time_sec);
    assert_eq!(
        r.dt_sec,
        f64::from(r.source_end_time_sec) - f64::from(r.source_start_time_sec)
    );
    assert_eq!(r.dynamic_elapsed_sec, s.elapsed_sec());
    assert_eq!(
        r.dynamic_elapsed_sec,
        f64::from(r.source_end_time_sec) - f64::from(r.initial_source_time_sec)
    );
    assert_eq!(r.source_identity, snap.source);
    assert_eq!(r.source_region, s.targets.region);
    assert_eq!(r.source_piece_id, s.targets.piece_id);
    assert_eq!(r.source_side, s.targets.side);
    assert_eq!(r.nominal_relaxed_scale_m, snap.material.relaxed_scale_m());
    assert_eq!(
        r.nominal_density_kg_m2,
        snap.material.estimated_areal_density_kg_m2()
    );
    assert_eq!(s.targets, s.map.targets(&s.replay).unwrap());
    assert_eq!(s.shell.material_reference(), &snap.material);
    assert_eq!(
        s.shell.material_reference(),
        &s.replay.nominal_material_reference().unwrap()
    );
    let h = s.replay.frozen.envelope.offsets();
    assert_eq!(r.thickness_material, h.material);
    assert_eq!((r.hard_radius_m, r.activation_radius_m), radii(h, h));
    assert_eq!(s.envelope.rim(), snap.rim);
    assert_eq!(s.envelope.faces(), snap.faces);
    let end = s.positions_m();
    let new_ref = target_positions(&s.targets);
    let old_ref = target_positions(&snap.targets);
    let eval = s.shell.evaluate(end).unwrap();
    let masses = s.shell.node_masses();
    let mut shifted = snap.middle.clone();
    let mut kfree = [0.; 2];
    let mut kpin = [0.; 2];
    let mut objective_inertia = [0.; 2];
    let mut free_inertia = DVec3::ZERO;
    let mut pin_inertia = DVec3::ZERO;
    let mut pin_gradient = DVec3::ZERO;
    let mut reaction = DVec3::ZERO;
    let mut work = 0.;
    let mut residual: f64 = 0.;
    let mut pin_move: f64 = 0.;
    let mut free_move: f64 = 0.;
    let mut gap: f64 = 0.;
    let mut free_mass = 0.;
    for (i, node) in s.map.nodes().iter().enumerate() {
        let m = masses[i].mass_kg;
        assert_eq!(masses[i].stable_id, node.stable_id);
        let v = (end[i] - snap.middle[i]) / dt;
        assert_eq!(v, s.velocities_m_s()[i]);
        let a = m * (v - snap.v[i]) / dt;
        let g = eval.gradient_n[i];
        let k = [
            0.5 * m * snap.v[i].length_squared(),
            0.5 * m * v.length_squared(),
        ];
        if node.role == KinematicRole::Free {
            free_mass += m;
            let pred = snap.middle[i] + snap.v[i] * dt;
            objective_inertia[0] += 0.5 * m * snap.middle[i].distance_squared(pred) / (dt * dt);
            objective_inertia[1] += 0.5 * m * end[i].distance_squared(pred) / (dt * dt);
            free_inertia += a;
            kfree[0] += k[0];
            kfree[1] += k[1];
            residual = residual.max((g + a).length());
            free_move = free_move.max(end[i].distance(snap.middle[i]));
            gap = gap.max(end[i].distance(new_ref[i]));
        } else {
            assert_eq!(snap.middle[i], old_ref[i]);
            assert_eq!(end[i], new_ref[i]);
            shifted[i] = new_ref[i];
            assert_eq!(v, s.accepted_pin_velocities_m_s[i]);
            kpin[0] += k[0];
            kpin[1] += k[1];
            pin_inertia += a;
            pin_gradient += g;
            reaction += a + g;
            work += (a + g).dot(end[i] - snap.middle[i]);
            pin_move = pin_move.max(end[i].distance(snap.middle[i]));
        }
    }
    assert_eq!(
        r.nominal_mass_kg,
        s.shell.material_reference().nominal_mass_kg()
    );
    assert_eq!(r.nominal_free_mass_kg, free_mass);
    let e0 = s.shell.energy(&snap.middle).unwrap().total_j();
    let e_shift = s.shell.energy(&shifted).unwrap().total_j();
    assert_eq!(r.elastic_before_j, e0);
    assert_eq!(r.elastic_after_j, eval.energy.total_j());
    assert_eq!(r.imposed_pin_energy_shift_j, e_shift - e0);
    close(r.objective_before_j, e_shift + objective_inertia[0]);
    close(
        r.objective_after_j,
        eval.energy.total_j() + objective_inertia[1],
    );
    assert!(r.objective_after_j <= r.objective_before_j);
    assert_eq!([r.kinetic_free_before_j, r.kinetic_free_after_j], kfree);
    assert_eq!([r.kinetic_pin_before_j, r.kinetic_pin_after_j], kpin);
    assert_eq!(r.net_free_inertial_force_n, free_inertia);
    assert_eq!(r.net_pin_inertial_force_n, pin_inertia);
    assert_eq!(r.pin_elastic_gradient_n, pin_gradient);
    assert_eq!(r.endpoint_pin_reaction_n, reaction);
    assert_eq!(r.endpoint_pin_work_estimate_j, work);
    assert_eq!(r.independently_computed_residual_n, residual);
    assert!(residual <= r.residual_tolerance_n);
    assert_eq!(r.force_balance_n, free_inertia + pin_inertia - reaction);
    assert!((r.net_elastic_gradient_n - eval.gradient_n.iter().sum::<DVec3>()).length() < 1e-12);
    assert!(r.body_displacement_m > 1e-6 && pin_move > 1e-6 && free_move > 1e-6 && gap > 1e-6);
    assert_eq!(
        (
            r.pin_displacement_m,
            r.free_displacement_m,
            r.free_reference_gap_m
        ),
        (pin_move, free_move, gap)
    );
    let body_move = old
        .body
        .vertices
        .iter()
        .zip(&s.replay.current.body().vertices)
        .map(|(a, b)| {
            Vec3::from(a.position)
                .as_dvec3()
                .distance(Vec3::from(b.position).as_dvec3())
        })
        .fold(0., f64::max);
    assert_eq!(r.body_displacement_m, body_move);
    assert_eq!(r.source_swept, independent_sweep(s, old, true));
    assert_eq!(r.dynamic_swept, independent_sweep(s, old, false));
    assert_eq!(
        r.source_shell_swept,
        independent_explicit_shell(
            &snap.source_inner,
            &snap.source_outer,
            &snap.source_shell_faces,
            &s.replay.current.geometry.envelope
        )
    );
    assert_eq!(
        r.dynamic_shell_swept,
        independent_explicit_shell(&snap.inner, &snap.outer, &snap.shell_faces, &s.envelope)
    );
    assert_eq!(r.source_shell_swept.verdict, Verdict::CertifiedClear);
    assert_eq!(r.dynamic_shell_swept.verdict, Verdict::CertifiedClear);
    audit_actual_deformed_skin(&s.envelope);
    eprintln!(
        "C22_EXPLICIT_SHELL faces={} walls={} source={}/{} dynamic={}/{}",
        s.envelope.shell_faces().len(),
        2 * s.envelope.rim().len(),
        r.source_shell_swept.candidates.len(),
        r.source_shell_swept.certificates,
        r.dynamic_shell_swept.candidates.len(),
        r.dynamic_shell_swept.certificates
    );
    let proxy = s
        .replay
        .proxy
        .source_sweep(
            &s.replay.template,
            &old.body,
            s.replay.current.body(),
            Some(&old.palette),
            &s.replay.current.palette,
            s.replay.layer.policy.air_m,
        )
        .unwrap();
    assert_eq!(
        r.max_body_proxy_radius_with_air_m,
        proxy.iter().map(|f| f.hard_m).fold(0., f64::max)
    );
    eprintln!(
        "C22_RADII body_with_air_mm={:.9} hard_mm={:.9} activation_mm={:.9} original_body_faces={} cloth_faces={}",
        r.max_body_proxy_radius_with_air_m * 1000.,
        r.hard_radius_m * 1000.,
        r.activation_radius_m * 1000.,
        proxy.len(),
        s.map.faces().len()
    );
    assert_eq!(r.dynamic_swept.verdict, Verdict::CertifiedClear);
    assert!(initial_resample::independent_static(
        &s.envelope,
        s.replay.current.body()
    ));
    // Independently differentiate the new-pins scalar objective at old
    // free coordinates. Inertial term uses carried velocity, not target.
    let q = pack(&snap.middle, &s.free);
    let predicted = pack(&snap.middle, &s.free)
        .iter()
        .zip(pack(&snap.v, &s.free))
        .map(|(x, v)| x + dt * v)
        .collect::<Vec<_>>();
    let coeff = s
        .free
        .iter()
        .flat_map(|&i| [masses[i].mass_kg / (dt * dt); 3])
        .collect::<Vec<_>>();
    let g = s.objective(&new_ref, &q, &predicted, &coeff).unwrap();
    let mut direction: Vec<_> = (0..q.len())
        .map(|i| ((i as f64 + 1.) * 0.731).sin())
        .collect();
    let n = dot(&direction, &direction).sqrt();
    direction.iter_mut().for_each(|d| *d /= n);
    let scalar = |q: &[f64]| {
        let p = unpack(&new_ref, &s.free, q);
        s.shell.energy(&p).unwrap().total_j()
            + s.free
                .iter()
                .map(|&i| {
                    0.5 * masses[i].mass_kg * p[i].distance_squared(snap.middle[i] + dt * snap.v[i])
                        / (dt * dt)
                })
                .sum::<f64>()
    };
    let h = 1e-7;
    let plus = q
        .iter()
        .zip(&direction)
        .map(|(x, d)| x + h * d)
        .collect::<Vec<_>>();
    let minus = q
        .iter()
        .zip(&direction)
        .map(|(x, d)| x - h * d)
        .collect::<Vec<_>>();
    let fd = (scalar(&plus) - scalar(&minus)) / (2. * h);
    let analytic = dot(&g.gradient_n, &direction);
    assert!(
        (fd - analytic).abs() < 1e-7 && (fd - analytic).abs() < 1e-5 * analytic.abs().max(1e-3)
    );
    eprintln!(
        "C22_STEP source={:.9}->{:.9} dt={:.12} elapsed={:.12} body_mm={:.9} pin_mm={:.9} free_mm={:.9} free_ref_gap_mm={:.9} phi={:.12e}->{:.12e} E={:.12e}->{:.12e} K_free={:.12e}->{:.12e} K_pin={:.12e}->{:.12e} imposed_pin_shift={:.12e} pin_end_work={:.12e} initial_force={:.12e} final_residual={:.12e} independent_residual={:.12e} tolerance={:.12e} free_inertia_norm={:.12e} pin_inertia_norm={:.12e} pin_reaction_norm={:.12e} balance_norm={:.12e} fd_error={:.12e} iterations={} lines={} ridge={} source={}/{} dynamic={}/{}",
        r.source_start_time_sec,
        r.source_end_time_sec,
        dt,
        r.dynamic_elapsed_sec,
        body_move * 1000.,
        pin_move * 1000.,
        free_move * 1000.,
        gap * 1000.,
        r.objective_before_j,
        r.objective_after_j,
        e0,
        r.elastic_after_j,
        kfree[0],
        kfree[1],
        kpin[0],
        kpin[1],
        r.imposed_pin_energy_shift_j,
        work,
        r.max_initial_residual_n,
        r.max_free_residual_n,
        residual,
        r.residual_tolerance_n,
        free_inertia.length(),
        pin_inertia.length(),
        reaction.length(),
        r.force_balance_n.length(),
        (fd - analytic).abs(),
        r.iterations,
        r.line_trials,
        r.preconditioner_ridge_n_m,
        r.source_swept.candidates.len(),
        r.source_swept.certificates,
        r.dynamic_swept.candidates.len(),
        r.dynamic_swept.certificates
    );
}
fn advance_to(s: &mut MovingBodyState, end: f32) -> Result<MovingReceipt, MovingError> {
    let start = s.replay.current.time_sec;
    s.advance(
        start,
        end,
        f64::from(end) - f64::from(start),
        MAX_ITERATIONS,
    )
}

#[test]
#[ignore = "actual moving-body implicit two-step source and collision audit"]
fn moving_ankle_two_steps_carry_velocity_and_source() {
    let mut s = state();
    let mut repeat = state();
    let mut source_only = fixture(0.26666668);
    assert_eq!(snapshot(&s), snapshot(&repeat));
    assert_eq!(s.seed_sweep().verdict, Verdict::CertifiedClear);
    let seed_source = &s.replay.current.geometry.envelope;
    assert_eq!(
        s.seed_shell_sweep(),
        &independent_explicit_shell(
            seed_source.inner(),
            seed_source.outer(),
            seed_source.shell_faces(),
            &s.envelope
        )
    );
    assert_eq!(s.seed_shell_sweep().verdict, Verdict::CertifiedClear);
    audit_actual_deformed_skin(&s.envelope);
    for end in [0.275f32, 0.28333333] {
        let old = before(&s);
        let r = advance_to(&mut s, end).unwrap();
        audit_step(&s, &old, &r);
        assert_eq!(advance_to(&mut repeat, end).unwrap(), r);
        assert_eq!(snapshot(&s), snapshot(&repeat));
        // Independent original public replay step must accept the exact
        // same source endpoint without halving or committing dynamic data.
        let source_outcome = source_only
            .advance(end - source_only.current().time_sec)
            .unwrap();
        assert_eq!(source_outcome.attempts.len(), 1);
        assert_eq!(
            source_outcome.attempts[0].report.as_ref(),
            Some(&r.source_swept)
        );
        assert_eq!(source_only.current().time_sec, end);
        assert_eq!(source_only.current().pose, s.replay.current().pose);
        assert_eq!(source_only.current.palette, s.replay.current.palette);
        assert_eq!(
            body_hash(source_only.current().body()),
            body_hash(s.replay.current().body())
        );
        assert_eq!(
            source_only.current().geometry.envelope.middle(),
            s.replay.current().geometry.envelope.middle()
        );
        assert_eq!(
            source_only.current().geometry.envelope.inner(),
            s.replay.current().geometry.envelope.inner()
        );
        assert_eq!(
            source_only.current().geometry.envelope.outer(),
            s.replay.current().geometry.envelope.outer()
        );
        assert_eq!(s.map.targets(&source_only).unwrap(), s.targets);
        if end == 0.28333333 {
            assert!(r.kinetic_free_before_j > 0. && r.kinetic_pin_before_j > 0.);
        }
    }
    assert!(s.elapsed_sec() > 0.016 && s.elapsed_sec() <= MAX_HORIZON_SEC);
    assert!(s.replay.current.time_sec > 0.28);
    eprintln!(
        "C22_SOURCE_EQUIVALENCE independent original public FrozenRimReplay accepted both exact adjacent frames without shortened trials; source reports/body/palette/offsets/targets exact"
    );
}

fn actual_moving_crossing(s: &MovingBodyState, trial: &SourceTrial) {
    use contact::Class;
    let mut end = target_positions(&trial.targets);
    let faces = scene_faces(&s.replay, &s.map, &trial.body_faces, s.positions_m(), &end);
    let report = contact::certify_scene(&faces, true);
    let find_dense = |id: Id| {
        s.map
            .faces()
            .iter()
            .find(|f| id.piece_id == s.replay.layer.piece_id && id.primitive_id == f.stable_id)
            .map(|f| f.dense_vertices)
    };
    let (c, moving, dense) = report
        .candidates
        .iter()
        .filter_map(|c| {
            if c.class != Class::Body
                || !c.start.distance_m.is_finite()
                || c.start.normal.is_none()
                || c.start.distance_m <= c.hard_m
            {
                return None;
            }
            (0..2).find_map(|i| {
                find_dense(c.ids[i])
                    .filter(|d| {
                        d.iter()
                            .all(|&j| s.map.nodes()[j as usize].role == KinematicRole::Free)
                    })
                    .map(|d| (c, i, d))
            })
        })
        .next()
        .expect("actual moving body/free-face witness");
    let f = |i: usize| faces.iter().find(|f| f.id == c.ids[i]).unwrap();
    let bary =
        |tri: [DVec3; 3], w: [f64; 3]| tri.into_iter().zip(w).map(|(x, w)| x * w).sum::<DVec3>();
    let t = 0.5;
    let pa = bary(f(0).start, c.start.weights_a).lerp(bary(f(0).end, c.start.weights_a), t);
    let pb = bary(f(1).start, c.start.weights_b).lerp(bary(f(1).end, c.start.weights_b), t);
    let shift = if moving == 0 {
        (pb - pa) / t
    } else {
        (pa - pb) / t
    };
    for i in dense {
        end[i as usize] += shift;
    }
    assert!(
        (if moving == 0 { pa + t * shift } else { pa }).distance(if moving == 1 {
            pb + t * shift
        } else {
            pb
        }) < 1e-9
    );
    let actual = contact::certify_scene(
        &scene_faces(&s.replay, &s.map, &trial.body_faces, s.positions_m(), &end),
        true,
    );
    assert_ne!(actual.verdict, Verdict::CertifiedClear);
    assert_eq!(
        s.certified_dynamic(trial, end).unwrap_err(),
        MovingError::Inertial(InertialError::Sweep(actual.verdict))
    );
    eprintln!(
        "C22_CCD_FAULT actual moving source body/cloth ids={:?} feature={:?} analytic_t=.5 verdict={:?}",
        c.ids, c.start.feature, actual.verdict
    );
}

#[test]
#[ignore = "actual moving-state input, collision and joint rollback audit"]
fn moving_trial_refuses_stale_and_contacting_state_atomically() {
    let mut s = state();
    advance_to(&mut s, 0.275).unwrap();
    let end = 0.27916667f32;
    let start = s.replay.current.time_sec;
    let dt = f64::from(end) - f64::from(start);
    let saved = snapshot(&s);
    assert!(s.velocities_m_s().iter().any(|v| v.length() > 1e-5));
    for (a, b, h, n) in [
        (start + 0.001, end, dt, MAX_ITERATIONS),
        (start, end, dt + 0.001, MAX_ITERATIONS),
        (start, f32::NAN, dt, MAX_ITERATIONS),
        (start, end, f64::NAN, MAX_ITERATIONS),
        (start, end, dt, 0),
        (start, end, dt, 1),
    ] {
        assert!(s.advance(a, b, h, n).is_err());
        assert_eq!(snapshot(&s), saved);
    }
    // The stored current target or source receipt is not allowed to drift.
    s.targets.time_sec += 0.001;
    let wrong = snapshot(&s);
    assert!(advance_to(&mut s, end).is_err());
    assert_eq!(snapshot(&s), wrong);
    s.targets = saved.targets.clone();
    let correct_identity = s.replay.identity.clone();
    s.replay.identity.chart_sha256[0] ^= 1;
    let wrong = snapshot(&s);
    assert!(advance_to(&mut s, end).is_err());
    assert_eq!(snapshot(&s), wrong);
    s.replay.identity = correct_identity;
    let p = s
        .map
        .nodes()
        .iter()
        .position(|n| n.role != KinematicRole::Free)
        .unwrap();
    let v = s.velocities_m_s[p];
    s.velocities_m_s[p] += DVec3::X * 0.001;
    let wrong = snapshot(&s);
    assert!(advance_to(&mut s, end).is_err());
    assert_eq!(snapshot(&s), wrong);
    s.velocities_m_s[p] = v;
    assert_eq!(snapshot(&s), saved);
    let mut trial = s.prepare_source(end).unwrap();
    assert_eq!(snapshot(&s), saved);
    let mut p_end = target_positions(&trial.targets);
    p_end[p] += DVec3::X * 1e-5;
    assert!(s.certified_dynamic(&trial, p_end).is_err());
    let correct = trial.targets.clone();
    trial.targets.time_sec += 0.001;
    assert!(
        s.certified_dynamic(&trial, target_positions(&correct))
            .is_err()
    );
    trial.targets = correct.clone();
    trial.frame.pose.heel_arch += 0.001;
    assert!(
        s.certified_dynamic(&trial, target_positions(&correct))
            .is_err()
    );
    let mut stale = s.prepare_source(end).unwrap();
    stale.start_sec += 0.001;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.frame.time_sec += 0.001;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.frame.palette[0].x_axis.x += 0.001;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.frame.body.vertices[0].position[0] += 0.001;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.body_faces[0].end[0].x += 0.001;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.swept.verdict = Verdict::Unknown;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.shell_swept.verdict = Verdict::Unknown;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.shell_swept.certificates += 1;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    stale = s.prepare_source(end).unwrap();
    stale.swept.certificates += 1;
    assert!(
        s.certified_dynamic(&stale, target_positions(&stale.targets))
            .is_err()
    );
    let trial = s.prepare_source(end).unwrap();
    assert_eq!(snapshot(&s), saved);
    actual_moving_crossing(&s, &trial);
    assert_eq!(snapshot(&s), saved);

    // A separate actual implicit solve from valid geometry and a deliberately
    // adverse finite free velocity must go through the same production
    // transaction and hard gate, not just the constructed crossing probe.
    let mut contacting_solve = false;
    let mut numerical_refusal = false;
    for speed in [0.05, 0.10, 0.25, 0.50, 1.00] {
        let mut collision = state();
        advance_to(&mut collision, 0.275).unwrap();
        for &i in &collision.free {
            collision.velocities_m_s[i] = -collision.targets.targets[i].source_normal * speed;
        }
        let adverse = before(&collision);
        match advance_to(&mut collision, end) {
            Ok(r) => {
                eprintln!(
                    "C22_ADVERSE_SOLVE_CONTROL inward_free_velocity_m_s={speed} accepted=true dynamic={}/{}",
                    r.dynamic_swept.candidates.len(),
                    r.dynamic_swept.certificates
                );
                audit_step(&collision, &adverse, &r);
            }
            Err(refusal) => {
                eprintln!(
                    "C22_ADVERSE_SOLVE_REFUSAL inward_free_velocity_m_s={speed} verdict={refusal:?}"
                );
                assert_eq!(snapshot(&collision), adverse.snapshot);
                contacting_solve |= matches!(
                    refusal,
                    MovingError::Inertial(InertialError::Sweep(
                        Verdict::PotentialContact { .. } | Verdict::Unknown
                    ))
                );
                numerical_refusal |= matches!(
                    refusal,
                    MovingError::Inertial(InertialError::NonConverged(_))
                );
            }
        }
    }
    assert!(
        contacting_solve,
        "expected actual optimized contact proposal refusal"
    );
    assert!(
        numerical_refusal,
        "expected genuine numerical nonconvergence rollback at an adverse input"
    );
    // Nonzero body/pin/free state remains exactly the same after refusal;
    // a valid next step is still feasible through the production entrypoint.
    let old = before(&s);
    let r = advance_to(&mut s, end).unwrap();
    audit_step(&s, &old, &r);
    eprintln!(
        "C22_ROLLBACK source clock/frame/body/palette/targets, dynamic positions/offsets/v, nominal material and elapsed all unchanged on stale/invalid/crossing proposals; subsequent valid step accepted."
    );
}
