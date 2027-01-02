use glam::Vec3;
use reachin_body::{BodyProfile, BodySource, LegSide, Skeleton, SurfaceSample};
use reachin_core::{BodySurfaceDomain, BuiltinMannequin, CutType, Recipe};
use reachin_geometry::{
    GarmentVertex, GeneratedMesh, StockingAssetSet, generate_stocking_assets_for_body,
    toe_contact::generate_with_toe_contact,
    toe_contact_audit::{
        AuditPose, CALIBRATION_STATUS_UNCALIBRATED_PROXY, FootSideLabel, ToeCapSiteRole,
        ToeDisplacementStatus, ToeSolverParameters, generate_with_toe_contact_audited,
        validate_toe_surface_displacement,
    },
};

fn reference_recipe(mannequin: BuiltinMannequin) -> Recipe {
    let mut r = Recipe::default();
    r.pose.mannequin = mannequin;
    r.silhouette.cut_type = CutType::Pantyhose;
    r.silhouette.s_end = 0.90;
    r.silhouette.thigh_squish = 0.0;
    r.silhouette.open_toe = false;
    r
}

fn assert_meshes_bit_identical(a: &GeneratedMesh, b: &GeneratedMesh) {
    assert_eq!(a.name, b.name);
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.quads, b.quads);
    assert_eq!(a.squish_morph_deltas, b.squish_morph_deltas);
    assert_eq!(a.vertices.len(), b.vertices.len());
    assert_eq!(
        bytemuck::cast_slice::<GarmentVertex, u8>(&a.vertices),
        bytemuck::cast_slice::<GarmentVertex, u8>(&b.vertices)
    );
}

fn assert_asset_sets_bit_identical(a: &StockingAssetSet, b: &StockingAssetSet) {
    assert_meshes_bit_identical(&a.lod0, &b.lod0);
    assert_meshes_bit_identical(&a.lod1, &b.lod1);
    assert_meshes_bit_identical(&a.lod2, &b.lod2);
    assert_meshes_bit_identical(&a.body_preview, &b.body_preview);
}

fn fixture(name: &str, positions: &[[f32; 3]], indices: &[u32]) -> GeneratedMesh {
    let vertices = positions
        .iter()
        .map(|&position| GarmentVertex {
            position,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
            stretch: 1.0,
            s_param: 0.0,
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        })
        .collect();
    GeneratedMesh {
        name: name.into(),
        vertices,
        indices: indices.to_vec(),
        quads: Vec::new(),
        squish_morph_deltas: Vec::new(),
    }
}

fn fixture_mm(name: &str, positions: &[[f32; 3]], indices: &[u32]) -> GeneratedMesh {
    let scaled: Vec<[f32; 3]> = positions
        .iter()
        .map(|p| [p[0] * 0.001, p[1] * 0.001, p[2] * 0.001])
        .collect();
    fixture(name, &scaled, indices)
}

fn far_body_mesh() -> GeneratedMesh {
    fixture(
        "far_body",
        &[[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]],
        &[0, 1, 2],
    )
}

#[test]
fn audited_entry_is_bit_identical_to_generate_with_toe_contact_on_all_bundled_bodies() {
    for mannequin in BuiltinMannequin::ALL {
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let recipe = reference_recipe(mannequin);
        let (plain_assets, plain_fit) = generate_with_toe_contact(&recipe, body.as_ref());
        let (audited_assets, report) = generate_with_toe_contact_audited(&recipe, body.as_ref());

        assert_asset_sets_bit_identical(&plain_assets, &audited_assets);
        assert_eq!(report.fallback, plain_fit.fallback);
        assert_eq!(report.applied, plain_fit.fallback.is_none());
        assert_eq!(report.fit.contacts, plain_fit.contacts);
        assert_eq!(report.fit.spans, plain_fit.spans);
        assert_eq!(report.fit.fixed, plain_fit.fixed);
        assert_eq!(report.fit.pinned, plain_fit.pinned);
        assert_eq!(report.fit.active_passes, plain_fit.active_passes);
        assert_eq!(report.fit.iterations, plain_fit.iterations);
        assert_eq!(
            report.fit.contact_mean_before_m.to_bits(),
            plain_fit.contact_mean_before_m.to_bits()
        );
        assert_eq!(
            report.fit.contact_mean_after_m.to_bits(),
            plain_fit.contact_mean_after_m.to_bits()
        );
        assert_eq!(
            report.fit.max_span_move_m.to_bits(),
            plain_fit.max_span_move_m.to_bits()
        );
        assert_eq!(
            report.parameters.calibration_status,
            CALIBRATION_STATUS_UNCALIBRATED_PROXY
        );
        assert_eq!(report.parameters, ToeSolverParameters::current());

        let serialized = serde_json::to_value(&report).expect("audit report serializes to JSON");
        assert_eq!(
            serialized["parameters"]["calibration_status"],
            CALIBRATION_STATUS_UNCALIBRATED_PROXY
        );
    }
}

