use super::*;
use super::audit::audit_render_budgets;
use crate::dynamics::LocalDynamicSolver;
use crate::generate_stocking_assets_with_provenance;
use crate::render_subdivision::SubdivisionLimits;
use reachin_body::BodySource;
use reachin_core::{
    CutType,
    dynamics::{DecoupledMotionScenario, SurfaceContactSummary},
    find_preset,
    industrial::IndustrialSpec,
};

fn test_recipe(open_toe: bool) -> Recipe {
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    let mut spec =
        IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
    spec.dynamics = Some(DynamicConfig {
        enabled: true,
        ..DynamicConfig::default()
    });
    recipe.industrial = spec;
    recipe.silhouette.cut_type = CutType::ThighHigh;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::ThighHigh);
    recipe.silhouette.open_toe = open_toe;
    recipe
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "full 4-scenario decoupled dynamics audit; run in release mode"
)]
fn decoupled_audit_all_scenarios_invariant_and_continuous() {
    let recipe = test_recipe(false);
    let max_level = if cfg!(debug_assertions) { 1 } else { 2 };
    let report =
        run_decoupled_dynamics_audit(&recipe, "sheer_20d_black", 1.0 / 16.0, max_level)
            .unwrap();
    assert_eq!(report.scenarios.len(), 4);
    for scenario in &report.scenarios {
        assert!(
            scenario.trajectory_invariant_across_budgets,
            "{:?} trajectory diverged",
            scenario.scenario
        );
        assert!(
            scenario.timestep_invariant_across_budgets,
            "{:?} substeps diverged",
            scenario.scenario
        );
        assert!(
            scenario.mid_sequence_switch_invariant,
            "{:?} mid-sequence switch diverged",
            scenario.scenario
        );
        assert_eq!(scenario.budgets.len(), (max_level + 1) as usize);
        assert!(scenario.budgets[0].same_mesh_path);
        assert!(!scenario.budgets[1].same_mesh_path);
        if max_level >= 2 {
            assert!(!scenario.budgets[2].same_mesh_path);
        }
        for b in &scenario.budgets {
            assert!(!b.fallback_triggered, "{:?} {}: {:?}", scenario.scenario, b.budget_label, b.warnings);
            assert!(b.fallback.is_none());
            assert_eq!(b.adjacent_topology_switches, 0);
            assert_eq!(b.adjacent_frame_samples, (scenario.frames - 1) * b.render_vertices);
            assert_eq!(b.contact_sampled_frames, 4);
            if !b.same_mesh_path {
                assert!(b.matched_budget_samples > 0);
            }
            assert!(b.binding_memory_bytes > 0);
            assert!(b.max_seam_gap_mm < 1e-3, "{:?} {}: seam {}", scenario.scenario, b.budget_label, b.max_seam_gap_mm);
            assert!(b.max_matched_budget_diff_mm < 1e-3);
            assert_eq!(b.degenerate_physical_faces, 0);
            assert_eq!(b.folded_render_faces, 0);
            if scenario.scenario == DecoupledMotionScenario::Stationary {
                assert!(
                    b.max_adjacent_frame_displacement_mm < 0.05,
                    "Stationary {}: adj={}",
                    b.budget_label,
                    b.max_adjacent_frame_displacement_mm
                );
            }
        }
    }
}

