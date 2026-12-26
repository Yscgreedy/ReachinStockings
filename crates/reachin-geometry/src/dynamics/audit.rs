use super::*;

// For an isotropic local system the free displacement is h^-1 times force.
// Vary only the inertial diagonal m/dt^2, keeping the applied loads fixed.
#[test]
fn coulomb_threshold_survives_inertial_scaling() {
    for hz in [120., 240., 480., 960.] {
        let h = Mat3::IDENTITY * (1e-4 * hz * hz + 10.);
        let inv = h.inverse();
        for mu in [0.05, 0.35, 0.65] {
            for factor in [0.999, 1.001] {
                let free = inv * Vec3::new(mu * factor, -1., 0.);
                let dx = contact_step(h, inv, free, Vec3::ZERO, Vec3::Y, mu);
                if factor < 1. {
                    assert_eq!(dx, Vec3::ZERO);
                } else {
                    let reaction = h * (dx - free);
                    assert!(dx.x > 0. && dx.y.abs() < 1e-7);
                    assert!((reaction.x + 0.85 * mu).abs() < 1e-5);
                }
            }
        }
    }
}

// Inspect every active node, including nodes absent from the projected base graph.
// Sampling only the comparison field at the keyframes can miss a bad fine-only node.
fn check_finite_state(solver: &LocalDynamicSolver) {
    assert!(solver.time_sec().is_finite());
    assert!(solver.step_penetration.is_finite());
    for n in solver.nodes.iter().filter(|n| n.free) {
        assert!(
            n.pos.is_finite() && n.vel.is_finite() && n.kin_pos.is_finite()
                && n.skin_pos.is_finite() && n.gap.is_finite() && n.penetration.is_finite()
                && n.slip.is_finite(),
            "Nonfinite active-node state at {} s", solver.time_sec()
        );
    }
}

fn kinetic_uj(solver: &LocalDynamicSolver) -> f64 {
    solver
        .nodes
        .iter()
        .filter(|n| n.free)
        .map(|n| {
            assert!(n.pos.is_finite() && n.vel.is_finite());
            5e5 * f64::from(n.vel.length_squared()) / f64::from(n.inv_mass)
        })
        .sum()
}

// Keep the full state, including contact anchors, velocities and unloading history.
// Only rewind the prescribed motion, whose two endpoints are identical.
fn cycles(
    region: DynamicRegion,
    hz: usize,
    case: &str,
    mu: f32,
    history: bool,
    damping: f32,
    count: usize,
) -> (f32, f32) {
    let (assets, skeleton, recipe) = tests::test_fixture(region);
    let cfg = DynamicConfig {
        friction: mu,
        hysteresis: history,
        damping,
        ..recipe.industrial.dynamics.unwrap()
    };
    let mut s = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    assert!(s.profile.is_some());
    let mut previous = None;
    let mut first = None;
    let mut peaks = Vec::new();
    let mut changes = Vec::new();
    for cycle in 1..=count {
        s.time_sec = 0.;
        let mut peak = 0_f64;
        let mut slip = 0_f32;
        let mut penetration = 0_f32;
        for _ in 0..2 * hz {
            let phase = s.step(1. / hz as f32);
            check_finite_state(&s);
            for m in s.sample_markers(s.time_sec(), phase) {
                assert!(m.slip_mm.is_finite());
                slip = slip.max(m.slip_mm);
            }
            peak = peak.max(kinetic_uj(&s));
            penetration = penetration.max(1000. * s.step_penetration);
        }
        assert_eq!(s.time_sec(), SEQUENCE_DURATION_SEC);
        assert_eq!(s.total_substeps as usize, cycle * 2 * hz);
        let end = HistoryField::capture("end", &s);
        // No preceding cycle exists for the first observation.
        let change = previous.as_ref().map_or(0., |last| {
            HistoryField::capture("end", &s)
                .subtract(last)
                .position_rms()
        });
        previous = Some(end);
        let residual = s
            .summarize("end", MotionPhase::Return)
            .residual_deformation_mm;
        let energy = kinetic_uj(&s);
        println!(
            "cycle,{region:?},{hz},{case},{cycle},{slip:.6},{residual:.6},{change:.6},{peak:.6},{energy:.8},{penetration:.6}"
        );
        assert!(penetration < 0.05 && residual.is_finite() && energy < peak);
        first.get_or_insert((slip, residual));
        peaks.push(peak);
        changes.push(change);
    }
    if count > 1 {
        assert!(changes[count - 1] < changes[1], "{changes:?}");
        assert!(changes[count - 1] < 0.01, "{changes:?}");
        assert!(peaks.iter().all(|p| *p < 1.1 * peaks[0]), "{peaks:?}");
    }
    first.unwrap()
}

