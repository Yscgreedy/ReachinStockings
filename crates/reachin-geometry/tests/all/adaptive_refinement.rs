use std::f32::consts::TAU;

use glam::Vec3;
use reachin_body::{BodySource, pose::evaluate_pose};
use reachin_core::{
    BuiltinMannequin, CutType, PoseParams, PosePreset, Recipe, StockingSilhouette,
    adaptive_refinement::{
        AdaptiveMetricWeights, AdaptivePriorityMultipliers, AdaptiveRefinementConfig,
    },
    render_budget::RenderTriangleCount,
    strain::Reference,
};
use reachin_geometry::{
    GarmentVertex, GeneratedMesh,
    adaptive_subdivision::{
        AdaptiveSignalInputs, AdaptiveSubdivisionPlan, compare_fixed_budget,
    },
    attribute_consistency::{
        MaterialPartition, audit_adaptive_mesh_quality, audit_endpoint_parity,
        audit_refinement_strain, classify_lod0_faces, transfer_partitions_refinement,
    },
    generate_stocking_assets_with_provenance,
    render_subdivision::{SubdivisionLimits, build_fitted_surface_mask},
    style_topology::inspect_refinement_style_topology,
};

fn make_cylinder(radius: f32, height: f32, segs: usize, rings: usize) -> GeneratedMesh {
    let mut vertices = Vec::with_capacity((rings + 1) * (segs + 1));
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let y = v * height;
        for s in 0..=segs {
            let u = s as f32 / segs as f32;
            let theta = u * TAU;
            let (ct, st) = (theta.cos(), theta.sin());
            vertices.push(GarmentVertex {
                position: [radius * ct, y, radius * st],
                normal: [ct, 0.0, st],
                tangent: [-st, 0.0, ct, 1.0],
                uv: [u, v],
                stretch: 1.0,
                s_param: 0.1 + 0.5 * v,
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            });
        }
    }
    let stride = segs + 1;
    let mut indices = Vec::with_capacity(rings * segs * 6);
    for r in 0..rings {
        for s in 0..segs {
            let a = (r * stride + s) as u32;
            let b = (r * stride + s + 1) as u32;
            let c = ((r + 1) * stride + s + 1) as u32;
            let d = ((r + 1) * stride + s) as u32;
            indices.extend_from_slice(&[a, d, b, b, d, c]);
        }
    }
    GeneratedMesh {
        name: "synthetic_cylinder".into(),
        vertices,
        quads: Vec::new(),
        indices,
        squish_morph_deltas: Vec::new(),
    }
}

fn default_config(target: usize, max_level: u8, contact_reconstruct: bool) -> AdaptiveRefinementConfig {
    AdaptiveRefinementConfig {
        target_triangles: RenderTriangleCount::try_from(target as u32).unwrap(),
        max_level,
        weights: AdaptiveMetricWeights::default(),
        zone_multipliers: AdaptivePriorityMultipliers::default(),
        contact_reconstruct,
    }
}

fn assert_same_mesh_bytes(a: &GeneratedMesh, b: &GeneratedMesh) {
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.quads, b.quads);
    assert_eq!(
        bytemuck::cast_slice::<GarmentVertex, u8>(&a.vertices),
        bytemuck::cast_slice::<GarmentVertex, u8>(&b.vertices),
    );
}