#[test]
fn audit_recovers_from_refined_fallback_without_mixing_topologies() {
    let recipe = test_recipe(true);
    let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
    let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
    let physical = &assets.lod0;
    let solver = LocalDynamicSolver::new(
        &assets,
        body.skeleton(),
        &recipe,
        recipe.industrial.dynamics.unwrap(),
    );
    let normal = solver.capture_physical_frame(physical).unwrap();
    let mut collapsed = normal.clone();
    let [a, b, c] = collapsed.indices.as_chunks::<3>().0[0].map(|i| i as usize);
    collapsed.positions[b] = collapsed.positions[a];
    collapsed.positions[c] = collapsed.positions[a];
    let bindings: Vec<_> = (0..=2)
        .map(|level| {
            RenderSurfaceBinding::bind_subdivision(
                physical,
                level,
                Some(&provenance.lod0_toe_cap_faces),
                None,
            )
            .unwrap()
        })
        .collect();
    let decliners: Vec<_> = bindings[1..]
        .iter()
        .map(|b| {
            let mut mesh = b.rest_template().clone();
            b.transfer_frame(&collapsed, &mut mesh).unwrap().diagnostics
        })
        .collect();
    let surface = solver.posed_body_surface().expect("actual body surface");
    let report = audit_render_budgets(
        &bindings,
        physical,
        &[normal.clone(), collapsed, normal],
        &[None, Some(surface), None],
    )
    .unwrap();

    let coarse = &report[0];
    assert!(!coarse.fallback_triggered);
    assert_eq!(coarse.contact_sampled_frames, 1);
    let counts = coarse.peak_render_surface_contacts;
    assert_eq!(
        counts.active_band.triangles + counts.transition.triangles + counts.pinned.triangles,
        physical.tri_count()
    );
    for (level, refined) in report.iter().enumerate().skip(1) {
        let fallback = refined.fallback.as_ref().expect("one rejected refined frame");
        let failed = &decliners[level - 1];
        assert!(refined.fallback_triggered);
        assert_eq!(fallback.frames, 1);
        assert_eq!(fallback.render_vertices, physical.vertex_count());
        assert_eq!(fallback.render_triangles, physical.tri_count());
        assert_eq!(fallback.contact_sampled_frames, 1);
        assert_eq!(fallback.peak_render_surface_contacts, counts);
        assert_eq!(refined.contact_sampled_frames, 0);
        assert_eq!(refined.peak_render_surface_contacts, SurfaceContactSummary::default());
        assert_eq!(refined.render_triangles, physical.tri_count() << (2 * level));
        assert!(failed.degenerate_physical_faces > 0);
        assert_eq!(refined.degenerate_physical_faces, failed.degenerate_physical_faces);
        assert_eq!(refined.folded_render_faces, failed.folded_render_faces);
        assert!(refined.warnings.iter().any(|w| w.contains("degenerate physical triangle(s)")));
        assert_eq!(refined.adjacent_topology_switches, 2);
        assert_eq!(
            refined.adjacent_frame_samples,
            bindings[level].matched_vertex_pairs(&bindings[0]).len()
                + bindings[0].matched_vertex_pairs(&bindings[level]).len()
        );
        assert!(refined.adjacent_frame_samples > 0);
        assert!(refined.max_adjacent_frame_displacement_mm.is_finite());

        let first_and_last = 2 * bindings[level - 1].matched_vertex_pairs(&bindings[level]).len();
        // Both budgets emitted the exact 1x topology for the middle frame.
        assert_eq!(refined.matched_budget_samples, first_and_last + physical.vertex_count());
        assert!(refined.max_matched_budget_diff_mm < 1e-3);
    }
}