#[test]
fn multi_pose_multi_lod_audit_and_target_surface_contract_on_supported_mannequins() {
    let params = ToeSolverParameters::current();
    for mannequin in [
        BuiltinMannequin::Cc0FemaleStandard,
        BuiltinMannequin::Cc0FemaleAthletic,
    ] {
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let recipe = reference_recipe(mannequin);
        let baseline = generate_stocking_assets_for_body(&recipe, body.as_ref());
        let (fitted, report) = generate_with_toe_contact_audited(&recipe, body.as_ref());

        assert!(report.applied, "{mannequin:?} should fit cleanly");
        assert!(report.fallback.is_none());
        assert!(report.solve_ms >= 0.0 && report.solve_ms.is_finite());
        assert!(report.audit_ms >= 0.0 && report.audit_ms.is_finite());

        let contract = report
            .target_surface_contract
            .as_ref()
            .expect("supported mannequin emits target surface contract");

        // Verify per-LOD site classification provenance and reconciliation with ToeFit.
        let lod0_contract = &contract.lods[0];
        assert_eq!(lod0_contract.lod, 0);
        assert_eq!(
            lod0_contract.role_counts_unique_sites.fixed_boundary,
            report.fit.fixed
        );
        assert_eq!(
            lod0_contract.role_counts_unique_sites.pinned_backtrack,
            report.fit.pinned
        );
        assert_eq!(
            lod0_contract.role_counts_unique_sites.total(),
            report.fit.contacts + report.fit.spans + report.fit.fixed
        );
        for (lod_idx, lod_contract) in contract.lods.iter().enumerate() {
            assert_eq!(lod_contract.lod, lod_idx);
            assert!(lod_contract.vertex_count > 0);
            assert!(lod_contract.unique_source_site_count > 0);
            assert_eq!(
                lod_contract.role_counts_vertices.total(),
                lod_contract.vertex_count
            );
            assert_eq!(
                lod_contract.role_counts_unique_sites.total(),
                lod_contract.unique_source_site_count
            );
            assert!(lod_contract.role_counts_unique_sites.contact_core > 0);
            assert!(lod_contract.role_counts_unique_sites.inter_toe_span > 0);
            assert!(lod_contract.role_counts_unique_sites.fixed_boundary > 0);
            for site in &lod_contract.sites {
                if site.role == ToeCapSiteRole::FixedBoundary
                    || site.role == ToeCapSiteRole::PinnedBacktrack
                {
                    assert!(
                        site.travel_m <= 1e-7,
                        "fixed/pinned site moved unexpectedly: {site:?}"
                    );
                }
                if site.role == ToeCapSiteRole::InterToeSpan {
                    assert!(site.travel_m <= params.max_span_move_m + 1e-6);
                }
            }
        }

        // Verify bilateral protected peak-chord provenance.
        assert!(!contract.protected_peak_chords.is_empty());
        let left_chords = contract
            .protected_peak_chords
            .iter()
            .filter(|c| c.side == FootSideLabel::Left)
            .count();
        let right_chords = contract
            .protected_peak_chords
            .iter()
            .filter(|c| c.side == FootSideLabel::Right)
            .count();
        assert!(left_chords >= 1 && right_chords >= 1);
        for chord in &contract.protected_peak_chords {
            assert!(chord.neutral_length_m > 0.0);
            assert!(chord.endpoint_ancestry_counts[0] >= 1);
            assert!(chord.endpoint_ancestry_counts[1] >= 1);
            assert_eq!(chord.verified_pose_count, 6);
        }

        // Verify asymmetric big-toe (medial) vs little-toe (lateral) silhouette preserved.
        for profile in &contract.silhouette_profiles {
            assert!(profile.medial_site_count > 0 && profile.lateral_site_count > 0);
            assert!(
                profile.asymmetry_preserved,
                "{mannequin:?} {:?} asymmetry not preserved: {profile:?}",
                profile.side
            );
            assert!(profile.medial_mean_clearance_after_m < profile.medial_mean_clearance_before_m);
            assert!(
                profile.lateral_mean_clearance_after_m < profile.lateral_mean_clearance_before_m
            );
        }

        // Verify all 6 poses × 3 LODs = 18 audit cells.
        assert_eq!(report.pose_lod_audits.len(), AuditPose::ALL.len() * 3);
        eprintln!(
            "=== AUDIT {mannequin:?} gen={:.2}ms solve={:.2}ms audit={:.2}ms passes={} iters={} pins={} ===",
            report.generation_ms,
            report.solve_ms,
            report.audit_ms,
            report.fit.active_passes,
            report.fit.iterations,
            report.fit.pinned
        );
        for profile in &contract.silhouette_profiles {
            eprintln!(
                "  silhouette {:?}: medial_n={} medial_mean={:.3}->{:.3}mm medial_min={:.3}->{:.3}mm medial_ext={:.3}->{:.3}mm medial_tip_fwd={:.3}->{:.3}mm | lat_n={} lat_mean={:.3}->{:.3}mm lat_min={:.3}->{:.3}mm lat_ext={:.3}->{:.3}mm lat_tip_fwd={:.3}->{:.3}mm | asym_fwd={:.3}->{:.3}mm body_delta={:.3}mm width={:.3}->{:.3}mm preserved={}",
                profile.side,
                profile.medial_site_count,
                profile.medial_mean_clearance_before_m * 1000.0,
                profile.medial_mean_clearance_after_m * 1000.0,
                profile.medial_min_clearance_before_m * 1000.0,
                profile.medial_min_clearance_after_m * 1000.0,
                profile.medial_extent_before_m * 1000.0,
                profile.medial_extent_after_m * 1000.0,
                profile.medial_tip_forward_before_m * 1000.0,
                profile.medial_tip_forward_after_m * 1000.0,
                profile.lateral_site_count,
                profile.lateral_mean_clearance_before_m * 1000.0,
                profile.lateral_mean_clearance_after_m * 1000.0,
                profile.lateral_min_clearance_before_m * 1000.0,
                profile.lateral_min_clearance_after_m * 1000.0,
                profile.lateral_extent_before_m * 1000.0,
                profile.lateral_extent_after_m * 1000.0,
                profile.lateral_tip_forward_before_m * 1000.0,
                profile.lateral_tip_forward_after_m * 1000.0,
                profile.tip_forward_asymmetry_before_m * 1000.0,
                profile.tip_forward_asymmetry_after_m * 1000.0,
                profile.body_medial_vs_lateral_peak_forward_delta_m * 1000.0,
                profile.width_before_m * 1000.0,
                profile.width_after_m * 1000.0,
                profile.asymmetry_preserved
            );
        }
        eprintln!(
            "  chords: left={} right={} total={} ancestry={:?}",
            left_chords,
            right_chords,
            contract.protected_peak_chords.len(),
            contract
                .protected_peak_chords
                .iter()
                .map(|c| (c.side, c.chord_index, c.endpoint_ancestry_counts, (c.neutral_length_m * 1000.0 * 100.0).round() / 100.0))
                .collect::<Vec<_>>()
        );
        for lod_c in &contract.lods {
            eprintln!(
                "  lod{} contract: verts={} unique={} roles_unique={:?}",
                lod_c.lod,
                lod_c.vertex_count,
                lod_c.unique_source_site_count,
                lod_c.role_counts_unique_sites
            );
        }
        for cell in &report.pose_lod_audits {
            eprintln!(
                "  {:14} LOD{} core_n={} mean={:.3}->{:.3} p50={:.3}->{:.3} p95={:.3}->{:.3} span_mean={:.3} span_max={:.3} chord={:.3}->{:.3} skin={:.3}->{:.3} body_hit={}->{} self_hit={}->{} unch_body={} unch_self={} flip={} area=[{:.3},{:.3}] solve={:.2}ms audit={:.2}ms",
                cell.pose.label(),
                cell.lod,
                cell.contact_core_site_count,
                cell.contact_gap_before_mean_m * 1000.0,
                cell.contact_gap_after_mean_m * 1000.0,
                cell.contact_gap_before_p50_m * 1000.0,
                cell.contact_gap_after_p50_m * 1000.0,
                cell.contact_gap_before_p95_m * 1000.0,
                cell.contact_gap_after_p95_m * 1000.0,
                cell.span_travel_mean_m * 1000.0,
                cell.span_travel_max_m * 1000.0,
                cell.min_chord_clearance_before_m * 1000.0,
                cell.min_chord_clearance_after_m * 1000.0,
                cell.sampled_min_skin_clearance_before_m.unwrap() * 1000.0,
                cell.sampled_min_skin_clearance_after_m.unwrap() * 1000.0,
                cell.triangle_body_intersections_before,
                cell.triangle_body_intersections_after,
                cell.final_incident_self_intersections_before,
                cell.final_incident_self_intersections_after,
                cell.unchanged_cap_body_intersections,
                cell.unchanged_cap_self_intersections,
                cell.flipped_or_collapsed_faces,
                cell.min_area_ratio,
                cell.max_area_ratio,
                cell.solve_ms,
                cell.audit_ms
            );

            assert!(cell.contact_core_site_count > 0);
            assert!(
                cell.contact_gap_after_mean_m < cell.contact_gap_before_mean_m,
                "{mannequin:?} {:?} LOD{} contact mean did not improve",
                cell.pose,
                cell.lod
            );
            assert_eq!(
                cell.triangle_body_intersections_after, 0,
                "{mannequin:?} {:?} LOD{} body intersection after fit",
                cell.pose, cell.lod
            );
            assert_eq!(
                cell.final_incident_self_intersections_after, 0,
                "{mannequin:?} {:?} LOD{} self-intersection after fit",
                cell.pose, cell.lod
            );
            assert_eq!(
                cell.flipped_or_collapsed_faces, 0,
                "{mannequin:?} {:?} LOD{} flipped/collapsed face",
                cell.pose, cell.lod
            );
            assert!(
                cell.min_chord_clearance_after_m >= params.chord_clearance_m - 1e-6,
                "{mannequin:?} {:?} LOD{} chord clearance {:.6} < 0.0006",
                cell.pose,
                cell.lod,
                cell.min_chord_clearance_after_m
            );
            assert!(
                cell.span_travel_max_m <= params.max_span_move_m + 1e-6,
                "{mannequin:?} {:?} LOD{} span travel {:.6} > 0.0016",
                cell.pose,
                cell.lod,
                cell.span_travel_max_m
            );
            assert!(
                cell.sampled_min_skin_clearance_after_m.unwrap() >= params.min_skin_clearance_m - 1e-6
            );
            assert!(cell.min_projected_area_ratio >= params.min_projected_area_ratio - 1e-6);
            assert!(cell.max_area_ratio <= params.max_area_ratio + 1e-6);
            assert!(cell.min_normal_cos >= params.min_normal_cos - 1e-6);
        }

        // Cross-check reusable #121 validator directly on the fitted neutral LOD0/1/2 meshes.
        let neutral_chords = contract.neutral_peak_chords();
        for (old_lod, new_lod) in [
            (&baseline.lod0, &fitted.lod0),
            (&baseline.lod1, &fitted.lod1),
            (&baseline.lod2, &fitted.lod2),
        ] {
            let check = validate_toe_surface_displacement(
                old_lod,
                new_lod,
                &fitted.body_preview,
                &neutral_chords,
                params.min_skin_clearance_m,
                params.chord_clearance_m,
            )
            .expect("validator accepts actual fitted LOD pair");
            assert!(
                check.passes_displacement_guards(),
                "actual fitted LOD failed validator: {check:?}"
            );
            assert!(check.changed_triangles > 0);
            assert!(
                check.sampled_min_skin_clearance_m.unwrap() >= params.min_skin_clearance_m - 1e-6
            );
            assert!(check.min_chord_clearance_m.unwrap() >= params.chord_clearance_m - 1e-6);
        }
    }
}