#[test]
fn analytic_cylinder_adaptive_contact_beats_uniform_linear() {
    let body = make_cylinder(0.050, 0.40, 64, 16);
    let source = make_cylinder(0.052, 0.40, 12, 6);
    let silhouette = StockingSilhouette {
        cut_type: CutType::KneeHigh,
        s_end: 0.6,
        open_toe: true,
        ..StockingSilhouette::default()
    };

    let target = source.tri_count() * 4;
    let config = default_config(target, 2, true);
    let report = compare_fixed_budget(
        &source,
        &body,
        &config,
        &[],
        None,
        &silhouette,
        None,
        None,
        SubdivisionLimits::default(),
    )
    .unwrap();

    let uniform = report
        .variants
        .iter()
        .find(|v| v.name == "uniform_linear")
        .unwrap();
    assert_eq!(uniform.triangles, source.tri_count() * 4);
    let adaptive_contact = report
        .variants
        .iter()
        .find(|v| v.name == "adaptive_contact_reconstruct")
        .unwrap();
    assert!(adaptive_contact.triangles <= target);
    assert!(adaptive_contact.max_physical_level_delta <= 1);
    assert_eq!(adaptive_contact.t_junction_count, 0);
    assert_eq!(adaptive_contact.nonmanifold_edges, 0);

    let baseline = &report.variants[0].common_source;
    assert_eq!(baseline.probe_count, 3 * source.tri_count());
    assert_eq!(adaptive_contact.common_source.probe_count, baseline.probe_count);
    assert_eq!(adaptive_contact.common_source.source_area_m2, baseline.source_area_m2);
    assert!(uniform.common_source.source_displacement_rms_mm < 0.001);
    assert!(adaptive_contact.common_source.source_displacement_rms_mm > 0.001);

    // Measure true contour error against the ideal r=0.052 m cylinder surface.
    let target_r = 0.052_f64;
    let radial_rms_mm = |mesh: &GeneratedMesh| -> f64 {
        let faces = mesh.indices.as_chunks::<3>().0;
        let sum_sq: f64 = faces
            .iter()
            .map(|tri| {
                let c = tri
                    .iter()
                    .map(|&i| Vec3::from_array(mesh.vertices[i as usize].position).as_dvec3())
                    .fold(glam::DVec3::ZERO, |a, b| a + b)
                    / 3.0;
                let err_mm = ((c.x * c.x + c.z * c.z).sqrt() - target_r) * 1000.0;
                err_mm * err_mm
            })
            .sum();
        (sum_sq / faces.len() as f64).sqrt()
    };
    let fitted = vec![true; source.tri_count()];
    let uplan = reachin_geometry::render_subdivision::LinearSubdivisionPlan::new(
        &source.indices,
        source.vertex_count(),
        1,
        SubdivisionLimits::default(),
    )
    .unwrap();
    let (u_linear, _) = uplan.apply_pair(&source, None).unwrap();
    let inputs = AdaptiveSignalInputs {
        body_collider: Some(&body),
        contact_gap_m: None,
        representative_posed_meshes: &[],
        external_face_strain: None,
        strain_reference: None,
        silhouette: &silhouette,
        toe_cap_faces: None,
    };
    let (aplan, _, _) =
        AdaptiveSubdivisionPlan::build(&source, &config, &inputs, SubdivisionLimits::default())
            .unwrap();
    let a_contact = aplan.reconstruct_contact(&source, &body, &fitted).unwrap();
    let u_err = radial_rms_mm(&u_linear);
    let a_err = radial_rms_mm(&a_contact.mesh);
    assert!(
        a_err < u_err,
        "adaptive+contact radial RMS {a_err:.4} mm should beat uniform linear {u_err:.4} mm"
    );
    assert!(a_contact.report.gap_rms_after_m <= a_contact.report.gap_rms_before_m);
}

