use super::*;
use crate::StockingAssetSet;
use reachin_core::{find_preset, industrial::IndustrialSpec};

#[test]
fn reload_changes_only_the_loading_window() {
    let base = find_preset("sheer_20d_black").unwrap().pose;
    for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
        for tick in 0..=1920 {
            let t = tick as f32 / 960.;
            let direct = sequence_pose(&base, region, t);
            let reload = motion_pose(&base, region, t, Loading::Reload);
            let still = motion_pose(&base, region, t, Loading::Stationary);
            assert_eq!(still.0, sequence_pose(&base, region, 0.).0);
            assert_eq!(direct.1, reload.1);
            if t <= 0.25 || t >= 0.85 {
                assert_eq!(direct.0, reload.0);
            }
            if tick == 480 || tick == 576 {
                let amount = reload.0.knee_bend + reload.0.heel_arch;
                let expected = if tick == 480 { 0.6 } else { 0.4 };
                assert!((amount - expected).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn kinematic_control_has_no_memory_at_matched_poses() {
    let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
    let cfg = DynamicConfig::default();
    assert!(!cfg.enabled);
    let sample = |loading| {
        let solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
        let mut fields = Vec::new();
        run_prepared_sequence(&assets, solver, "control", 1. / 60., false, loading, |key, solver| {
            fields.push(HistoryField::capture(key, solver))
        });
        fields
    };
    let direct = sample(Loading::Direct);
    assert_eq!(direct.len(), 4);
    for (a, b) in sample(Loading::Reload).into_iter().zip(&direct) {
        let delta = a.subtract(b);
        assert_eq!(delta.position_rms(), 0.);
        assert_eq!(delta.wrinkle_rms(), Some(0.));
    }
    for (a, b) in sample(Loading::Stationary).into_iter().zip(&direct) {
        let straight = matches!(a.label.as_str(), "extend" | "return_end");
        assert_eq!(a.subtract(b).position_rms() == 0., straight);
    }
}

#[test]
fn history_refinement_compares_fields_before_taking_norms() {
    let field = |sign: f32| HistoryField {
        label: "hold_end".into(),
        time_sec: 1.15,
        positions: vec![Vec3::X * sign * 0.001],
        lifts: vec![sign * 0.002, -sign * 0.002],
    };
    let result = field(1.).compare(&field(-1.), "reload");
    assert_eq!(result.position_rms_mm, 1.);
    assert_eq!(result.position_refinement_rms_mm, 2.);
    assert_eq!(result.wrinkle_rms_mm, Some(2.));
    assert_eq!(result.wrinkle_refinement_rms_mm, Some(4.));
    let mut missing = field(0.);
    missing.lifts.clear();
    assert_eq!(missing.wrinkle_rms(), None);
}

#[test]
fn primitive_contacts_reject_untrusted_body_and_degenerate_welded_faces() {
    let (mut assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
    let cfg = recipe.industrial.dynamics.unwrap();
    let supported = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    assert!(supports_primitive_contacts(&recipe, &assets.body_preview));
    let &[a, b, _] = assets
        .lod0
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .find(|face| {
            face.iter().all(|&i| supported.nodes[supported.vert_to_node[i as usize]].free)
        })
        .expect("reference knee has active faces");
    let duplicate = assets.lod0.vertices.len() as u32;
    assets.lod0.vertices.push(assets.lod0.vertices[a as usize]);
    assets.lod0.indices.extend_from_slice(&[a, duplicate, b]);
    let with_duplicate = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    assert!(!supported.movable_faces.is_empty());
    assert_eq!(with_duplicate.movable_faces, supported.movable_faces);

    let mut external = recipe.clone();
    external.body_mesh_path = Some("external.obj".into());
    assert!(!supports_primitive_contacts(&external, &assets.body_preview));
    let fallback = LocalDynamicSolver::new(&assets, &skeleton, &external, cfg);
    assert!(fallback.movable_faces.is_empty());

    let mut reversed = assets.body_preview.clone();
    for triangle in reversed.indices.as_chunks_mut::<3>().0 {
        triangle.swap(0, 1);
    }
    assert!(!supports_primitive_contacts(&recipe, &reversed));
    assets.body_preview.indices.truncate(assets.body_preview.indices.len() - 3);
    assert!(!supports_primitive_contacts(&recipe, &assets.body_preview));
    let fallback = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    assert!(fallback.movable_faces.is_empty());
}

#[test]
fn primitive_witness_finds_crossings_between_projected_corners() {
    let skin = [Vec3::ZERO, Vec3::X, Vec3::Y];
    let garment = [
        Vec3::new(-0.4, 0.3, -0.2),
        Vec3::new(1.5, 0.3, 0.3),
        Vec3::new(0.4, 1.4, 0.2),
    ];
    let (depth, normal, bary) = face_contact_witness(garment, skin).unwrap();
    assert!(depth > 0.09);
    assert_eq!(normal, Vec3::Z);
    assert!(bary.min_element() >= 0.);
    assert!((bary.element_sum() - 1.).abs() < 1e-6);
    let point = garment[0] * bary.x + garment[1] * bary.y + garment[2] * bary.z;
    assert!(point.x >= -1e-6 && point.y >= -1e-6 && point.x + point.y <= 1. + 1e-6);
    assert!((point.z + depth).abs() < 1e-6);
    for translation in [3. * Vec3::X, Vec3::Z, -Vec3::Z] {
        assert!(face_contact_witness(garment.map(|p| p + translation), skin).is_none());
    }
}

#[test]
fn contact_reactions_obey_the_coulomb_cone() {
    let h = Mat3::from_cols(Vec3::new(3., 1., 0.), Vec3::new(1., 2., 0.), Vec3::Z);
    let normal = Vec3::Y;
    let free = Vec3::new(0., -0.002, 0.);
    for mu in [0., 0.35, 1.] {
        let step = contact_step(h, h.inverse(), free, Vec3::ZERO, normal, mu);
        let reaction = h * (step - free);
        assert!(step.y.abs() < 1e-8 && reaction.y > 0.);
        if mu == 1. {
            assert_eq!(step, Vec3::ZERO);
        } else {
            assert!((reaction.x.abs() / reaction.y - 0.85 * mu).abs() < 1e-5);
        }
    }
}

// Sixteen full sequences are expensive without optimization. Exercise all
// four region/body combinations in the release validation suite.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "run in release mode for the full refinement sweep"
)]
fn trajectory_converges_under_step_halving() {
    for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
        let (assets, skeleton, recipe) = test_fixture(region);
        let bundled = reachin_body::BodySource::BUNDLED_DEFAULT.load().unwrap();
        let imported = crate::generate_stocking_assets_for_body(&recipe, bundled.as_ref());
        for (mesh, rig) in [(&assets, &skeleton), (&imported, bundled.skeleton())] {
            let cfg = recipe.industrial.dynamics.unwrap();
            let run =
                |hz: f32| run_sequence(mesh, rig, &recipe, cfg, "refinement", 1. / hz, false);
            let mut coarse = run(120.);
            let mut previous = f32::INFINITY;
            for hz in [240., 480., 960.] {
                let fine = run(hz);
                let pair = compare_refinement(&coarse, &fine).unwrap();
                assert_eq!(pair.fine_hz, hz as u32);
                assert!(pair.marker_samples > 0);
                assert!(pair.trajectory_rms_mm < previous, "{region:?}: {pair:?}");
                assert!(fine.metrics.worst_penetration_mm < 0.05);
                if hz == 960. {
                    assert!(pair.trajectory_rms_mm < 0.1, "{pair:?}");
                    assert!(pair.peak_slip_delta_mm < 0.1, "{pair:?}");
                    assert!(pair.wrinkle_delta_mm < 0.05, "{pair:?}");
                    assert!(pair.return_residual_delta_mm < 0.05, "{pair:?}");
                }
                previous = pair.trajectory_rms_mm;
                coarse = fine;
            }
        }
    }
}

pub(super) fn test_fixture(region: DynamicRegion) -> (StockingAssetSet, Skeleton, Recipe) {
    use std::sync::OnceLock;
    static KNEE: OnceLock<(StockingAssetSet, Skeleton, Recipe)> = OnceLock::new();
    static ANKLE: OnceLock<(StockingAssetSet, Skeleton, Recipe)> = OnceLock::new();
    let build = || {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        let mut spec =
            IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
        spec.dynamics = Some(DynamicConfig {
            enabled: true,
            region,
            ..DynamicConfig::default()
        });
        recipe.industrial = spec;
        let body = reachin_body::BodySource::BUNDLED_DEFAULT.load().unwrap();
        let skeleton = body.skeleton().clone();
        let assets = crate::generate_stocking_assets_for_body(&recipe, body.as_ref());
        (assets, skeleton, recipe)
    };
    match region {
        DynamicRegion::Knee => KNEE.get_or_init(build).clone(),
        DynamicRegion::Ankle => ANKLE.get_or_init(build).clone(),
    }
}

#[test]
fn shared_edges_keep_material_axes_and_unloading_history() {
    for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
        let (assets, skeleton, recipe) = test_fixture(region);
        let cfg = recipe.industrial.dynamics.unwrap();
        let mut solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
        let edges = &mut solver.stretch_edges;
        for axis in [0, 1] {
            assert!(edges.iter().filter(|e| e.weights[axis] > 0.85).count() > edges.len() / 20);
        }
        assert!(edges.iter().any(|e| e.weights.min_element() > 0.01));
        let p = solver.profile.as_ref().unwrap();
        let edge = edges.iter_mut().find(|e| e.weights.x > 0.85).unwrap();
        let len = edge.rest_len * 1.2;
        let elastic = edge.force(Some(p), len, false);
        StretchEdge::advance(edge.history.as_mut().unwrap(), p, [0.8, 0.]);
        assert!(edge.force(Some(p), len, true) < elastic);
        assert_eq!(edge.force(Some(p), len, false), elastic);
    }
}

#[test]
fn normal_motion_and_uniform_lift_are_not_slip_or_wrinkles() {
    let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
    let cfg = recipe.industrial.dynamics.unwrap();
    let mut solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    let i = solver.markers[0].node;
    let p = solver.nodes[i].pos;
    let normal = solver.find_closest_skin(p).unwrap().normal;
    solver.nodes[i].pos += normal * 0.005;
    solver.measure_contact(i, false);
    assert!(solver.nodes[i].slip < 1e-6);
    solver.nodes[i].pos += normal.any_orthonormal_vector() * 0.003;
    solver.measure_contact(i, false);
    assert!((solver.nodes[i].slip - 0.003).abs() < 1e-6);
    for n in &mut solver.nodes {
        n.gap = 0.005;
    }
    assert!(
        solver
            .summarize("uniform", MotionPhase::Extend)
            .compression_wrinkle_max_mm
            < 1e-4
    );

    solver.reset();
    for _ in 0..15 {
        solver.step(0.061);
    }
    for n in solver.nodes.iter().filter(|n| n.free) {
        let hit = solver.closest_skin(n.pos, true).unwrap();
        let depth = (SKIN_OFFSET_M - (n.pos - hit.point).dot(hit.normal)).max(0.);
        assert_eq!(n.penetration, depth);
        assert!(depth <= solver.step_penetration);
    }
    while solver.time_sec() < SEQUENCE_DURATION_SEC {
        solver.step(0.061);
    }
    assert_eq!(solver.time_sec(), 2.);
}

#[test]
fn dynamic_sequence_produces_keyframes_and_marker_slip() {
    let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
    let cfg = recipe.industrial.dynamics.unwrap();
    let a = run_sequence(&assets, &skeleton, &recipe, cfg, "a", 1.0 / 60.0, true);
    let b = run_sequence(&assets, &skeleton, &recipe, cfg, "b", 1.0 / 60.0, false);

    assert_eq!(a.metrics.keyframes.len(), 4);
    assert!(a.metrics.keyframes[0].mean_slip_mm < 0.05);
    assert_eq!(a.keyframes_stocking.len(), 4);
    assert!(a.metrics.active_free_vertices > 20);
    assert!(
        a.metrics.worst_penetration_mm < 1.0,
        "pen={}",
        a.metrics.worst_penetration_mm
    );
    assert!(
        a.metrics.peak_max_slip_mm > 0.05,
        "slip={}",
        a.metrics.peak_max_slip_mm
    );
    assert!(
        a.metrics.peak_compression_wrinkle_mm > 0.05,
        "wrinkle={}",
        a.metrics.peak_compression_wrinkle_mm
    );
    // Deterministic replay must match bit-for-bit.
    assert_eq!(
        a.metrics.peak_max_slip_mm.to_bits(),
        b.metrics.peak_max_slip_mm.to_bits()
    );
    assert_eq!(
        a.metrics.return_residual_mean_mm.to_bits(),
        b.metrics.return_residual_mean_mm.to_bits()
    );
}

#[test]
fn friction_hysteresis_and_damping_have_distinct_effects() {
    let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
    let base = recipe.industrial.dynamics.unwrap();
    let run = |friction, hysteresis, damping| {
        let mut cfg = base;
        cfg.friction = friction;
        cfg.hysteresis = hysteresis;
        cfg.damping = damping;
        run_sequence(&assets, &skeleton, &recipe, cfg, "run", 1.0 / 60.0, false).metrics
    };

    let low = run(0.05, true, 0.02);
    let high = run(0.65, true, 0.02);
    let elastic = run(0.05, false, 0.02);
    let undamped = run(0.05, true, 0.0);

    assert!(
        (low.return_residual_mean_mm - high.return_residual_mean_mm).abs() > 1e-4
            || (low.peak_max_slip_mm - high.peak_max_slip_mm).abs() > 1e-3,
        "friction did not affect slip/residual: low={low:?} high={high:?}"
    );
    assert!(
        (low.return_residual_mean_mm - elastic.return_residual_mean_mm).abs() > 1e-4
            || (low.peak_compression_wrinkle_mm - elastic.peak_compression_wrinkle_mm).abs()
                > 1e-4,
        "hysteresis did not affect unloading response: hyst={low:?} elastic={elastic:?}"
    );
    assert!(
        (low.peak_max_slip_mm - undamped.peak_max_slip_mm).abs() > 1e-4
            || (low.return_residual_mean_mm - undamped.return_residual_mean_mm).abs() > 1e-4,
        "damping did not affect dynamics: damped={low:?} undamped={undamped:?}"
    );
}

#[test]
fn timestep_stability_and_reset_reliability() {
    let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
    let cfg = recipe.industrial.dynamics.unwrap();
    let dt60 = run_sequence(&assets, &skeleton, &recipe, cfg, "60", 1.0 / 60.0, false).metrics;
    let out120 = run_sequence(&assets, &skeleton, &recipe, cfg, "120", 1.0 / 120.0, false);
    let out240 = run_sequence(&assets, &skeleton, &recipe, cfg, "240", 1.0 / 240.0, false);
    let pair = compare_refinement(&out120, &out240).unwrap();
    assert_eq!(pair.marker_samples, 240 * 6);
    assert!(pair.trajectory_rms_mm < 1.);
    let dt120 = out120.metrics;
    let dt240 = out240.metrics;
    assert_eq!(dt60.total_substeps, 240);
    assert_eq!(dt120.total_substeps, 240);
    assert_eq!(dt240.total_substeps, 480);
    let mut fine = LocalDynamicSolver::new(
        &assets,
        &skeleton,
        &recipe,
        DynamicConfig { substeps: 8, ..cfg },
    );
    fine.step(1. / 15.);
    assert_eq!(fine.total_substeps, 32);
    fine.reset();
    assert_eq!(fine.total_substeps, 0);
    assert!(dt60.worst_penetration_mm.is_finite() && dt60.worst_penetration_mm < 1.0);
    assert!(dt120.worst_penetration_mm.is_finite() && dt120.worst_penetration_mm < 1.0);
    assert!(dt240.worst_penetration_mm.is_finite() && dt240.worst_penetration_mm < 1.0);
    assert!(
        (dt60.peak_max_slip_mm - dt120.peak_max_slip_mm).abs() < 1.0,
        "dt60={} vs dt120={}",
        dt60.peak_max_slip_mm,
        dt120.peak_max_slip_mm
    );
    assert!(
        (dt60.peak_max_slip_mm - dt240.peak_max_slip_mm).abs() < 2.0,
        "dt60={} vs dt240={}",
        dt60.peak_max_slip_mm,
        dt240.peak_max_slip_mm
    );

    let mut solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
    for _ in 0..30 {
        solver.step(1.0 / 60.0);
    }
    let mid1 = solver.sample_markers(solver.time_sec(), MotionPhase::Flex);
    solver.reset();
    assert_eq!(solver.time_sec(), 0.0);
    for _ in 0..30 {
        solver.step(1.0 / 60.0);
    }
    let mid2 = solver.sample_markers(solver.time_sec(), MotionPhase::Flex);
    assert_eq!(mid1, mid2);
}

#[test]
fn ankle_region_sequence_and_disabled_fallback() {
    let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Ankle);
    let mut cfg = recipe.industrial.dynamics.unwrap();
    let out = run_sequence(&assets, &skeleton, &recipe, cfg, "ankle", 1.0 / 60.0, false);
    assert!(out.metrics.active_free_vertices > 20);
    assert!(out.metrics.worst_penetration_mm < 1.0);

    cfg.enabled = false;
    let off = run_sequence(&assets, &skeleton, &recipe, cfg, "off", 1.0 / 60.0, false);
    assert!(!off.metrics.enabled);
    assert!(off.markers.iter().any(|m| m.slip_mm > 0.));
    assert!(off.markers.iter().all(|m| m.slip_mm.is_finite()));
    assert_eq!(off.metrics.return_residual_mean_mm, 0.0);
}