#[test]
fn generic_mannequin_and_open_toe_fallback_are_bit_identical_to_baseline() {
    // 1. Generic mannequin (unsupported distal transition / witnesses)
    let generic_body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleGeneric)
        .load()
        .unwrap();
    let generic_recipe = reference_recipe(BuiltinMannequin::Cc0FemaleGeneric);
    let generic_baseline = generate_stocking_assets_for_body(&generic_recipe, generic_body.as_ref());
    let (generic_out, generic_report) =
        generate_with_toe_contact_audited(&generic_recipe, generic_body.as_ref());
    assert!(!generic_report.applied);
    assert_eq!(
        generic_report.fallback,
        Some("missing reliable bilateral transition or distal witnesses")
    );
    assert!(generic_report.target_surface_contract.is_none());
    assert!(generic_report.pose_lod_audits.is_empty());
    assert_asset_sets_bit_identical(&generic_baseline, &generic_out);
    eprintln!(
        "=== AUDIT Generic fallback={:?} gen={:.2}ms solve={:.2}ms audit={:.2}ms ===",
        generic_report.fallback,
        generic_report.generation_ms,
        generic_report.solve_ms,
        generic_report.audit_ms
    );

    // 2. Open-toe on Standard mannequin
    let standard_body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let mut open_recipe = reference_recipe(BuiltinMannequin::Cc0FemaleStandard);
    open_recipe.silhouette.open_toe = true;
    let open_baseline = generate_stocking_assets_for_body(&open_recipe, standard_body.as_ref());
    let (open_out, open_report) =
        generate_with_toe_contact_audited(&open_recipe, standard_body.as_ref());
    assert!(!open_report.applied);
    assert_eq!(open_report.fallback, Some("no bilateral closed cap"));
    assert!(open_report.target_surface_contract.is_none());
    assert!(open_report.pose_lod_audits.is_empty());
    assert_asset_sets_bit_identical(&open_baseline, &open_out);
}

