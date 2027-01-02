use reachin_body::{BodyProfile, BodySource, ImportedBodyMesh};
use reachin_core::{BuiltinMannequin, CutType, Recipe};
use reachin_geometry::{
    GeneratedMesh,
    foot_frame::{
        CutLoop, DiagnosticInputError, FeetObservation, FootFallback, FootSide, NeutralBodyFrame,
        TransitionEvidence, diagnose_neutral_feet,
    },
    foot_subregions::{
        CALIBRATION_STATUS, FOOT_SUBREGIONS_SCHEMA_VERSION, FootSubregion, FootSubregionReport,
        WrapStartSource, classify_garment_foot_subregions, classify_neutral_foot_subregions,
    },
    generate_stocking_assets_for_body,
};

type Vec3 = [f64; 3];

const FRAME: NeutralBodyFrame = NeutralBodyFrame {
    sagittal_origin_m: [0.0; 3],
    up: [0.0, 1.0, 0.0],
    toward_left: [1.0, 0.0, 0.0],
};

const CC0: [(&str, &str); 3] = [
    (
        "standard",
        include_str!("../../../reachin-body/assets/mannequins/cc0_female_lower.obj"),
    ),
    (
        "generic",
        include_str!("../../../reachin-body/assets/mannequins/cc0_female_generic_lower.obj"),
    ),
    (
        "athletic",
        include_str!("../../../reachin-body/assets/mannequins/cc0_female_athletic_lower.obj"),
    ),
];

fn parse_obj_fixture(source: &str) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for line in source.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let coords: Vec<f64> = rest
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect();
            positions.push(coords.try_into().unwrap());
        } else if let Some(rest) = line.strip_prefix("f ") {
            let ids: Vec<u32> = rest
                .split_whitespace()
                .map(|tok| tok.split('/').next().unwrap().parse::<u32>().unwrap() - 1)
                .collect();
            for i in 1..ids.len() - 1 {
                triangles.push([ids[0], ids[i], ids[i + 1]]);
            }
        }
    }
    (positions, triangles)
}

fn imported_body_mesh(source: &str) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let body = ImportedBodyMesh::from_obj(source).unwrap();
    let (rest, _, indices, _, _) = body.preview_mesh_override().unwrap();
    let positions = rest
        .into_iter()
        .map(|p| p.to_array().map(f64::from))
        .collect();
    let triangles = indices.as_chunks::<3>().0.to_vec();
    (positions, triangles)
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn mul(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dist(a: Vec3, b: Vec3) -> f64 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

fn normalized(a: Vec3) -> Vec3 {
    mul(a, 1.0 / dot(a, a).sqrt())
}

fn cylinder_pair() -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut p = Vec::new();
    let mut t = Vec::new();
    const N: u32 = 30;
    const R: u32 = 70;
    for dx in [-0.2, 0.2] {
        let start = p.len() as u32;
        for ring in 0..=R {
            for i in 0..N {
                let angle = std::f64::consts::TAU * i as f64 / N as f64;
                let (s, c) = angle.sin_cos();
                p.push([dx + 0.04 * c, ring as f64 / R as f64, 0.04 * s]);
            }
        }
        for ring in 0..R {
            for i in 0..N {
                let a = start + ring * N + i;
                let b = start + ring * N + (i + 1) % N;
                t.extend([[a, b, a + N], [b, b + N, a + N]]);
            }
        }
        for i in 1..N - 1 {
            t.extend([
                [start, start + i, start + i + 1],
                [start + R * N, start + R * N + i + 1, start + R * N + i],
            ]);
        }
    }
    (p, t)
}

fn smooth_merged_toe_fixture() -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut p = Vec::new();
    let mut t = Vec::new();
    const N: u32 = 64;
    const R: u32 = 46;
    for dx in [-0.2, 0.2] {
        let base = p.len() as u32;
        for ring in 0..=R {
            let f = ring as f64 / R as f64;
            let width = 0.002 + 0.043 * (4.0 * f * (1.0 - f)).sqrt() * (0.72 + 0.48 * f);
            let top = 0.031 + 0.974 * (-((f - 0.13) / 0.115).powi(2)).exp();
            for i in 0..N {
                let angle = std::f64::consts::TAU * i as f64 / N as f64;
                let (s, c) = angle.sin_cos();
                let skid = 0.014 * f.powi(5) * c * c;
                p.push([dx + width * c, 0.5 * top * (1.0 + s), 0.24 * f - skid]);
            }
        }
        for ring in 0..R {
            for i in 0..N {
                let a = base + ring * N + i;
                let b = base + ring * N + (i + 1) % N;
                t.extend([[a, b, a + N], [b, b + N, a + N]]);
            }
        }
        for i in 1..N - 1 {
            t.extend([
                [base, base + i, base + i + 1],
                [base + R * N, base + R * N + i + 1, base + R * N + i],
            ]);
        }
    }
    (p, t)
}