#[test]
fn bundled_mannequins_weight_toggling_and_geometry_only_mode() {
    for mannequin in [
        BuiltinMannequin::Cc0FemaleStandard,
        BuiltinMannequin::Cc0FemaleGeneric,
    ] {
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        recipe.silhouette.cut_type = CutType::ThighHigh;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::ThighHigh);
        let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());

        let target = assets.lod0.tri_count() * 2;
        let geom_cfg = AdaptiveRefinementConfig {
            target_triangles: RenderTriangleCount::try_from(target as u32).unwrap(),
            max_level: 2,
            weights: AdaptiveMetricWeights::geometry_only(),
            zone_multipliers: AdaptivePriorityMultipliers::default(),
            contact_reconstruct: false,
        };
        let geom_inputs = AdaptiveSignalInputs {
            body_collider: Some(&assets.body_preview),
            contact_gap_m: None,
            representative_posed_meshes: &[],
            external_face_strain: None,
            strain_reference: None,
            silhouette: &recipe.silhouette,
            toe_cap_faces: Some(&provenance.lod0_toe_cap_faces),
        };
        let (plan, map, report) = AdaptiveSubdivisionPlan::build(
            &assets.lod0,
            &geom_cfg,
            &geom_inputs,
            SubdivisionLimits::default(),
        )
        .unwrap();
        assert!(!map.used_strain_input);
        assert!(map.used_contact_input);
        assert!(report.actual_triangles <= target);
        assert!(plan.physical_adjacency_max_level_delta() <= 1);
        assert!(map.faces.iter().all(|f| f.strain_norm >= 0.0 && f.combined_error.is_finite()));

        // All-zero weights must produce a strict level-0 baseline with zero_signal shortfall.
        let zero_cfg = AdaptiveRefinementConfig {
            weights: AdaptiveMetricWeights {
                curvature: 0.0,
                contact: 0.0,
                strain: 0.0,
            },
            ..geom_cfg
        };
        let (zplan, zmap, zreport) = AdaptiveSubdivisionPlan::build(
            &assets.lod0,
            &zero_cfg,
            &geom_inputs,
            SubdivisionLimits::default(),
        )
        .unwrap();
        assert_eq!(zplan.denominator(), 1);
        assert_eq!(zreport.actual_triangles, assets.lod0.tri_count());
        assert_eq!(
            zreport.shortfall,
            Some(reachin_core::adaptive_refinement::AdaptiveBudgetShortfall::ZeroSignal)
        );
        assert!(zmap.faces.iter().all(|f| f.combined_error == 0.0 && f.assigned_level == 0));

        // Disabling contact & curvature leaves only strain; with no strain inputs, stays level 0.
        let strain_only_cfg = AdaptiveRefinementConfig {
            weights: AdaptiveMetricWeights {
                curvature: 0.0,
                contact: 0.0,
                strain: 1.0,
            },
            ..geom_cfg
        };
        let (_, _, sreport) = AdaptiveSubdivisionPlan::build(
            &assets.lod0,
            &strain_only_cfg,
            &geom_inputs,
            SubdivisionLimits::default(),
        )
        .unwrap();
        assert_eq!(sreport.actual_triangles, assets.lod0.tri_count());
    }
}