#[test]
fn validator_negative_control_cleft_collapse_violating_peak_chord() {
    let old = fixture_mm(
        "cap_old",
        &[[0.0, 0.0, 2.0], [10.0, 0.0, 2.0], [5.0, 10.0, 2.0]],
        &[0, 1, 2],
    );
    // Rigid inward dip toward a protected peak chord at z = 0.0 leaves only 0.2 mm (< 0.6 mm).
    let collapsed = fixture_mm(
        "cap_cleft_collapse",
        &[[0.0, 0.0, 0.2], [10.0, 0.0, 0.2], [5.0, 10.0, 0.2]],
        &[0, 1, 2],
    );
    let safe_move = fixture_mm(
        "cap_safe",
        &[[0.0, 0.0, 1.2], [10.0, 0.0, 1.2], [5.0, 10.0, 1.2]],
        &[0, 1, 2],
    );
    let body = far_body_mesh();
    let peak_chords = [[[0.002, 0.003, 0.0], [0.008, 0.003, 0.0]]];

    let bad = validate_toe_surface_displacement(
        &old,
        &collapsed,
        &body,
        &peak_chords,
        0.0001,
        0.0006,
    )
    .expect("valid inputs evaluate guards");
    assert!(!bad.passes_displacement_guards());
    assert_eq!(bad.orientation_violations, 0);
    assert_eq!(bad.area_or_normal_violations, 0);
    assert_eq!(bad.skin_clearance_violations, 0);
    assert_eq!(bad.self_intersection_violations, 0);
    assert!(bad.peak_chord_violations > 0);
    assert!(bad.final_chord_violations > 0);
    assert!(bad.min_chord_clearance_m.unwrap() < 0.0006);
    assert_eq!(bad.blocked_vertices, vec![0, 1, 2]);

    let good = validate_toe_surface_displacement(
        &old,
        &safe_move,
        &body,
        &peak_chords,
        0.0001,
        0.0006,
    )
    .expect("valid inputs evaluate guards");
    assert!(
        good.passes_displacement_guards(),
        "clear displacement should pass: {good:?}"
    );
    assert!(good.min_chord_clearance_m.unwrap() >= 0.0006);
}