fn assert_all_eight_subregions_present(report: &FootSubregionReport, tag: &str) {
    for region in [
        FootSubregion::Forefoot,
        FootSubregion::CutRing,
        FootSubregion::ToePeak,
        FootSubregion::ToeDorsal,
        FootSubregion::ToePlantar,
        FootSubregion::ToeMedialMargin,
        FootSubregion::ToeLateralMargin,
        FootSubregion::InterToeSpan,
    ] {
        let count = report.face_count(region);
        let area = report.area_m2(region);
        assert!(
            count > 0 && area > 0.0,
            "{tag} {:?} expected non-empty {:?}, got count={count}, area={area}",
            report.side,
            region
        );
    }
}

fn assert_failed_closed(report: &FootSubregionReport, expected: FootFallback, tag: &str) {
    assert_eq!(report.fallback, Some(expected), "{tag} fallback mismatch");
    assert_eq!(report.confidence, 0.0, "{tag} confidence must be 0.0");
    assert!(report.wrap_start.is_none(), "{tag} wrap_start must be None");
    assert!(report.peaks.is_empty(), "{tag} peaks must be empty");
    assert!(
        report.inter_toe_bands.is_empty(),
        "{tag} inter_toe_bands must be empty"
    );
    assert_eq!(
        report.classified_face_count(),
        0,
        "{tag} no faces may be classified on fallback"
    );
    assert!(
        report
            .face_labels
            .iter()
            .all(|&r| r == FootSubregion::Unclassified),
        "{tag} all face_labels must be Unclassified"
    );
}

#[test]
fn bundled_cc0_neutral_subregions_and_wrap_start_provenance() {
    for (name, source) in CC0 {
        let (positions, triangles) = parse_obj_fixture(source);
        let diag = classify_neutral_foot_subregions(&positions, &triangles, FRAME).unwrap();
        assert_eq!(diag.schema_version, FOOT_SUBREGIONS_SCHEMA_VERSION);
        assert_eq!(diag.calibration_status, CALIBRATION_STATUS);
        assert!(!diag.open_toe);
        assert_eq!(diag.triangle_count, triangles.len());
        assert_eq!(diag.left.face_labels.len(), triangles.len());
        assert_eq!(diag.right.face_labels.len(), triangles.len());

        // Determinism + JSON serialization check.
        let again = classify_neutral_foot_subregions(&positions, &triangles, FRAME).unwrap();
        assert_eq!(diag, again);
        let json_a = serde_json::to_string(&diag).unwrap();
        let json_b = serde_json::to_string(&again).unwrap();
        assert_eq!(json_a, json_b);

        if name == "generic" {
            for side in [&diag.left, &diag.right] {
                assert!(side.frame.is_some());
                assert_failed_closed(side, FootFallback::UnsupportedDistalTransition, name);
            }
            println!("neutral {name}: both sides failed closed (UnsupportedDistalTransition)");
            continue;
        }

        // Left and right classified face sets must be strictly disjoint.
        for i in 0..triangles.len() {
            assert!(
                diag.left.face_labels[i] == FootSubregion::Unclassified
                    || diag.right.face_labels[i] == FootSubregion::Unclassified,
                "{name}: face {i} classified on both sides"
            );
        }

        for side in [&diag.left, &diag.right] {
            assert_eq!(side.fallback, None);
            assert!(side.confidence > 0.5);
            assert!(side.peaks.len() >= 2);
            assert_eq!(side.inter_toe_bands.len(), side.peaks.len() - 1);
            for band in &side.inter_toe_bands {
                assert!(band.u_min_m < band.u_max_m);
                assert!(band.chord_length_m > 0.01);
            }
            let ws = side.wrap_start.as_ref().unwrap();
            assert_eq!(ws.source, WrapStartSource::NeutralBodyMesh);
            assert!(ws.is_simple_closed_ring);
            assert_eq!(ws.evidence, TransitionEvidence::ClosedSectionSplit);
            assert!(ws.ring_world_m.len() >= 8);
            assert_eq!(ws.ring_world_m.len(), ws.ring_local_m.len());
            assert!(ws.closure_error_m < 1e-12);
            assert!(ws.perimeter_m > 0.12 && ws.perimeter_m < 0.35);
            assert!(ws.area_m2 > 0.001 && ws.area_m2 < 0.006);
            assert!((0.62..=0.84).contains(&ws.s_fraction));
            assert_all_eight_subregions_present(side, name);

            println!(
                "neutral {name} {:?}: s_cut={:.5} ({:.3}) ring_pts={} perim={:.5} area={:.6} cerr={:.2e} | FF={} CR={} PK={} IS={} DO={} PL={} MM={} LM={}",
                side.side,
                ws.s_cut_m,
                ws.s_fraction,
                ws.ring_world_m.len(),
                ws.perimeter_m,
                ws.area_m2,
                ws.closure_error_m,
                side.face_count(FootSubregion::Forefoot),
                side.face_count(FootSubregion::CutRing),
                side.face_count(FootSubregion::ToePeak),
                side.face_count(FootSubregion::InterToeSpan),
                side.face_count(FootSubregion::ToeDorsal),
                side.face_count(FootSubregion::ToePlantar),
                side.face_count(FootSubregion::ToeMedialMargin),
                side.face_count(FootSubregion::ToeLateralMargin),
            );
        }
    }
}