#[test]
fn priority_zones_receive_higher_density_and_pass_quality_audits() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::ThighHigh;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::ThighHigh);
    let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());

    let target = assets.lod0.tri_count() * 2;
    let config = default_config(target, 2, false);
    let inputs = AdaptiveSignalInputs {
        body_collider: Some(&assets.body_preview),
        contact_gap_m: None,
        representative_posed_meshes: &[],
        external_face_strain: None,
        strain_reference: Reference::from_recipe(&recipe),
        silhouette: &recipe.silhouette,
        toe_cap_faces: Some(&provenance.lod0_toe_cap_faces),
    };
    let (plan, map, report) = AdaptiveSubdivisionPlan::build(
        &assets.lod0,
        &config,
        &inputs,
        SubdivisionLimits::default(),
    )
    .unwrap();
    assert!(report.actual_triangles <= target);
    assert!(report.max_level_used >= 1);
    assert!(report.green_transition_faces > 0, "{report:?}");
    assert!(plan.physical_adjacency_max_level_delta() <= 1);

    let (refined, _) = plan.apply_pair(&assets.lod0, None).unwrap();
    let uplan = reachin_geometry::render_subdivision::LinearSubdivisionPlan::new(
        &assets.lod0.indices,
        assets.lod0.vertex_count(),
        1,
        SubdivisionLimits::default(),
    )
    .unwrap();
    let (urefined, _) = uplan.apply_pair(&assets.lod0, None).unwrap();
    let uquality =
        audit_adaptive_mesh_quality(&assets.lod0, &urefined, uplan.reference_triangles()).unwrap();
    let quality =
        audit_adaptive_mesh_quality(&assets.lod0, &refined, plan.reference_triangles()).unwrap();
    assert_eq!(uquality.t_junction_count, 0, "uniform: {uquality:?}");
    assert_eq!(quality.t_junction_count, 0, "adaptive: {quality:?}");
    assert_eq!(quality.nonmanifold_edges, 0, "{quality:?}");
    assert_eq!(quality.flipped_or_collapsed_faces, 0, "{quality:?}");
    assert_eq!(quality.sliver_triangles, 0, "{quality:?}");
    assert!(quality.is_valid(), "{quality:?}");
    assert_eq!(quality.nonmanifold_edges, 0, "{quality:?}");
    assert_eq!(quality.flipped_or_collapsed_faces, 0, "{quality:?}");
    assert_eq!(quality.sliver_triangles, 0, "{quality:?}");

    if let Some(strain_ref) = Reference::from_recipe(&recipe) {
        let strain_audit = audit_refinement_strain(
            &assets.lod0,
            &refined,
            plan.reference_triangles(),
            plan.denominator(),
            strain_ref,
        )
        .unwrap();
        assert!(strain_audit.max_s_param_diff <= 1e-4, "{strain_audit:?}");
    }

    // Priority transition zones should have higher average assigned level than default shaft/calf.
    let (mut prio_sum, mut prio_n) = (0.0_f64, 0usize);
    let (mut def_sum, mut def_n) = (0.0_f64, 0usize);
    for sample in &map.faces {
        if sample.is_transition_zone {
            prio_sum += f64::from(sample.assigned_level);
            prio_n += 1;
        } else {
            def_sum += f64::from(sample.assigned_level);
            def_n += 1;
        }
    }
    assert!(prio_n > 0 && def_n > 0);
    let prio_mean = prio_sum / prio_n as f64;
    let def_mean = def_sum / def_n as f64;
    assert!(
        prio_mean >= def_mean,
        "expected transition zones mean level ({prio_mean:.3}) >= default ({def_mean:.3})"
    );

    // Deterministic reproducibility.
    let (plan_b, _, report_b) = AdaptiveSubdivisionPlan::build(
        &assets.lod0,
        &config,
        &inputs,
        SubdivisionLimits::default(),
    )
    .unwrap();
    let (refined_b, _) = plan_b.apply_pair(&assets.lod0, None).unwrap();
    assert_eq!(report, report_b);
    assert_same_mesh_bytes(&refined, &refined_b);
}

#[test]
fn style_topology_passes_all_cuts_and_open_toe() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    for (cut, open_toe) in [
        (CutType::Pantyhose, false),
        (CutType::ThighHigh, false),
        (CutType::ThighHigh, true),
        (CutType::KneeHigh, false),
    ] {
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
        recipe.silhouette.cut_type = cut;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
        recipe.silhouette.open_toe = open_toe;
        let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());

        let target = assets.lod0.tri_count() * 2;
        let config = default_config(target, 2, false);
        let inputs = AdaptiveSignalInputs {
            body_collider: Some(&assets.body_preview),
            contact_gap_m: None,
            representative_posed_meshes: &[],
            external_face_strain: None,
            strain_reference: None,
            silhouette: &recipe.silhouette,
            toe_cap_faces: Some(&provenance.lod0_toe_cap_faces),
        };
        let (plan, _, _) = AdaptiveSubdivisionPlan::build(
            &assets.lod0,
            &config,
            &inputs,
            SubdivisionLimits::default(),
        )
        .unwrap();
        let (refined, _) = plan.apply_pair(&assets.lod0, None).unwrap();
        let topo = inspect_refinement_style_topology(
            &assets.lod0,
            &refined,
            plan.reference_triangles(),
            plan.denominator(),
            &recipe.silhouette,
        )
        .unwrap();
        assert!(
            topo.matches_style(),
            "{cut:?} open_toe={open_toe}: {topo:?}"
        );

        let lod0_parts = classify_lod0_faces(
            &assets.lod0,
            &recipe.silhouette,
            Some(&provenance.lod0_toe_cap_faces),
        );
        let fine_parts =
            transfer_partitions_refinement(&lod0_parts, plan.reference_triangles()).unwrap();
        assert_eq!(fine_parts.len(), refined.tri_count());
    }
}