#[test]
fn validator_negative_control_midpath_simultaneous_skin_collision() {
    let old = fixture_mm(
        "start",
        &[
            [0.0, 0.0, 0.0],
            [15.0, 0.0, 0.0],
            [0.0, 18.0, 0.0],
            [15.0, -18.0, 0.0],
        ],
        &[0, 1, 2, 1, 0, 3],
    );
    let new = fixture_mm(
        "end",
        &[
            [0.0, 0.8, 2.0],
            [15.0, -0.8, 2.0],
            [0.0, 18.0, 2.0],
            [15.0, -18.0, 2.0],
        ],
        &old.indices,
    );
    let obstacle = fixture_mm(
        "midpath_skin_obstacle",
        &[[7.49, -0.01, 1.0], [7.51, -0.01, 1.0], [7.5, 0.02, 1.0]],
        &[0, 1, 2],
    );

    let bad = validate_toe_surface_displacement(&old, &new, &obstacle, &[], 0.0001, 0.0006)
        .expect("valid inputs evaluate guards");
    assert!(!bad.passes_displacement_guards());
    assert_eq!(bad.orientation_violations, 0);
    assert_eq!(bad.area_or_normal_violations, 0);
    assert_eq!(bad.peak_chord_violations, 0);
    assert_eq!(bad.self_intersection_violations, 0);
    assert_eq!(bad.skin_clearance_violations, 2);
    assert_eq!(bad.blocked_vertices, vec![0, 1, 2, 3]);

    // Shift obstacle 3 mm past end plane: same motion must now pass cleanly.
    let clear_obstacle = fixture_mm(
        "clear_skin_obstacle",
        &[[7.49, -0.01, 4.0], [7.51, -0.01, 4.0], [7.5, 0.02, 4.0]],
        &[0, 1, 2],
    );
    let good = validate_toe_surface_displacement(&old, &new, &clear_obstacle, &[], 0.0001, 0.0006)
        .expect("valid inputs evaluate guards");
    assert!(
        good.passes_displacement_guards(),
        "shifted obstacle should pass: {good:?}"
    );
}