#[test]
fn rigid_se3_invariance_under_rotation_and_translation() {
    let (positions, triangles) = parse_obj_fixture(CC0[0].1);
    let baseline = classify_neutral_foot_subregions(&positions, &triangles, FRAME).unwrap();

    let axis = normalized([0.3, 0.8, -0.5]);
    let (s, c) = 0.81_f64.sin_cos();
    let rotate = |q: Vec3| {
        add(
            add(mul(q, c), mul(cross(axis, q), s)),
            mul(axis, dot(axis, q) * (1.0 - c)),
        )
    };
    let shift = [1.2, -0.7, 0.45];
    let transform = |q: Vec3| add(rotate(q), shift);

    let moved: Vec<Vec3> = positions.iter().copied().map(transform).collect();
    let moved_frame = NeutralBodyFrame {
        sagittal_origin_m: transform(FRAME.sagittal_origin_m),
        up: rotate(FRAME.up),
        toward_left: rotate(FRAME.toward_left),
    };
    let seen = classify_neutral_foot_subregions(&moved, &triangles, moved_frame).unwrap();

    for (a, b) in [(&baseline.left, &seen.left), (&baseline.right, &seen.right)] {
        assert_eq!(a.side, b.side);
        assert_eq!(a.fallback, b.fallback);
        assert!((a.confidence - b.confidence).abs() < 1e-12);
        assert_eq!(a.face_labels, b.face_labels);

        let wsa = a.wrap_start.as_ref().unwrap();
        let wsb = b.wrap_start.as_ref().unwrap();
        assert!((wsa.s_cut_m - wsb.s_cut_m).abs() < 1e-12);
        assert!((wsa.s_fraction - wsb.s_fraction).abs() < 1e-12);
        assert!((wsa.perimeter_m - wsb.perimeter_m).abs() < 1e-12);
        assert!((wsa.area_m2 - wsb.area_m2).abs() < 1e-12);
        assert!(wsb.closure_error_m < 1e-12);
        assert_eq!(wsa.ring_local_m.len(), wsb.ring_local_m.len());
        for (&la, &lb) in wsa.ring_local_m.iter().zip(&wsb.ring_local_m) {
            assert!(dist(la, lb) < 1e-12);
        }
        for (&wa, &wb) in wsa.ring_world_m.iter().zip(&wsb.ring_world_m) {
            assert!(dist(transform(wa), wb) < 1e-12);
        }

        assert_eq!(a.peaks.len(), b.peaks.len());
        for (pa, pb) in a.peaks.iter().zip(&b.peaks) {
            assert!(dist(pa.witness_local_m, pb.witness_local_m) < 1e-12);
            assert!(dist(transform(pa.witness_world_m), pb.witness_world_m) < 1e-12);
        }
        assert_eq!(a.inter_toe_bands.len(), b.inter_toe_bands.len());
        for (ba, bb) in a.inter_toe_bands.iter().zip(&b.inter_toe_bands) {
            assert!((ba.u_min_m - bb.u_min_m).abs() < 1e-12);
            assert!((ba.u_max_m - bb.u_max_m).abs() < 1e-12);
            assert!((ba.s_start_m - bb.s_start_m).abs() < 1e-12);
            assert!((ba.chord_length_m - bb.chord_length_m).abs() < 1e-12);
        }
        for region in FootSubregion::ALL {
            let sa = &a.subregion_stats[&region];
            let sb = &b.subregion_stats[&region];
            assert_eq!(sa.face_count, sb.face_count);
            assert!((sa.area_m2 - sb.area_m2).abs() < 1e-12);
        }
    }
}