#[test]
fn paired_squish_endpoints_and_cross_frame_poses_are_invariant() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let skeleton = body.skeleton();
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::ThighHigh;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::ThighHigh);
    recipe.silhouette.thigh_squish = 0.5;
    let (squished, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());

    let mut rel_recipe = recipe.clone();
    rel_recipe.silhouette.thigh_squish = 0.0;
    let (released, _) = generate_stocking_assets_with_provenance(&rel_recipe, body.as_ref());

    let target = squished.lod0.tri_count() * 2;
    let config = default_config(target, 2, false);
    let inputs = AdaptiveSignalInputs {
        body_collider: Some(&squished.body_preview),
        contact_gap_m: None,
        representative_posed_meshes: &[],
        external_face_strain: None,
        strain_reference: None,
        silhouette: &recipe.silhouette,
        toe_cap_faces: Some(&provenance.lod0_toe_cap_faces),
    };
    let (plan, _, _) = AdaptiveSubdivisionPlan::build(
        &squished.lod0,
        &config,
        &inputs,
        SubdivisionLimits::default(),
    )
    .unwrap();
    let (fine_sq, fine_rel) = plan.apply_pair(&squished.lod0, Some(&released.lod0)).unwrap();
    let fine_rel = fine_rel.unwrap();
    let parity = audit_endpoint_parity(&fine_sq, &fine_rel);
    assert!(parity.is_valid(), "{parity:?}");

    let poses: Vec<PoseParams> = [
        PosePreset::APose,
        PosePreset::Squat,
        PosePreset::SeatedCrossed,
        PosePreset::HighHeel,
    ]
    .into_iter()
    .map(|preset| PoseParams {
        preset,
        ..PoseParams::default()
    })
    .collect();
    // Smoke-check evaluate_pose + full comparison report cross-frame check.
    let _ = evaluate_pose(skeleton, &poses[0], 0.0);
    let report = compare_fixed_budget(
        &squished.lod0,
        &squished.body_preview,
        &config,
        &[],
        Reference::from_recipe(&recipe),
        &recipe.silhouette,
        Some(&provenance.lod0_toe_cap_faces),
        Some((skeleton, &poses)),
        SubdivisionLimits::default(),
    )
    .unwrap();
    let xframe = report.cross_frame_check.expect("cross_frame_check present");
    assert_eq!(xframe.poses_checked, 4);
    assert!(xframe.all_indices_identical);
    assert!(xframe.all_vertex_counts_identical);
    assert!(xframe.all_seams_valid, "{xframe:?}");
    assert!(xframe.seam_witnesses_checked > 0, "{xframe:?}");
}