#[test]
fn validator_negative_control_incident_shared_vertex_self_overlap() {
    let old = fixture_mm(
        "fan_start",
        &[
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 1.0, 0.0],
            [10.0, 1.1, 0.0],
            [10.0, 2.1, 0.0],
        ],
        &[0, 1, 2, 0, 3, 4],
    );
    let overlap = fixture_mm(
        "fan_overlap",
        &[
            [0.0, 0.0, 0.0],
            [10.0, 0.5, 0.0],
            [10.0, 1.5, 0.0],
            [10.0, 1.1, 0.0],
            [10.0, 2.1, 0.0],
        ],
        &old.indices,
    );
    let body = far_body_mesh();

    let bad = validate_toe_surface_displacement(&old, &overlap, &body, &[], 0.0001, 0.0006)
        .expect("valid inputs evaluate guards");
    assert!(!bad.passes_displacement_guards());
    assert_eq!(bad.orientation_violations, 0);
    assert_eq!(bad.area_or_normal_violations, 0);
    assert_eq!(bad.skin_clearance_violations, 0);
    assert_eq!(bad.peak_chord_violations, 0);
    assert_eq!(bad.self_intersection_violations, 1);
    assert_eq!(bad.blocked_vertices, vec![0, 1, 2]);
}

#[test]
fn validator_negative_control_flipped_and_collapsed_triangles() {
    let body = far_body_mesh();
    let old = fixture_mm(
        "tri_old",
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
        &[0, 1, 2],
    );

    // 1. Mid-path simultaneous collapse where endpoint normals still agree in sign.
    let mid_collapse = fixture_mm(
        "tri_mid_collapse",
        &[[0.0, 0.0, 0.0], [-10.0, 0.0, 0.0], [0.0, -10.0, 0.0]],
        &[0, 1, 2],
    );
    let res_mid =
        validate_toe_surface_displacement(&old, &mid_collapse, &body, &[], 0.0001, 0.0006)
            .expect("valid domain");
    assert!(!res_mid.passes_displacement_guards());
    assert_eq!(res_mid.orientation_violations, 1);
    assert_eq!(res_mid.blocked_vertices, vec![0, 1, 2]);

    // 2. Direct endpoint inversion (flipped face).
    let flipped = fixture_mm(
        "tri_flipped",
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, -10.0, 0.0]],
        &[0, 1, 2],
    );
    let res_flip = validate_toe_surface_displacement(&old, &flipped, &body, &[], 0.0001, 0.0006)
        .expect("valid domain");
    assert!(!res_flip.passes_displacement_guards());
    assert_eq!(res_flip.orientation_violations, 1);

    // 3. Collinear zero-area collapse at endpoint (distinct vertex positions).
    let collinear = fixture_mm(
        "tri_collinear",
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 0.0, 0.0]],
        &[0, 1, 2],
    );
    let res_col = validate_toe_surface_displacement(&old, &collinear, &body, &[], 0.0001, 0.0006)
        .expect("valid domain");
    assert!(!res_col.passes_displacement_guards());
    assert_eq!(res_col.orientation_violations, 1);
}

type PreviewMeshData = (Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>);

struct SyntheticUnsupportedBody {
    inner: std::sync::Arc<dyn BodyProfile + Send + Sync>,
    override_preview: Option<PreviewMeshData>,
}

impl BodySurfaceDomain for SyntheticUnsupportedBody {
    fn domain_id(&self) -> &'static str {
        self.inner.domain_id()
    }

    fn arc_range(&self) -> (f32, f32) {
        self.inner.arc_range()
    }
}

impl BodyProfile for SyntheticUnsupportedBody {
    fn skeleton(&self) -> &Skeleton {
        self.inner.skeleton()
    }

    fn sample_leg(
        &self,
        side: LegSide,
        s: f32,
        theta: f32,
        squish_s_end: Option<f32>,
        squish_strength: f32,
    ) -> SurfaceSample {
        self.inner
            .sample_leg(side, s, theta, squish_s_end, squish_strength)
    }

    fn preview_mesh_override(&self) -> Option<PreviewMeshData> {
        self.override_preview.clone()
    }
}