#[test]
fn unilateral_yaw_and_asymmetric_horizontal_scale_preserve_labels_and_untouched_side() {
    // 1. Unilateral 30-degree yaw on standard left foot.
    let (mut p_yaw, t_yaw) = parse_obj_fixture(CC0[0].1);
    let before_yaw = classify_neutral_foot_subregions(&p_yaw, &t_yaw, FRAME).unwrap();
    let origin = before_yaw.left.frame.as_ref().unwrap().ankle_band_center_m;
    let (s, c) = 30.0_f64.to_radians().sin_cos();
    let rot_y = |q: Vec3| [q[0] * c + q[2] * s, q[1], q[2] * c - q[0] * s];
    for pt in p_yaw.iter_mut().filter(|pt| pt[0] > 0.0) {
        *pt = add(origin, rot_y(sub(*pt, origin)));
    }
    let after_yaw = classify_neutral_foot_subregions(&p_yaw, &t_yaw, FRAME).unwrap();
    assert_eq!(before_yaw.right, after_yaw.right);
    assert_eq!(before_yaw.left.face_labels, after_yaw.left.face_labels);
    let w_before = before_yaw.left.wrap_start.as_ref().unwrap();
    let w_after = after_yaw.left.wrap_start.as_ref().unwrap();
    assert!((w_before.s_cut_m - w_after.s_cut_m).abs() < 1e-12);
    assert!((w_before.perimeter_m - w_after.perimeter_m).abs() < 1e-12);
    assert!((w_before.area_m2 - w_after.area_m2).abs() < 1e-12);

    // 2. Asymmetric 0.88x horizontal scaling on athletic left foot.
    let (mut p_scale, t_scale) = parse_obj_fixture(CC0[2].1);
    let before_scale = classify_neutral_foot_subregions(&p_scale, &t_scale, FRAME).unwrap();
    let s_origin = before_scale.left.frame.as_ref().unwrap().ankle_band_center_m;
    for pt in p_scale.iter_mut().filter(|pt| pt[0] > 0.0) {
        pt[0] = s_origin[0] + 0.88 * (pt[0] - s_origin[0]);
        pt[2] = s_origin[2] + 0.88 * (pt[2] - s_origin[2]);
    }
    let after_scale = classify_neutral_foot_subregions(&p_scale, &t_scale, FRAME).unwrap();
    assert_eq!(before_scale.right, after_scale.right);
    assert_eq!(before_scale.left.face_labels, after_scale.left.face_labels);
    let ws0 = before_scale.left.wrap_start.as_ref().unwrap();
    let ws1 = after_scale.left.wrap_start.as_ref().unwrap();
    assert!((ws0.s_fraction - ws1.s_fraction).abs() < 1e-12);
    assert!((ws1.width_m / ws0.width_m - 0.88).abs() < 1e-12);
    assert!((ws1.height_m - ws0.height_m).abs() < 1e-12);
}