#[test]
fn contact_reconstruction_locks_protected_faces() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::ThighHigh;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::ThighHigh);
    let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());

    let fitted = build_fitted_surface_mask(
        &assets.lod0,
        &recipe.silhouette,
        Some(&provenance.lod0_toe_cap_faces),
    );
    let lod0_parts = classify_lod0_faces(
        &assets.lod0,
        &recipe.silhouette,
        Some(&provenance.lod0_toe_cap_faces),
    );
    let target = assets.lod0.tri_count() * 2;
    let config = default_config(target, 2, true);
    let inputs = AdaptiveSignalInputs {
        body_collider: Some(&assets.body_preview),
        contact_gap_m: None,
        representative_posed_meshes: &[],
        external_face_strain: None,
        strain_reference: None,
        silhouette: &recipe.silhouette,
        toe_cap_faces: Some(&provenance.lod0_toe_cap_faces),
    };
    let (plan, _, _) = AdaptiveSubdivisionPlan::build(
        &assets.lod0,
        &config,
        &inputs,
        SubdivisionLimits::default(),
    )
    .unwrap();
    let (linear, _) = plan.apply_pair(&assets.lod0, None).unwrap();
    let surface = plan
        .reconstruct_contact(&assets.lod0, &assets.body_preview, &fitted)
        .unwrap();
    assert!(
        surface.report.gap_rms_after_m <= surface.report.gap_rms_before_m + 1e-6,
        "{:?}",
        surface.report
    );
    // Protected ToeBox / Welt faces must not move a single bit.
    for (tri, r) in surface
        .mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(plan.reference_triangles())
    {
        let part = lod0_parts[r.source_triangle as usize];
        if matches!(part, MaterialPartition::ToeBox | MaterialPartition::Welt) {
            for &vi in tri {
                let a = Vec3::from_array(linear.vertices[vi as usize].position);
                let b = Vec3::from_array(surface.mesh.vertices[vi as usize].position);
                assert_eq!(
                    a.to_array().map(f32::to_bits),
                    b.to_array().map(f32::to_bits),
                    "protected {part:?} vertex {vi} moved"
                );
            }
        }
    }
}

fn fixture_mesh(positions: &[[f32; 3]], uv: &[[f32; 2]], indices: &[u32]) -> GeneratedMesh {
    assert_eq!(positions.len(), uv.len());
    GeneratedMesh {
        name: "adaptive_witness_fixture".into(),
        vertices: positions
            .iter()
            .zip(uv)
            .map(|(&position, &uv)| GarmentVertex {
                position,
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv,
                stretch: 1.0,
                s_param: uv[1],
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            })
            .collect(),
        quads: Vec::new(),
        indices: indices.to_vec(),
        squish_morph_deltas: Vec::new(),
    }
}

fn split_edge_fixture(left: [f32; 3], right: [f32; 3]) -> GeneratedMesh {
    fixture_mesh(
        &[
            left,
            [left[0], left[1] + 0.04, left[2]],
            [-0.04, 0.01, 0.0],
            [right[0], right[1] + 0.04, right[2]],
            right,
            [0.04, 0.01, 0.0],
        ],
        &[[0.375, 0.125], [0.4375, 0.625], [0.0625, 0.25],
          [0.625, 0.625], [0.5625, 0.125], [0.9375, 0.25]],
        &[0, 1, 2, 3, 4, 5],
    )
}