fn synthetic_cylinder_pair_preview() -> PreviewMeshData {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    let segs = 12usize;
    let rings = 6usize;
    for side_x in [0.10f32, -0.10f32] {
        let base = positions.len() as u32;
        for r in 0..=rings {
            let y = 0.02 + 0.14 * (r as f32 / rings as f32);
            for k in 0..segs {
                let a = std::f32::consts::TAU * (k as f32 / segs as f32);
                let nx = a.cos();
                let nz = a.sin();
                positions.push(Vec3::new(side_x + 0.04 * nx, y, 0.04 * nz));
                normals.push(Vec3::new(nx, 0.0, nz));
            }
        }
        for r in 0..rings {
            for k in 0..segs {
                let next = (k + 1) % segs;
                let a = base + (r * segs + k) as u32;
                let b = base + (r * segs + next) as u32;
                let c = base + ((r + 1) * segs + k) as u32;
                let d = base + ((r + 1) * segs + next) as u32;
                indices.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
    }
    let count = positions.len();
    (
        positions,
        normals,
        indices,
        vec![[0; 4]; count],
        vec![[1.0, 0.0, 0.0, 0.0]; count],
    )
}

#[test]
fn synthetic_invalid_and_unsupported_body_inputs_fail_closed() {
    // 1. Validator fail-closed on structurally invalid body/mesh/margin inputs.
    let valid_tri = fixture_mm(
        "tri",
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
        &[0, 1, 2],
    );
    let empty_body = fixture("empty", &[], &[]);
    assert!(
        validate_toe_surface_displacement(&valid_tri, &valid_tri, &empty_body, &[], 0.0001, 0.0006)
            .is_err()
    );

    let nan_body = fixture(
        "nan",
        &[[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        &[0, 1, 2],
    );
    assert!(
        validate_toe_surface_displacement(&valid_tri, &valid_tri, &nan_body, &[], 0.0001, 0.0006)
            .is_err()
    );

    let oob_body = fixture("oob", &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]], &[0, 1, 9]);
    assert!(
        validate_toe_surface_displacement(&valid_tri, &valid_tri, &oob_body, &[], 0.0001, 0.0006)
            .is_err()
    );

    let degenerate_body = fixture(
        "degenerate",
        &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        &[0, 1, 2],
    );
    assert!(
        validate_toe_surface_displacement(
            &valid_tri,
            &valid_tri,
            &degenerate_body,
            &[],
            0.0001,
            0.0006
        )
        .is_err()
    );

    let far = far_body_mesh();
    assert!(
        validate_toe_surface_displacement(&valid_tri, &valid_tri, &far, &[], -0.001, 0.0006)
            .is_err()
    );
    assert!(
        validate_toe_surface_displacement(&valid_tri, &valid_tri, &far, &[], 0.0001, f64::NAN)
            .is_err()
    );
    assert!(
        validate_toe_surface_displacement(
            &valid_tri,
            &valid_tri,
            &far,
            &[[[f64::NAN, 0.0, 0.0], [0.0, 0.0, 0.0]]],
            0.0001,
            0.0006
        )
        .is_err()
    );

    // 2. Audited generator fail-closed on synthetic unsupported cylinder-pair body.
    let base_body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let unsupported = SyntheticUnsupportedBody {
        inner: base_body,
        override_preview: Some(synthetic_cylinder_pair_preview()),
    };
    let recipe = reference_recipe(BuiltinMannequin::Cc0FemaleStandard);
    let baseline = generate_stocking_assets_for_body(&recipe, &unsupported);
    let (out, report) = generate_with_toe_contact_audited(&recipe, &unsupported);
    assert!(!report.applied);
    assert!(report.fallback.is_some());
    assert!(report.target_surface_contract.is_none());
    assert!(report.pose_lod_audits.is_empty());
    assert_asset_sets_bit_identical(&baseline, &out);

    // 3. Audited generator fail-closed on synthetic body with invalid NaN preview mesh.
    let base_body_2 = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let invalid_body = SyntheticUnsupportedBody {
        inner: base_body_2,
        override_preview: Some((
            vec![Vec3::NAN, Vec3::X, Vec3::Y],
            vec![Vec3::Z; 3],
            vec![0, 1, 2],
            vec![[0; 4]; 3],
            vec![[1.0, 0.0, 0.0, 0.0]; 3],
        )),
    };
    let baseline_invalid = generate_stocking_assets_for_body(&recipe, &invalid_body);
    let (out_invalid, report_invalid) = generate_with_toe_contact_audited(&recipe, &invalid_body);
    assert!(!report_invalid.applied);
    assert!(report_invalid.fallback.is_some());
    assert!(report_invalid.target_surface_contract.is_none());
    assert!(report_invalid.pose_lod_audits.is_empty());
    assert_asset_sets_bit_identical(&baseline_invalid, &out_invalid);
}

#[test]
fn validator_negative_controls_seam_split_and_area_distortion() {
    let body = far_body_mesh();

    // 1. Splitting a duplicated UV seam vertex must fail closed with Err.
    let seam_old = fixture_mm(
        "seam_old",
        &[
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 0.0, 0.0], // UV seam copy of vertex 1
            [10.0, 10.0, 0.0],
        ],
        &[0, 1, 2, 2, 3, 4],
    );
    let seam_torn = fixture_mm(
        "seam_torn",
        &[
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 1.0],
            [0.0, 10.0, 0.0],
            [10.0, 0.0, 0.0], // seam copy left behind -> torn seam
            [10.0, 10.0, 0.0],
        ],
        &seam_old.indices,
    );
    assert!(
        validate_toe_surface_displacement(&seam_old, &seam_torn, &body, &[], 0.0001, 0.0006)
            .is_err()
    );

    // 2. Excessive area stretch (> 1.2x) without flipping must trigger area_or_normal_violations.
    let tri_old = fixture_mm(
        "stretch_old",
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
        &[0, 1, 2],
    );
    let tri_stretched = fixture_mm(
        "stretch_new",
        &[[0.0, 0.0, 0.0], [14.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
        &[0, 1, 2],
    );
    let check = validate_toe_surface_displacement(&tri_old, &tri_stretched, &body, &[], 0.0001, 0.0006)
        .expect("valid domain");
    assert!(!check.passes_displacement_guards());
    assert_eq!(check.orientation_violations, 0);
    assert_eq!(check.area_or_normal_violations, 1);
    assert!(check.max_area_ratio > 1.2);
}

#[test]
fn validator_preserves_signed_zero_seam_identity() {
    let body = far_body_mesh();
    let idx = [0, 1, 2, 3, 4, 5];
    let old = fixture_mm(
        "split_uv_square",
        &[
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 10.0, -0.0],
            [10.0, 0.0, -0.0],
            [10.0, 10.0, -0.0],
        ],
        &idx,
    );
    assert_eq!(old.vertices[3].position[2].to_bits(), (-0.0f32).to_bits());

    // Each face is individually a rigid translation or the identity; only
    // welding the numeric-coincident seam copies reveals the tear.
    let mut torn = old.clone();
    for v in &mut torn.vertices[3..] {
        v.position[2] = 0.001;
    }
    let reason = validate_toe_surface_displacement(&old, &torn, &body, &[], 0.0001, 0.0006)
        .expect_err("signed-zero UV copies must not separate");
    assert!(reason.contains("seam connectivity mismatch"), "{reason}");

    let mut moved_together = torn;
    for v in &mut moved_together.vertices[..3] {
        v.position[2] = 0.001;
    }
    let check = validate_toe_surface_displacement(
        &old,
        &moved_together,
        &body,
        &[],
        0.0001,
        0.0006,
    )
    .expect("intact signed-zero seam remains welded");
    assert_eq!(
        check.status,
        ToeDisplacementStatus::ChangedTrianglesPassed,
        "{check:?}"
    );
    assert_eq!(check.changed_triangles, 2);
}

#[test]
fn validator_noop_does_not_certify_unchecked_baseline() {
    let cloth = fixture_mm(
        "cloth",
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
        &[0, 1, 2],
    );
    let interior_overlap = fixture_mm(
        "overlap_between_samples",
        &[[2.0, 2.0, 0.0], [2.1, 2.0, 0.0], [2.0, 2.1, 0.0]],
        &[0, 1, 2],
    );
    for body in [&interior_overlap, &far_body_mesh()] {
        let check = validate_toe_surface_displacement(&cloth, &cloth, body, &[], 0.0001, 0.0006)
            .expect("the input is structurally valid");
        assert_eq!(check.status, ToeDisplacementStatus::NoChangedTriangles);
        assert!(!check.passes_displacement_guards());
        assert_eq!(check.changed_triangles, 0);
        assert_eq!(check.sampled_min_skin_clearance_m, None);
    }

    let line = fixture_mm(
        "degenerate",
        &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 0.0, 0.0]],
        &[0, 1, 2],
    );
    let mut displaced_line = line.clone();
    displaced_line.vertices[2].position[1] = 0.005;
    let check = validate_toe_surface_displacement(
        &line,
        &displaced_line,
        &far_body_mesh(),
        &[],
        0.0001,
        0.0006,
    )
    .expect("degenerate changed input is reported as a guard violation");
    assert_eq!(check.status, ToeDisplacementStatus::Rejected);
    assert_eq!(check.orientation_violations, 1);
}