#[test]
fn garment_subregions_across_lods_open_toe_and_default_generation_invariance() {
    let fixtures = [
        ("standard", BuiltinMannequin::Cc0FemaleStandard, CC0[0].1),
        ("generic", BuiltinMannequin::Cc0FemaleGeneric, CC0[1].1),
        ("athletic", BuiltinMannequin::Cc0FemaleAthletic, CC0[2].1),
    ];
    for (name, mannequin, obj_src) in fixtures {
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let (body_pos, body_tris) = imported_body_mesh(obj_src);
        let body_obs = diagnose_neutral_feet(&body_pos, &body_tris, FRAME).unwrap();

        let mut closed_recipe = Recipe::default();
        closed_recipe.pose.mannequin = mannequin;
        closed_recipe.silhouette.cut_type = CutType::Pantyhose;
        closed_recipe.silhouette.open_toe = false;
        closed_recipe.silhouette.s_end = 0.90;
        closed_recipe.silhouette.thigh_squish = 0.0;

        let assets = generate_stocking_assets_for_body(&closed_recipe, body.as_ref());
        let assets_repeat = generate_stocking_assets_for_body(&closed_recipe, body.as_ref());
        // Classification is strictly read-only and default generation remains bit-identical.
        assert_eq!(assets.lod0.indices, assets_repeat.lod0.indices);
        assert_eq!(assets.lod0.vertices.len(), assets_repeat.lod0.vertices.len());
        for (a, b) in assets.lod0.vertices.iter().zip(&assets_repeat.lod0.vertices) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.normal, b.normal);
        }

        for (lod_idx, mesh) in [&assets.lod0, &assets.lod1, &assets.lod2]
            .into_iter()
            .enumerate()
        {
            let diag = classify_garment_foot_subregions(mesh, false, &body_obs).unwrap();
            assert!(!diag.open_toe);
            assert_eq!(diag.triangle_count, mesh.tri_count());
            assert_eq!(
                diag,
                classify_garment_foot_subregions(mesh, false, &body_obs).unwrap()
            );

            if name == "generic" {
                for side in [&diag.left, &diag.right] {
                    assert_failed_closed(
                        side,
                        FootFallback::UnsupportedDistalTransition,
                        &format!("{name}-lod{lod_idx}"),
                    );
                }
                continue;
            }

            // Left and right garment classifications must never overlap on the same face.
            for i in 0..mesh.tri_count() {
                assert!(
                    diag.left.face_labels[i] == FootSubregion::Unclassified
                        || diag.right.face_labels[i] == FootSubregion::Unclassified
                );
            }
            for side in [&diag.left, &diag.right] {
                assert_eq!(side.fallback, None);
                assert_eq!(
                    side.wrap_start.as_ref().unwrap().source,
                    WrapStartSource::BodyObservation
                );
                assert_all_eight_subregions_present(side, &format!("{name}-lod{lod_idx}"));
                println!(
                    "garment {name} LOD{lod_idx} {:?} (tris={}): FF={} CR={} PK={} IS={} DO={} PL={} MM={} LM={}",
                    side.side,
                    mesh.tri_count(),
                    side.face_count(FootSubregion::Forefoot),
                    side.face_count(FootSubregion::CutRing),
                    side.face_count(FootSubregion::ToePeak),
                    side.face_count(FootSubregion::InterToeSpan),
                    side.face_count(FootSubregion::ToeDorsal),
                    side.face_count(FootSubregion::ToePlantar),
                    side.face_count(FootSubregion::ToeMedialMargin),
                    side.face_count(FootSubregion::ToeLateralMargin),
                );
            }
        }

        // Open-toe garment generation + synthetic distal open-toe control:
        // must never invent ToePeak, InterToeSpan, or closed wrap_start.
        let mut open_recipe = closed_recipe.clone();
        open_recipe.silhouette.open_toe = true;
        let open_assets = generate_stocking_assets_for_body(&open_recipe, body.as_ref());
        for (lod_idx, mesh) in [&open_assets.lod0, &open_assets.lod1, &open_assets.lod2]
            .into_iter()
            .enumerate()
        {
            let diag = classify_garment_foot_subregions(mesh, true, &body_obs).unwrap();
            assert!(diag.open_toe);
            for side in [&diag.left, &diag.right] {
                assert!(side.wrap_start.is_none());
                assert!(side.peaks.is_empty());
                assert!(side.inter_toe_bands.is_empty());
                assert_eq!(side.face_count(FootSubregion::ToePeak), 0);
                assert_eq!(side.face_count(FootSubregion::InterToeSpan), 0);
                if name == "generic" {
                    assert_failed_closed(
                        side,
                        FootFallback::UnsupportedDistalTransition,
                        "generic-open",
                    );
                } else {
                    assert_eq!(side.fallback, None);
                    println!(
                        "open-toe {name} LOD{lod_idx} {:?} (tris={}): classified={} FF={} CR={} PK={} IS={}",
                        side.side,
                        mesh.tri_count(),
                        side.classified_face_count(),
                        side.face_count(FootSubregion::Forefoot),
                        side.face_count(FootSubregion::CutRing),
                        side.face_count(FootSubregion::ToePeak),
                        side.face_count(FootSubregion::InterToeSpan),
                    );
                }
            }
        }

        // Non-vacuous open-toe control: even if a garment mesh has triangles physically
        // inside the distal toe region, passing open_toe=true suppresses ToePeak/InterToeSpan.
        if name != "generic" {
            let forced_open =
                classify_garment_foot_subregions(&assets.lod0, true, &body_obs).unwrap();
            assert!(forced_open.open_toe);
            for side in [&forced_open.left, &forced_open.right] {
                assert_eq!(side.fallback, None);
                assert!(side.wrap_start.is_none());
                assert!(side.peaks.is_empty());
                assert!(side.inter_toe_bands.is_empty());
                assert_eq!(side.face_count(FootSubregion::ToePeak), 0);
                assert_eq!(side.face_count(FootSubregion::InterToeSpan), 0);
                assert!(side.face_count(FootSubregion::Forefoot) > 0);
                assert!(side.face_count(FootSubregion::ToeDorsal) > 0);
            }
        }
    }
}