#[test]
fn physical_tolerance_grades_true_cross_cell_seams_without_welding_the_chart() {
    let silhouette = StockingSilhouette::default();
    let config = AdaptiveRefinementConfig {
        weights: AdaptiveMetricWeights { curvature: 0.0, contact: 0.0, strain: 1.0 },
        ..default_config(6, 1, false)
    };
    let inputs = AdaptiveSignalInputs {
        body_collider: None,
        contact_gap_m: None,
        representative_posed_meshes: &[],
        external_face_strain: Some(&[1.0, 0.0]),
        strain_reference: None,
        silhouette: &silhouette,
        toe_cap_faces: None,
    };
    // Straddle both the old rounded-grid boundary and the current floor cells.
    for (left, right) in [(0.49e-6, 0.51e-6), (0.99e-6, 1.01e-6)] {
        let source = split_edge_fixture([left, 0.0, 0.0], [right, 0.0, 0.0]);
        let (plan, _, report) =
            AdaptiveSubdivisionPlan::build(&source, &config, &inputs, SubdivisionLimits::default())
                .unwrap();
        assert_eq!(plan.face_levels(), &[1, 0]);
        assert_eq!(report.actual_triangles, 6);
        assert_eq!(report.green_transition_faces, 1);
        let (fine, _) = plan.apply_pair(&source, None).unwrap();
        assert_eq!(fine.vertex_count(), 10); // separate edge midpoint in each chart
        assert_eq!(
            audit_adaptive_mesh_quality(&source, &fine, plan.reference_triangles())
                .unwrap().t_junction_count,
            0,
        );

        let reference = Reference { metres: [0.08, 0.08], frequency: [8.0, 8.0] };
        let check = |mesh: &GeneratedMesh| {
            audit_refinement_strain(
                &source, mesh, plan.reference_triangles(), plan.denominator(), reference,
            ).unwrap()
        };
        let a = check(&fine);
        assert_eq!(a.triangles_checked, 6);
        for d in [a.max_hoop_diff, a.max_axial_diff, a.max_shear_diff, a.max_area_diff] {
            assert!(d <= 1e-4, "{a:?}");
        }
        let mut changed = fine;
        changed.vertices[0].position[0] += 0.004;
        let a = check(&changed);
        assert_eq!(a.triangles_checked, 6);
        assert!(a.max_hoop_diff.max(a.max_axial_diff).max(a.max_shear_diff).max(a.max_area_diff) > 1e-3,
                "{a:?}");
    }

    // The old rounded cell calls these diagonally separated copies neighbors.
    let source = split_edge_fixture([0.49e-6; 3], [-0.49e-6; 3]);
    let (plan, _, report) =
        AdaptiveSubdivisionPlan::build(&source, &config, &inputs, SubdivisionLimits::default())
            .unwrap();
    assert_eq!(plan.face_levels(), &[1, 0]);
    assert_eq!(report.actual_triangles, 5);
    assert_eq!(report.green_transition_faces, 0);
}

#[test]
fn fixed_budget_benchmark_measures_t_junction_on_coarse_baseline() {
    let source = fixture_mesh(
        &[[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.1, 0.1, 0.0],
          [0.0, 0.1, 0.0], [0.05, 0.05, 0.0]],
        &[[0.125, 0.125], [0.875, 0.125], [0.875, 0.875], [0.125, 0.875], [0.5, 0.5]],
        &[0, 1, 4, 4, 1, 2, 0, 2, 3],
    );
    let mut body = source.clone();
    for v in &mut body.vertices {
        v.position[2] -= 0.002;
    }
    let result = compare_fixed_budget(
        &source, &body, &default_config(3, 1, false), &[], None,
        &StockingSilhouette::default(), None, None, SubdivisionLimits::default(),
    ).unwrap();
    let coarse = &result.variants[0];
    assert_eq!(coarse.name, "coarse_1x");
    assert_eq!(coarse.t_junction_count, 1);
    assert!(!coarse.style_topology_matches);
}

#[test]
fn geometric_quality_audit_bounds_large_coordinate_span_and_invalid_indices() {
    let source = fixture_mesh(
        &[[0.0, 0.0, 0.0], [100_000.0, 0.0, 0.0], [100_000.0, 100_000.0, 0.0],
          [0.0, 100_000.0, 0.0], [50_000.0, 50_000.0, 0.0]],
        &[[0.125, 0.125], [0.875, 0.125], [0.875, 0.875], [0.125, 0.875], [0.5, 0.5]],
        &[0, 1, 4, 4, 1, 2, 0, 2, 3],
    );
    let plan = reachin_geometry::render_subdivision::LinearSubdivisionPlan::new(
        &source.indices, source.vertex_count(), 0, SubdivisionLimits::default(),
    ).unwrap();
    let refs = plan.reference_triangles();
    assert_eq!(audit_adaptive_mesh_quality(&source, &source, refs).unwrap().t_junction_count, 1);
    let mut invalid = source.clone();
    invalid.indices[0] = source.vertex_count() as u32;
    assert!(audit_adaptive_mesh_quality(&invalid, &source, refs).is_err());
    assert!(audit_adaptive_mesh_quality(&source, &invalid, refs).is_err());
}