#[test]
fn audited_generation_is_deterministic() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let recipe = reference_recipe(BuiltinMannequin::Cc0FemaleStandard);
    let (a_assets, a_report) = generate_with_toe_contact_audited(&recipe, body.as_ref());
    let (b_assets, b_report) = generate_with_toe_contact_audited(&recipe, body.as_ref());

    assert_asset_sets_bit_identical(&a_assets, &b_assets);
    assert_eq!(a_report.target_surface_contract, b_report.target_surface_contract);
    assert_eq!(a_report.pose_lod_audits.len(), b_report.pose_lod_audits.len());
    for (x, y) in a_report
        .pose_lod_audits
        .iter()
        .zip(&b_report.pose_lod_audits)
    {
        assert_eq!(x.pose, y.pose);
        assert_eq!(x.lod, y.lod);
        assert_eq!(x.contact_gap_after_mean_m.to_bits(), y.contact_gap_after_mean_m.to_bits());
        assert_eq!(x.min_chord_clearance_after_m.to_bits(), y.min_chord_clearance_after_m.to_bits());
        assert_eq!(
            x.sampled_min_skin_clearance_after_m.map(f64::to_bits),
            y.sampled_min_skin_clearance_after_m.map(f64::to_bits)
        );
        assert_eq!(x.span_travel_max_m.to_bits(), y.span_travel_max_m.to_bits());
    }
}