#[test]
fn garment_rigid_se3_transform_preserves_exact_face_labels() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let (body_pos, body_tris) = imported_body_mesh(CC0[0].1);
    let obs = diagnose_neutral_feet(&body_pos, &body_tris, FRAME).unwrap();

    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.open_toe = false;
    recipe.silhouette.s_end = 0.90;
    recipe.silhouette.thigh_squish = 0.0;
    let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
    let baseline = classify_garment_foot_subregions(&assets.lod0, false, &obs).unwrap();

    // Rotate both body and stocking together by an arbitrary 3D rotation + translation.
    let axis = normalized([-0.4, 0.7, 0.55]);
    let (s, c) = 1.07_f64.sin_cos();
    let rotate = |q: Vec3| {
        add(
            add(mul(q, c), mul(cross(axis, q), s)),
            mul(axis, dot(axis, q) * (1.0 - c)),
        )
    };
    let shift = [-0.85, 0.63, -1.15];
    let transform = |q: Vec3| add(rotate(q), shift);

    let moved_body: Vec<Vec3> = body_pos.iter().copied().map(transform).collect();
    let moved_obs = diagnose_neutral_feet(
        &moved_body,
        &body_tris,
        NeutralBodyFrame {
            sagittal_origin_m: transform(FRAME.sagittal_origin_m),
            up: rotate(FRAME.up),
            toward_left: rotate(FRAME.toward_left),
        },
    )
    .unwrap();

    let mut moved_garment = assets.lod0.clone();
    for v in &mut moved_garment.vertices {
        let p = transform(v.position.map(f64::from));
        v.position = [p[0] as f32, p[1] as f32, p[2] as f32];
    }
    let moved_diag = classify_garment_foot_subregions(&moved_garment, false, &moved_obs).unwrap();
    // f32 vertex quantization under rotation is ~1e-7 m; check exact or near-exact agreement.
    for (a, b) in [
        (&baseline.left, &moved_diag.left),
        (&baseline.right, &moved_diag.right),
    ] {
        let mismatches = a
            .face_labels
            .iter()
            .zip(&b.face_labels)
            .filter(|(x, y)| x != y)
            .count();
        assert_eq!(
            mismatches, 0,
            "{:?} garment SE(3) rotation changed {mismatches} face labels",
            a.side
        );
    }
}