#[test]
#[ignore = "offline matched controls and continuous cycles, run in release mode"]
fn recovery_audit() {
    for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
        std::thread::scope(|scope| {
            for hz in [240, 480] {
                let runs = [
                    ("nominal", 0.35, true, 0.02, 5),
                    ("frictionless", 0., true, 0.02, 1),
                    ("elastic", 0.35, false, 0.02, 1),
                    ("undamped", 0.35, true, 0., 1),
                    ("elastic_free", 0., false, 0.02, 1),
                    ("high", 0.65, true, 0.02, 1),
                ]
                .map(|(case, mu, hist, damp, count)| {
                    scope.spawn(move || cycles(region, hz, case, mu, hist, damp, count))
                });
                let [nominal, free, elastic, undamped, elastic_free, high] =
                    runs.map(|job| job.join().unwrap());
                assert!(free.0 > nominal.0 && nominal.0 > high.0);
                assert!(elastic.1 < 0.02 && elastic_free.1 < 0.02);
                assert!(nominal.1 > 0.2 && free.1 > 0.2);
                assert!((undamped.1 - nominal.1).abs() < 0.01);
            }
        });
    }
}

// Split chart edges independently. The production solver welds coincident seam
// positions. Keep all original vertex indices for material-point correspondence.
fn refine(mesh: &mut GeneratedMesh) {
    let mut mids = HashMap::new();
    mesh.quads.clear();
    mesh.squish_morph_deltas.clear();
    let original = std::mem::take(&mut mesh.indices);
    for &[a, b, c] in original.as_chunks::<3>().0 {
        let [d, e, f] = [(a, b), (b, c), (c, a)].map(|(i, j)| {
            *mids.entry((i.min(j), i.max(j))).or_insert_with(|| {
                let x = mesh.vertices[i as usize];
                let y = mesh.vertices[j as usize];
                let mut v = x;
                v.position = std::array::from_fn(|k| (x.position[k] + y.position[k]) * 0.5);
                v.normal = (Vec3::from_array(x.normal) + Vec3::from_array(y.normal))
                    .normalize_or(Vec3::Y)
                    .to_array();
                v.s_param = (x.s_param + y.s_param) * 0.5;
                let du = y.uv[0] - x.uv[0];
                let u = if du.abs() > 0.5 { du - du.signum() } else { du };
                v.uv = [
                    (x.uv[0] + 0.5 * u).rem_euclid(1.),
                    (x.uv[1] + y.uv[1]) * 0.5,
                ];
                (v.joints, v.weights) = crate::conformal_cut::interpolate_skin(x, y, 0.5);
                mesh.vertices.push(v);
                mesh.vertices.len() as u32 - 1
            })
        });
        mesh.indices.extend([a, d, f, d, b, e, f, e, c, d, e, f]);
    }
}

fn mesh_pair(region: DynamicRegion, hz: usize, level: usize) {
    let (mut assets, skeleton, recipe) = tests::test_fixture(region);
    let cfg = recipe.industrial.dynamics.unwrap();
    let mut projected = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    for _ in 0..level {
        refine(&mut assets.lod0);
    }
    let mut coarse = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    let triangles = assets.lod0.tri_count();
    refine(&mut assets.lod0);
    assert_eq!(assets.lod0.tri_count(), 4 * triangles);
    let mut fine = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    assert!(fine.vert_to_node.starts_with(&coarse.vert_to_node));
    assert!(fine.active_free_vertices() > coarse.active_free_vertices());
    let mut pen = 0_f32;
    for tick in 1..=2 * hz {
        coarse.step(1. / hz as f32);
        fine.step(1. / hz as f32);
        check_finite_state(&coarse);
        check_finite_state(&fine);
        assert!(1000. * coarse.step_penetration < 0.05);
        pen = pen.max(1000. * fine.step_penetration);
        if tick != 9 * hz / 10 && tick != 2 * hz {
            continue;
        }
        let expected = tick as f32 / hz as f32;
        assert!((coarse.time_sec() - expected).abs() < 1e-6);
        assert!((fine.time_sec() - expected).abs() < 1e-6);
        // Sample the refined solution on the original graph, keeping
        // the same compression mask and physical footprint on both meshes.
        let mut sample = |source: &LocalDynamicSolver| {
            for (dst, src) in projected.nodes.iter_mut().zip(&source.nodes) {
                assert_eq!(dst.rest_pos, src.rest_pos);
                assert_eq!(dst.free, src.free);
                dst.pos = src.pos;
                dst.gap = src.gap;
            }
            projected.time_sec = source.time_sec;
            HistoryField::capture("mesh", &projected)
        };
        let a = sample(&coarse);
        let b = sample(&fine);
        let wa = a.wrinkle_rms().unwrap();
        let wb = b.wrinkle_rms().unwrap();
        let delta = b.subtract(&a);
        let dp = delta.position_rms();
        let dw = delta.wrinkle_rms().unwrap();
        println!(
            "mesh,{region:?},{hz},{tick},{},{},{dp:.6},{wa:.6},{wb:.6},{dw:.6},{pen:.6}",
            coarse.active_free_vertices(),
            fine.active_free_vertices()
        );
        assert!(dp.is_finite() && dw.is_finite() && pen < 0.05);
    }
    assert_eq!(coarse.total_substeps as usize, 2 * hz);
    assert_eq!(fine.total_substeps as usize, 2 * hz);
}

#[test]
#[ignore = "offline mesh sensitivity, run in release mode"]
fn mesh_audit() {
    std::thread::scope(|scope| {
        for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
            for hz in [240, 480] {
                scope.spawn(move || mesh_pair(region, hz, 0));
                scope.spawn(move || mesh_pair(region, hz, 1));
            }
        }
    });
}