#[test]
fn rest_detail_binding_preserves_offsets_and_rejects_bad_seams_or_toe_bridge() {
    let recipe = test_recipe(false);
    let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
    let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
    let src = &assets.lod0;
    let plan =
        LinearSubdivisionPlan::new(&src.indices, src.vertex_count(), 1, SubdivisionLimits::default())
            .unwrap();
    let (linear, _) = plan.apply_pair(src, None).unwrap();

    // 1. Compatible small interior normal offset succeeds and tracks cleanly.
    let mut details: Vec<[f32; 3]> = linear.vertices.iter().map(|v| v.position).collect();
    let toe_face = provenance.lod0_toe_cap_faces.iter().position(|&t| t).unwrap();
    let mut toe_vert = None;
    let mut standard_vert = None;
    let binding_plain = RenderSurfaceBinding::bind_subdivision(
        src,
        1,
        Some(&provenance.lod0_toe_cap_faces),
        None,
    )
    .unwrap();
    for (vi, b) in binding_plain.bindings().iter().enumerate() {
        if b.zone == BindingZone::ClosedToeBridge && toe_vert.is_none() {
            toe_vert = Some(vi);
        }
        if b.zone == BindingZone::Standard
            && vi >= src.vertex_count()
            && b.barycentric.iter().filter(|&&w| w > 0.0).count() >= 2
            && standard_vert.is_none()
        {
            standard_vert = Some(vi);
        }
    }
    let sv = standard_vert.unwrap();
    let sv_tri = src.indices.as_chunks::<3>().0[binding_plain.bindings()[sv].source_triangle as usize];
    let [pa, pb, pc] = sv_tri.map(|i| Vec3::from_array(src.vertices[i as usize].position));
    let n = (pb - pa).cross(pc - pa).normalize();
    details[sv] = (Vec3::from_array(details[sv]) + n * 0.0005).to_array();
    let detailed_binding = RenderSurfaceBinding::bind_subdivision(
        src,
        1,
        Some(&provenance.lod0_toe_cap_faces),
        Some(&details),
    )
    .unwrap();
    assert!(detailed_binding.bindings()[sv].normal_offset_m.abs() > 0.0001);

    // 2. Nonzero offset on closed-toe bridge is rejected.
    let tv = toe_vert.unwrap();
    let mut toe_bad = linear.vertices.iter().map(|v| v.position).collect::<Vec<_>>();
    toe_bad[tv][1] += 0.0005;
    let err = RenderSurfaceBinding::bind_subdivision(
        src,
        1,
        Some(&provenance.lod0_toe_cap_faces),
        Some(&toe_bad),
    )
    .unwrap_err();
    assert!(
        matches!(err, BindingError::ToeBridgeOffsetViolation { .. }),
        "expected ToeBridgeOffsetViolation for toe face {toe_face}, got {err:?}"
    );

    // 3. Out-of-range normal offset (> 2 mm) is rejected.
    let mut too_far = linear.vertices.iter().map(|v| v.position).collect::<Vec<_>>();
    too_far[sv] = (Vec3::from_array(too_far[sv]) + n * 0.005).to_array();
    let err = RenderSurfaceBinding::bind_subdivision(
        src,
        1,
        Some(&provenance.lod0_toe_cap_faces),
        Some(&too_far),
    )
    .unwrap_err();
    assert!(matches!(err, BindingError::OutOfRangeNormalOffset { .. }), "got {err:?}");

    // 4. Incompatible per-face seam normal offset is rejected.
    let &(sa, sb) = binding_plain.seam_pairs().first().unwrap();
    let sa_tri =
        src.indices.as_chunks::<3>().0[binding_plain.bindings()[sa as usize].source_triangle as usize];
    let [spa, spb, spc] = sa_tri.map(|i| Vec3::from_array(src.vertices[i as usize].position));
    let seam_face_n = (spb - spa).cross(spc - spa).normalize();
    let mut seam_bad = linear.vertices.iter().map(|v| v.position).collect::<Vec<_>>();
    seam_bad[sa as usize] =
        (Vec3::from_array(seam_bad[sa as usize]) + seam_face_n * 0.0005).to_array();
    let err = RenderSurfaceBinding::bind_subdivision(
        src,
        1,
        Some(&provenance.lod0_toe_cap_faces),
        Some(&seam_bad),
    )
    .unwrap_err();
    assert!(
        matches!(err, BindingError::SeamIncompatibility { vertices, .. } if vertices == [sa, sb] || vertices == [sb, sa]),
        "got {err:?}"
    );
}

#[test]
fn folded_child_fallback_preserves_the_failure_reason_and_count() {
    use bytemuck::Zeroable;

    let positions = [[0.0, 0.0, 0.0], [0.01, 0.0, 0.0], [0.0, 0.01, 0.0]];
    let mesh = GeneratedMesh {
        name: "folded child control".into(),
        vertices: positions
            .into_iter()
            .map(|position| crate::GarmentVertex {
                position,
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [position[0], position[1]],
                weights: [1.0, 0.0, 0.0, 0.0],
                ..crate::GarmentVertex::zeroed()
            })
            .collect(),
        quads: Vec::new(),
        indices: vec![0, 1, 2],
        squish_morph_deltas: Vec::new(),
    };
    let frame = PhysicalFrameSnapshot {
        time_sec: 0.0,
        total_substeps: 0,
        indices: mesh.indices.clone(),
        positions: positions.to_vec(),
        gaps_m: vec![0.0; 3],
        penetrations_m: vec![0.0; 3],
        slips_m: vec![0.0; 3],
        strain_metrics: vec![[0.0; 4]; 3],
        free_mask: vec![false; 3],
        state_digest_sha256: String::new(),
    };
    let mut binding = RenderSurfaceBinding::bind_subdivision(&mesh, 1, None, None).unwrap();
    // Move one corner to the opposite edge's endpoint while keeping the
    // physical triangle intact. The corner child reverses its orientation.
    let vertex = &mut binding.bindings_mut_for_test()[0];
    vertex.barycentric_num = [0, 2, 0];
    vertex.barycentric = [0.0, 1.0, 0.0];

    let mut out = binding.rest_template().clone();
    let res = binding.transfer_frame_with_fallback(&frame, &mesh, &mut out).unwrap();
    assert!(res.diagnostics.fallback_to_same_mesh);
    assert_eq!(res.diagnostics.folded_render_faces, 1);
    assert_eq!(res.diagnostics.degenerate_physical_faces, 0);
    assert!(res.diagnostics.warnings.iter().any(|w| w.contains("1 folded render triangle(s)")));
    assert_eq!(out.indices, mesh.indices);
    assert!(out.vertices.iter().map(|v| v.position).eq(positions));
    assert_eq!(res.gaps_m, frame.gaps_m);
}