#[test]
fn negative_controls_fail_closed_cleanly() {
    // 1. Cylinder pair: AmbiguousAxis.
    let (cyl_p, cyl_t) = cylinder_pair();
    let cyl = classify_neutral_foot_subregions(&cyl_p, &cyl_t, FRAME).unwrap();
    for side in [&cyl.left, &cyl.right] {
        assert!(side.frame.is_none());
        assert_failed_closed(side, FootFallback::AmbiguousAxis, "cylinder");
    }

    // 2. Missing side + sparse side.
    let (p, mut t) = parse_obj_fixture(CC0[0].1);
    t.retain(|tri| tri.iter().any(|&i| p[i as usize][0] > 0.0));
    let missing = classify_neutral_foot_subregions(&p, &t, FRAME).unwrap();
    assert_failed_closed(&missing.right, FootFallback::MissingSide, "missing-right");
    assert_eq!(missing.left.fallback, None);
    assert_all_eight_subregions_present(&missing.left, "missing-right-left-valid");

    t.retain(|tri| tri.iter().all(|&i| p[i as usize][1] > 0.075));
    let sparse = classify_neutral_foot_subregions(&p, &t, FRAME).unwrap();
    assert!(sparse.left.fallback.is_some());
    assert_eq!(sparse.left.classified_face_count(), 0);
    assert!(sparse.left.wrap_start.is_none());

    // 3. Open forefoot cut: left fails closed while right remains valid.
    let (op_p, mut op_t) = parse_obj_fixture(CC0[0].1);
    op_t.retain(|tri| {
        !tri.iter().all(|&i| {
            let q = op_p[i as usize];
            q[0] > 0.0 && q[1] < 0.009 && q[2] > 0.08
        })
    });
    let open_cut = classify_neutral_foot_subregions(&op_p, &op_t, FRAME).unwrap();
    assert!(open_cut.left.frame.is_some());
    assert_failed_closed(
        &open_cut.left,
        FootFallback::NoClosedForefootSection,
        "open-forefoot-left",
    );
    assert_eq!(open_cut.right.fallback, None);
    assert_all_eight_subregions_present(&open_cut.right, "open-forefoot-right-valid");

    // 4. Smooth merged toe bulb: UnresolvedDistalPeaks.
    let (bulb_p, bulb_t) = smooth_merged_toe_fixture();
    let bulb = classify_neutral_foot_subregions(&bulb_p, &bulb_t, FRAME).unwrap();
    for side in [&bulb.left, &bulb.right] {
        assert!(side.frame.is_some());
        assert_failed_closed(side, FootFallback::UnresolvedDistalPeaks, "merged-bulb");
    }

    // 5. Invalid frame and invalid mesh indices.
    let (mut bad_p, mut bad_t) = parse_obj_fixture(CC0[2].1);
    assert_eq!(
        classify_neutral_foot_subregions(
            &bad_p,
            &bad_t,
            NeutralBodyFrame {
                toward_left: FRAME.up,
                ..FRAME
            }
        ),
        Err(DiagnosticInputError::InvalidFrame)
    );
    bad_t.push([0, bad_p.len() as u32, 1]);
    assert_eq!(
        classify_neutral_foot_subregions(&bad_p, &bad_t, FRAME),
        Err(DiagnosticInputError::InvalidMesh)
    );
    bad_t.pop();
    bad_p[0] = [f64::NAN, 0.0, 0.0];
    assert_eq!(
        classify_neutral_foot_subregions(&bad_p, &bad_t, FRAME),
        Err(DiagnosticInputError::InvalidMesh)
    );

    // 6. Garment negative controls: malformed mesh & tampered bow-tie cut ring.
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let (std_p, std_t) = imported_body_mesh(CC0[0].1);
    let mut obs = diagnose_neutral_feet(&std_p, &std_t, FRAME).unwrap();
    let assets = generate_stocking_assets_for_body(&Recipe::default(), body.as_ref());

    let mut bad_garment = GeneratedMesh {
        name: "bad".into(),
        vertices: assets.lod2.vertices.clone(),
        quads: Vec::new(),
        indices: vec![0, 1], // non-multiple of 3
        squish_morph_deltas: Vec::new(),
    };
    assert_eq!(
        classify_garment_foot_subregions(&bad_garment, false, &obs),
        Err(DiagnosticInputError::InvalidMesh)
    );
    bad_garment.indices = vec![0, 1, assets.lod2.vertices.len() as u32];
    assert_eq!(
        classify_garment_foot_subregions(&bad_garment, false, &obs),
        Err(DiagnosticInputError::InvalidMesh)
    );

    // Corrupt left cut loop into a self-intersecting bow-tie while leaving fallback=None.
    {
        let transition = obs.left.transition_candidate.as_mut().unwrap();
        let s_m = transition.candidate_section.s_m;
        let f = obs.left.frame.as_ref().unwrap();
        let pt = |u: f64, v: f64| {
            add(
                f.ankle_band_center_m,
                add(
                    add(mul(f.lateral, u), mul(f.up, v)),
                    mul(f.forward, s_m),
                ),
            )
        };
        transition.candidate_section = CutLoop {
            s_m,
            ring_m: vec![
                pt(-0.04, -0.02),
                pt(0.04, 0.02),
                pt(0.04, -0.02),
                pt(-0.04, 0.02),
                pt(0.0, 0.03),
            ],
            width_m: 0.08,
            height_m: 0.05,
            // The positive absolute shoelace area passes the metric guard;
            // rejection must not be explained by a mismatched declared area.
            area_m2: 0.0008,
        };
    }
    let tampered = classify_garment_foot_subregions(&assets.lod2, false, &obs).unwrap();
    assert_failed_closed(
        &tampered.left,
        FootFallback::NoClosedForefootSection,
        "tampered-bowtie-left",
    );
    assert_eq!(tampered.right.fallback, None);
    assert_eq!(tampered.right.side, FootSide::Right);
    assert_all_eight_subregions_present(&tampered.right, "tampered-bowtie-right");
}


#[test]
fn garment_refuses_tampered_body_observations_per_side() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let (positions, triangles) = imported_body_mesh(CC0[0].1);
    let obs = diagnose_neutral_feet(&positions, &triangles, FRAME).unwrap();
    let assets = generate_stocking_assets_for_body(&Recipe::default(), body.as_ref());
    let baseline = classify_garment_foot_subregions(&assets.lod2, false, &obs).unwrap();
    assert_eq!(baseline.left.fallback, None);
    assert_eq!(baseline.right.fallback, None);

    let mut wrong_side = obs.clone();
    wrong_side.right = obs.left.clone();
    let got = classify_garment_foot_subregions(&assets.lod2, false, &wrong_side).unwrap();
    assert_eq!(got.left, baseline.left);
    assert_eq!(got.right.side, FootSide::Right);
    assert!(got.right.frame.is_none());
    assert_failed_closed(&got.right, FootFallback::MissingSide, "wrong-right-side");

    let left_refused = |tampered: &FeetObservation, fallback, tag| {
        let got = classify_garment_foot_subregions(&assets.lod2, false, tampered).unwrap();
        assert_eq!(got.left.side, FootSide::Left);
        assert_failed_closed(&got.left, fallback, tag);
        assert_eq!(got.right, baseline.right, "{tag}: unaffected side drifted");
    };
    let s_cut = obs.left.transition_candidate.as_ref().unwrap().candidate_section.s_m;
    let toe = obs.left.frame.as_ref().unwrap().toe_s_m;
    for (bracket, tag) in [
        ([s_cut + 0.02, s_cut - 0.02], "reversed-bracket"),
        ([s_cut - 0.01, s_cut + 0.01], "cut-not-lower-endpoint"),
        ([s_cut, s_cut], "empty-bracket"),
        ([s_cut, toe], "upper-not-inside-foot"),
        ([s_cut, f64::INFINITY], "nonfinite-bracket"),
    ] {
        let mut tampered = obs.clone();
        tampered.left.transition_candidate.as_mut().unwrap().s_interval_m = bracket;
        left_refused(&tampered, FootFallback::NoClosedForefootSection, tag);
    }
    for (s_m, tag) in [(f64::NAN, "nonfinite-broad-s"), (toe, "distal-broad-s")] {
        let mut tampered = obs.clone();
        tampered.left.forefoot_section.as_mut().unwrap().s_m = s_m;
        left_refused(&tampered, FootFallback::NoClosedForefootSection, tag);
    }

    let mut oversized = obs.clone();
    let transition = oversized.left.transition_candidate.as_mut().unwrap();
    let first = transition.candidate_section.ring_m[0];
    transition.candidate_section.ring_m.resize(1025, first);
    left_refused(&oversized, FootFallback::NoClosedForefootSection, "oversized-cut-ring");
    let mut oversized_broad = obs.clone();
    let section = oversized_broad.left.forefoot_section.as_mut().unwrap();
    let first = section.ring_m[0];
    section.ring_m.resize(1025, first);
    left_refused(
        &oversized_broad,
        FootFallback::NoClosedForefootSection,
        "oversized-broad-ring",
    );

    let mut too_many_peaks = obs.clone();
    let first = too_many_peaks.left.distal_peak_candidates[0].clone();
    too_many_peaks.left.distal_peak_candidates.resize(6, first);
    left_refused(&too_many_peaks, FootFallback::UnresolvedDistalPeaks, "oversized-peaks");

    let mut overflow = obs.clone();
    overflow.left.frame.as_mut().unwrap().plantar_band_center_m = [f64::MAX; 3];
    left_refused(&overflow, FootFallback::AmbiguousAxis, "out-of-domain-derived-frame");
}

#[test]
fn garment_cut_reference_does_not_certify_a_garment_cycle() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let (positions, triangles) = imported_body_mesh(CC0[0].1);
    let obs = diagnose_neutral_feet(&positions, &triangles, FRAME).unwrap();
    let assets = generate_stocking_assets_for_body(&Recipe::default(), body.as_ref());
    let baseline = classify_garment_foot_subregions(&assets.lod2, false, &obs).unwrap();
    let wrap = baseline.left.wrap_start.as_ref().unwrap();
    assert_eq!(wrap.source, WrapStartSource::BodyObservation);
    assert!(wrap.is_simple_closed_ring);
    assert!(baseline.left.face_count(FootSubregion::CutRing) > 0);

    let mut broken = assets.lod2.clone();
    let frame = obs.left.frame.as_ref().unwrap();
    let world_s = |i: u32| {
        frame.local_coordinates_m(broken.vertices[i as usize].position.map(f64::from))[2]
    };
    let triangle = broken
        .indices
        .chunks_exact(3)
        .zip(&baseline.left.face_labels)
        .find(|(_, label)| **label == FootSubregion::CutRing)
        .unwrap()
        .0;
    let below = *triangle.iter().min_by(|a, b| world_s(**a).total_cmp(&world_s(**b))).unwrap();
    let above = *triangle.iter().max_by(|a, b| world_s(**a).total_cmp(&world_s(**b))).unwrap();
    assert!(world_s(below) < wrap.s_cut_m && world_s(above) > wrap.s_cut_m);

    // Remove every classified crossing of the body plane on this side. The
    // remaining topology is not a closed garment cut ring; retain only the body
    // observation as provenance. A zero-area triangle must not restore a label.
    broken.indices = assets.lod2.indices.chunks_exact(3)
        .zip(&baseline.left.face_labels)
        .filter(|(_, label)| **label != FootSubregion::CutRing)
        .flat_map(|(tri, _)| tri.iter().copied())
        .chain([below, above, below])
        .collect();
    let got = classify_garment_foot_subregions(&broken, false, &obs).unwrap();
    assert_eq!(got.left.fallback, None);
    assert_eq!(got.left.wrap_start.as_ref(), Some(wrap));
    assert_eq!(got.left.face_count(FootSubregion::CutRing), 0);
    assert_eq!(got.left.face_labels.last(), Some(&FootSubregion::Unclassified));
    assert_eq!(got.right.face_labels.last(), Some(&FootSubregion::Unclassified));
}