#[test]
fn mapping_failures_trigger_clean_same_mesh_fallback() {
    let recipe = test_recipe(true);
    let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
    let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
    let solver = LocalDynamicSolver::new(
        &assets,
        body.skeleton(),
        &recipe,
        recipe.industrial.dynamics.unwrap(),
    );
    let frame = solver.capture_physical_frame(&assets.lod0).unwrap();
    let mut binding = RenderSurfaceBinding::bind_subdivision(
        &assets.lod0,
        1,
        Some(&provenance.lod0_toe_cap_faces),
        None,
    )
    .unwrap();
    let mut out = binding.rest_template().clone();

    // 1. Corrupt source_triangle out of range.
    let saved = binding.bindings()[0];
    binding.bindings_mut_for_test()[0].source_triangle = u32::MAX;
    let res = binding.transfer_frame_with_fallback(&frame, &assets.lod0, &mut out).unwrap();
    assert!(res.diagnostics.fallback_to_same_mesh);
    assert!(!res.diagnostics.valid);
    assert_eq!(out.vertices.len(), assets.lod0.vertices.len());
    binding.bindings_mut_for_test()[0] = saved;

    // 2. Corrupt barycentric coordinates.
    binding.bindings_mut_for_test()[0].barycentric = [2.0, 0.0, 0.0];
    let res = binding.transfer_frame_with_fallback(&frame, &assets.lod0, &mut out).unwrap();
    assert!(res.diagnostics.fallback_to_same_mesh);
    binding.bindings_mut_for_test()[0] = saved;

    // 3. Collapsed physical triangle in frame triggers fallback with zero NaNs.
    let mut bad_frame = frame.clone();
    let [a, b, c] = [
        bad_frame.indices[0] as usize,
        bad_frame.indices[1] as usize,
        bad_frame.indices[2] as usize,
    ];
    bad_frame.positions[b] = bad_frame.positions[a];
    bad_frame.positions[c] = bad_frame.positions[a];
    let res = binding.transfer_frame_with_fallback(&bad_frame, &assets.lod0, &mut out).unwrap();
    assert!(res.diagnostics.fallback_to_same_mesh);
    assert!(res.diagnostics.degenerate_physical_faces > 0);
    assert!(out.vertices.iter().all(|v| v.position.iter().all(|x| x.is_finite())));

    // 4. An unusable physical snapshot is rejected without changing the last output.
    let last: Vec<_> = out.vertices.iter().map(|v| v.position).collect();
    let mut mismatched = frame.clone();
    mismatched.positions.pop();
    assert!(matches!(
        binding.transfer_frame_with_fallback(&mismatched, &assets.lod0, &mut out),
        Err(BindingError::IncompatibleFrameTopology)
    ));
    let mut nonfinite = frame;
    nonfinite.positions[0][0] = f32::NAN;
    assert!(matches!(
        binding.transfer_frame_with_fallback(&nonfinite, &assets.lod0, &mut out),
        Err(BindingError::NonFiniteFrameState)
    ));
    assert!(out.vertices.iter().map(|v| v.position).eq(last));
}
