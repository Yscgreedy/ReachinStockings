use super::*;
use crate::GarmentVertex;
use bytemuck::Zeroable;
use glam::Vec3;
use reachin_body::{BodySource, LegSide};
use reachin_core::{BuiltinMannequin, CutType, PoseParams, PosePreset, Recipe, strain::Reference};

const LEFT: FaceDomain = FaceDomain {
    chart: 3,
    side: LegSide::Left,
};

fn cell() -> GeneratedMesh {
    let vertices = [[0., 0.], [1., 0.], [1., 1.], [0., 1.], [0.5, -1.]]
        .map(|[x, y]| GarmentVertex {
            position: [x, y, 0.],
            uv: [x, y],
            ..GarmentVertex::zeroed()
        })
        .to_vec();
    GeneratedMesh {
        name: "cell".into(),
        vertices,
        quads: vec![[0, 1, 2, 3]],
        indices: vec![2, 3, 0, 1, 0, 4, 1, 2, 0],
        squish_morph_deltas: Vec::new(),
    }
}

#[test]
fn preserve_cap_and_exact_face_order_for_both_splits() {
    let mut mesh = cell();
    let ac = extract(&mesh, &[LEFT; 3]).unwrap();
    assert_eq!(
        ac.quads,
        vec![ControlQuad {
            authored_quad: 0,
            corners: [0, 1, 2, 3],
            source_triangles: [2, 0],
            diagonal: Diagonal::Ac,
            domain: LEFT
        }]
    );
    assert_eq!(ac.remaining_triangles, [1]);
    mesh.indices = vec![1, 2, 3, 1, 0, 4, 3, 0, 1];
    let bd = extract(&mesh, &[LEFT; 3]).unwrap();
    assert_eq!(
        bd.quads[0],
        ControlQuad {
            diagonal: Diagonal::Bd,
            ..ac.quads[0]
        }
    );
    assert_eq!(bd.remaining_triangles, [1]);
    mesh.quads.clear();
    let plain = extract(&mesh, &[LEFT; 3]).unwrap();
    assert!(plain.quads.is_empty());
    assert_eq!(plain.remaining_triangles, [0, 1, 2]);
}

#[test]
fn mirrored_winding_works_but_single_reversal_does_not() {
    let mut mesh = cell();
    mesh.quads[0] = [0, 3, 2, 1];
    mesh.indices.swap(0, 1);
    assert_eq!(
        extract(&mesh, &[LEFT; 3]).unwrap().rejected,
        [(0, Rejection::UnmatchedSplit)]
    );
    mesh.indices.swap(6, 7);
    let right = FaceDomain {
        side: LegSide::Right,
        ..LEFT
    };
    let view = extract(&mesh, &[right; 3]).unwrap();
    assert_eq!(view.quads[0].domain, right);
    assert_eq!(view.quads[0].source_triangles, [0, 2]);
}

#[test]
fn never_join_seam_copies_or_distinct_domains() {
    let mut mesh = cell();
    for other in [
        FaceDomain { chart: 4, ..LEFT },
        FaceDomain {
            side: LegSide::Right,
            ..LEFT
        },
    ] {
        let view = extract(&mesh, &[LEFT, LEFT, other]).unwrap();
        assert_eq!(view.rejected, [(0, Rejection::DomainBoundary)]);
        assert_eq!(view.remaining_triangles, [0, 1, 2]);
    }
    mesh.vertices.push(mesh.vertices[0]);
    mesh.indices[2] = 5;
    assert_eq!(
        extract(&mesh, &[LEFT; 3]).unwrap().rejected,
        [(0, Rejection::UnmatchedSplit)]
    );
}

#[test]
fn overlapping_and_nonmanifold_cells_stay_triangular() {
    let mut mesh = cell();
    mesh.quads.push(mesh.quads[0]);
    let view = extract(&mesh, &[LEFT; 3]).unwrap();
    assert_eq!(
        view.rejected,
        [(0, Rejection::Overlap), (1, Rejection::Overlap)]
    );
    assert_eq!(view.remaining_triangles, [0, 1, 2]);
    mesh.quads.pop();
    mesh.indices.extend([0, 2, 4]);
    let view = extract(&mesh, &[LEFT; 4]).unwrap();
    assert_eq!(view.rejected, [(0, Rejection::UnmatchedSplit)]);
    assert_eq!(view.remaining_triangles, [0, 1, 2, 3]);
}

#[test]
fn reject_folded_charts_and_collapsed_geometry() {
    let mut mesh = cell();
    mesh.vertices[2].uv = [0.1, 0.1];
    assert_eq!(
        extract(&mesh, &[LEFT; 3]).unwrap().rejected,
        [(0, Rejection::IrregularPatch)]
    );
    mesh.vertices[2].uv = [1., 1.];
    mesh.vertices[2].position = mesh.vertices[1].position;
    assert_eq!(
        extract(&mesh, &[LEFT; 3]).unwrap().rejected,
        [(0, Rejection::IrregularPatch)]
    );
}

#[test]
fn invalid_metadata_falls_back_but_broken_source_is_an_error() {
    let mut mesh = cell();
    mesh.quads[0][3] = 99;
    assert_eq!(
        extract(&mesh, &[LEFT; 3]).unwrap().rejected,
        [(0, Rejection::InvalidCorners)]
    );
    assert_eq!(extract(&mesh, &[]), Err(ControlError::DomainCount));
    mesh.indices[0] = 99;
    assert_eq!(
        extract(&mesh, &[LEFT; 3]),
        Err(ControlError::InvalidSourceVertex {
            triangle: 0,
            vertex: 99
        })
    );
    mesh.indices.pop();
    assert_eq!(
        extract(&mesh, &[LEFT; 3]),
        Err(ControlError::IncompleteTriangle)
    );
}

// --- B2: Regular shaft & cuff control mesh generation ---

#[test]
fn shaft_and_cuff_control_mesh_all_bundled_mannequins() {
    for mannequin in [
        BuiltinMannequin::Cc0FemaleStandard,
        BuiltinMannequin::Cc0FemaleAthletic,
        BuiltinMannequin::Cc0FemaleGeneric,
    ] {
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        let built = build_control_mesh(&recipe, &ControlMeshConfig::default())
            .unwrap_or_else(|e| panic!("{mannequin:?} build failed: {e}"));

        assert!(built.report.shaft_quads > 0, "{mannequin:?}: expected shaft quads");
        assert!(built.report.cuff_quads > 0, "{mannequin:?}: expected cuff quads");
        assert_eq!(
            built.report.total_quads,
            built.report.shaft_quads + built.report.cuff_quads
        );
        assert!(built.control.rejected.is_empty(), "{mannequin:?}: {:?}", built.control.rejected);
        assert_eq!(built.control.quads.len(), built.mesh.quads.len());
        assert_eq!(
            2 * built.control.quads.len() + built.control.remaining_triangles.len(),
            built.mesh.tri_count()
        );

        for &ti in &built.control.remaining_triangles {
            assert!(
                !matches!(built.face_zones[ti], ControlZone::Shaft | ControlZone::Cuff),
                "{mannequin:?}: quad zone triangle {ti} leaked into remaining_triangles"
            );
        }
        for q in &built.control.quads {
            for &ti in &q.source_triangles {
                assert!(
                    !matches!(
                        built.face_zones[ti],
                        ControlZone::ToeCap | ControlZone::Foot | ControlZone::Heel | ControlZone::Ankle
                    ),
                    "{mannequin:?}: non-quad zone triangle {ti} promoted to quad"
                );
            }
        }

        let audit = audit_control_mesh(&built);
        assert!(audit.is_clean(), "{mannequin:?}: audit failed: {audit:#?}");

        let topo = crate::style_topology::inspect_style_topology(&built.mesh, &recipe.silhouette);
        assert!(topo.matches_style(), "{mannequin:?}: style topology failed: {topo:#?}");
    }
}

#[test]
fn cut_types_keep_toe_heel_waist_and_cut_edges_triangular() {
    for cut in [
        CutType::KneeHigh,
        CutType::OverKnee,
        CutType::Ankle,
        CutType::Pantyhose,
    ] {
        let mut recipe = Recipe::default();
        recipe.silhouette.cut_type = cut;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
        let built = build_control_mesh(&recipe, &ControlMeshConfig::default())
            .unwrap_or_else(|e| panic!("{cut:?} build failed: {e}"));

        assert!(built.control.rejected.is_empty());
        assert_eq!(built.control.quads.len(), built.mesh.quads.len());
        match cut {
            CutType::Ankle => {
                assert_eq!(built.report.shaft_quads, 0);
                assert!(built.report.cuff_quads > 0);
                assert!(built.report.foot_ankle_triangles > 0);
            }
            CutType::Pantyhose => {
                assert!(built.report.shaft_quads > 0);
                assert_eq!(built.report.cuff_quads, 0);
                assert!(built.report.waist_triangles > 0);
                assert!(built.report.cut_boundary_triangles > 0);
                for q in &built.control.quads {
                    assert_ne!(q.domain.chart, CHART_WAIST);
                }
            }
            CutType::KneeHigh | CutType::OverKnee => {
                assert!(built.report.shaft_quads > 0);
                assert!(built.report.cuff_quads > 0);
                assert!(built.report.foot_ankle_triangles > 0);
            }
            CutType::ThighHigh => unreachable!(),
        }

        let audit = audit_control_mesh(&built);
        assert!(audit.is_clean(), "{cut:?}: audit failed: {audit:#?}");
        let topo = crate::style_topology::inspect_style_topology(&built.mesh, &recipe.silhouette);
        if cut == CutType::Pantyhose {
            assert_eq!(topo.invalid_faces, 0, "{cut:?}: {topo:#?}");
            assert_eq!(topo.collapsed_faces, 0, "{cut:?}: {topo:#?}");
            assert_eq!(topo.duplicate_faces, 0, "{cut:?}: {topo:#?}");
            assert_eq!(topo.nonmanifold_edges, 0, "{cut:?}: {topo:#?}");
            assert_eq!(topo.pieces.len(), 2, "{cut:?}: {topo:#?}");
        } else {
            assert!(topo.matches_style(), "{cut:?}: style topology failed: {topo:#?}");
        }
    }

    // Open-toe cut keeps cut-boundary triangles at lower edge and omits toe cap.
    let mut open = Recipe::default();
    open.silhouette.open_toe = true;
    open.silhouette.s_start = 0.065;
    let built = build_control_mesh(&open, &ControlMeshConfig::default()).unwrap();
    assert!(built.report.cut_boundary_triangles > 0);
    assert!(!built.face_zones.contains(&ControlZone::ToeCap));
    let audit = audit_control_mesh(&built);
    assert!(audit.is_clean(), "open toe audit failed: {audit:#?}");
    let topo = crate::style_topology::inspect_style_topology(&built.mesh, &open.silhouette);
    assert!(topo.matches_style(), "open toe style topology failed: {topo:#?}");
}

#[test]
fn seam_copies_remain_distinct_and_never_paired() {
    let recipe = Recipe::default();
    let built = build_control_mesh(&recipe, &ControlMeshConfig::default()).unwrap();
    assert!(!built.seam_pairs.is_empty());
    for pair in &built.seam_pairs {
        assert_ne!(pair.lower_u_vertex, pair.upper_u_vertex);
        let lo = &built.mesh.vertices[pair.lower_u_vertex as usize];
        let hi = &built.mesh.vertices[pair.upper_u_vertex as usize];
        assert_eq!(lo.position, hi.position);
        assert_eq!(lo.uv[0], 0.0);
        assert_eq!(hi.uv[0], 1.0);
        assert_eq!(lo.uv[1], hi.uv[1]);
    }
    for q in &built.control.quads {
        let us = q.corners.map(|i| built.mesh.vertices[i as usize].uv[0]);
        let u_min = us.into_iter().fold(f32::INFINITY, f32::min);
        let u_max = us.into_iter().fold(f32::NEG_INFINITY, f32::max);
        assert!(u_max - u_min < 0.5, "quad straddles UV seam: {us:?}");
    }
    let audit = audit_control_mesh(&built);
    assert!(audit.seam_violations.is_empty());
    assert_eq!(audit.seam_closed_nonmanifold_edges, 0);
}

// --- B3: Watertight mixed-resolution transitions ---

#[test]
fn mixed_resolution_transitions_are_watertight_and_clean() {
    for (lower, shaft, cuff) in [(16usize, 24usize, 36usize), (20, 32, 24)] {
        let expected_transition_tris = 2 * ((lower + shaft) + (shaft + cuff));
        for open_toe in [false, true] {
            let mut recipe = Recipe::default();
            recipe.silhouette.open_toe = open_toe;
            if open_toe {
                recipe.silhouette.s_start = 0.065;
            }
            let cfg = ControlMeshConfig {
                lower_segments: lower,
                shaft_segments: shaft,
                cuff_segments: cuff,
                ..ControlMeshConfig::default()
            };
            let built = build_control_mesh(&recipe, &cfg).unwrap();
            assert_eq!(
                built.report.transition_triangles, expected_transition_tris,
                "config ({lower}, {shaft}, {cuff}) open_toe={open_toe}"
            );
            assert!(built.report.shaft_quads > 0);
            assert!(built.report.cuff_quads > 0);
            assert!(built.control.rejected.is_empty());

            let audit = audit_control_mesh(&built);
            assert!(
                audit.is_clean(),
                "config ({lower}, {shaft}, {cuff}) open_toe={open_toe}: {audit:#?}"
            );
            let topo = crate::style_topology::inspect_style_topology(&built.mesh, &recipe.silhouette);
            assert!(
                topo.matches_style(),
                "config ({lower}, {shaft}, {cuff}) open_toe={open_toe}: {topo:#?}"
            );
        }
    }
}

// --- B4: Native Q1 evaluation & diagonal invariance ---

#[test]
fn q1_eval_affine_exact_non_affine_and_winding_invariant() {
    let unit = Reference {
        metres: [1.0, 1.0],
        frequency: [1.0, 1.0],
    };
    let uv = [
        DVec2::new(0.0, 0.0),
        DVec2::new(1.0, 0.0),
        DVec2::new(1.0, 1.0),
        DVec2::new(0.0, 1.0),
    ];

    // Affine patch: exact zero error.
    let affine_p = uv.map(|u| DVec3::new(2.0 * u.x, 3.0 * u.y, 0.0));
    let ref_scaled = Reference {
        metres: [4.0, 1.5],
        frequency: [1.0, 1.0],
    };
    for (xi, eta) in [(0.25, 0.5), (0.75, 0.25), (0.5, 0.5)] {
        let s = eval_quad_q1(affine_p, uv, ref_scaled, xi, eta).unwrap();
        assert!((f64::from(s.strain.hoop) - 0.5).abs() < 1e-6);
        assert!((f64::from(s.strain.axial) - 2.0).abs() < 1e-6);
        assert!(f64::from(s.strain.shear).abs() < 1e-6);
        assert!((f64::from(s.strain.area) - 1.0).abs() < 1e-6);
    }

    // Non-affine bilinear patch: X = x(1+y), Y = y.
    let non_affine_p = [
        DVec3::ZERO,
        DVec3::X,
        DVec3::new(2.0, 1.0, 0.0),
        DVec3::Y,
    ];
    let s0 = eval_quad_q1(non_affine_p, uv, unit, 0.5, 0.25).unwrap();
    let s1 = eval_quad_q1(non_affine_p, uv, unit, 0.75, 0.5).unwrap();
    assert!((f64::from(s0.strain.area) - 1.25).abs() < 1e-6);
    assert!((f64::from(s1.strain.area) - 1.5).abs() < 1e-6);

    // Reversed winding (Right leg order [0, 3, 2, 1]) yields identical strain.
    let rev = [0, 3, 2, 1];
    let s0_rev = eval_quad_q1(
        rev.map(|i| non_affine_p[i]),
        rev.map(|i| uv[i]),
        unit,
        0.25,
        0.5,
    )
    .unwrap();
    assert!((s0.strain.hoop - s0_rev.strain.hoop).abs() < 1e-6);
    assert!((s0.strain.axial - s0_rev.strain.axial).abs() < 1e-6);
    assert!((s0.strain.shear - s0_rev.strain.shear).abs() < 1e-6);
    assert!((s0.strain.area - s0_rev.strain.area).abs() < 1e-6);

    // General curved/trapezoidal UV inversion roundtrip.
    let trap_uv = [
        DVec2::new(0.1, 0.2),
        DVec2::new(0.45, 0.22),
        DVec2::new(0.40, 0.55),
        DVec2::new(0.12, 0.52),
    ];
    let (xi_t, eta_t) = (0.37, 0.68);
    let target_uv = trap_uv[0]
        .lerp(trap_uv[1], xi_t)
        .lerp(trap_uv[3].lerp(trap_uv[2], xi_t), eta_t);
    let [xi_out, eta_out] = invert_quad_uv(trap_uv, target_uv).unwrap();
    assert!((xi_out - xi_t).abs() < 1e-10);
    assert!((eta_out - eta_t).abs() < 1e-10);
    let sample = eval_quad_q1_at_uv(non_affine_p, trap_uv, unit, target_uv).unwrap();
    let direct = eval_quad_q1(non_affine_p, trap_uv, unit, xi_t, eta_t).unwrap();
    assert!(sample.position_m.distance(direct.position_m) < 1e-10);
    assert_eq!(invert_quad_uv(trap_uv, DVec2::new(0.9, 0.9)), Err(EvalError::OutsideQuad));
}

#[test]
fn control_vertex_metrics_is_invariant_to_ac_vs_bd_quad_split() {
    let recipe = Recipe::default();
    let built = build_control_mesh(&recipe, &ControlMeshConfig::default()).unwrap();
    assert!(!built.control.quads.is_empty());

    let mut bd_mesh = built.mesh.clone();
    for q in &built.control.quads {
        let [a, b, c, d] = q.corners;
        let [t0, t1] = q.source_triangles;
        bd_mesh.indices[t0 * 3..t0 * 3 + 3].copy_from_slice(&[a, b, d]);
        bd_mesh.indices[t1 * 3..t1 * 3 + 3].copy_from_slice(&[b, c, d]);
    }
    let bd_control = extract(&bd_mesh, &built.face_domains).unwrap();
    assert!(bd_control.rejected.is_empty());
    assert_eq!(bd_control.quads.len(), built.control.quads.len());
    assert!(bd_control.quads.iter().all(|q| q.diagonal == Diagonal::Bd));

    let q1_ac = control_vertex_metrics(&built.mesh, &built.control, None).unwrap();
    let q1_bd = control_vertex_metrics(&bd_mesh, &bd_control, None).unwrap();
    let max_q1_diff = q1_ac
        .iter()
        .zip(&q1_bd)
        .flat_map(|(a, b)| (0..4).map(|k| (a[k] - b[k]).abs()))
        .fold(0.0_f32, f32::max);
    assert!(max_q1_diff < 1e-6, "native Q1 vertex metrics drifted across AC/BD flip: {max_q1_diff}");

    let tri_ac = crate::strain::vertex_metrics(&built.mesh.vertices, &built.mesh.indices);
    let tri_bd = crate::strain::vertex_metrics(&bd_mesh.vertices, &bd_mesh.indices);
    let max_tri_diff = tri_ac
        .iter()
        .zip(&tri_bd)
        .flat_map(|(a, b)| (0..4).map(|k| (a[k] - b[k]).abs()))
        .fold(0.0_f32, f32::max);
    assert!(
        max_tri_diff > 1e-4,
        "expected triangle vertex_metrics to differ across AC/BD flip (got {max_tri_diff})"
    );
}

#[test]
fn posed_control_mesh_q1_comparison_and_degenerate_rejection() {
    let recipe = Recipe::default();
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let reference = Reference::from_recipe(&recipe).unwrap();
    let built = build_control_mesh_for_body(&recipe, body.as_ref(), &ControlMeshConfig::default())
        .unwrap();

    for preset in [PosePreset::APose, PosePreset::WalkStride, PosePreset::Seated] {
        let pose = PoseParams {
            preset,
            ..Default::default()
        };
        let palette = crate::skin_palette::palette_mat4s(&reachin_body::evaluate_pose(
            body.skeleton(),
            &pose,
            0.0,
        ));
        let posed: Vec<GarmentVertex> = built
            .mesh
            .vertices
            .iter()
            .map(|v| {
                let mut out = *v;
                out.position = crate::skin_palette::skin_point(
                    Vec3::from_array(v.position),
                    &v.joints,
                    &v.weights,
                    &palette,
                )
                .to_array();
                out
            })
            .collect();
        let cmp = compare_quad_vs_triangle_splits(&built, reference, Some(&posed)).unwrap();
        assert_eq!(cmp.rejected_samples, 0, "{preset:?}");
        assert!(cmp.shaft.samples > 0 && cmp.cuff.samples > 0, "{preset:?}");
        for stats in [cmp.shaft, cmp.cuff] {
            for arr in [stats.mean_abs_ac_bd, stats.mean_abs_ac_q1, stats.mean_abs_bd_q1] {
                assert!(arr.iter().all(|x| x.is_finite()), "{preset:?}: {arr:?}");
            }
        }
    }

    // Collapsed posed vertices must return DegenerateSurface explicitly.
    let collapsed = vec![GarmentVertex::zeroed(); built.mesh.vertices.len()];
    assert_eq!(
        compare_quad_vs_triangle_splits(&built, reference, Some(&collapsed)),
        Err(EvalError::DegenerateSurface)
    );
}

// --- B5: Anomaly fallback gating ---

#[test]
fn anomalous_cells_fall_back_to_triangles_with_explicit_reasons() {
    let recipe = Recipe::default();
    let cfg = ControlMeshConfig {
        sides: [true, false],
        ..ControlMeshConfig::default()
    };
    let built = build_control_mesh(&recipe, &cfg).unwrap();
    let initial_quads = built.control.quads.len();
    assert!(initial_quads > 4);
    let q0 = built.control.quads[0];
    let q_other = built.control.quads[initial_quads / 2];

    // Helper: assert exact fallback reason and intact backing triangles.
    let check_case = |mesh: &GeneratedMesh,
                      domains: &[FaceDomain],
                      expected_reason: FallbackReason,
                      label: &str| {
        let (out, certified, fallbacks) =
            demote_anomalous_quads(mesh, domains, &cfg.quality).unwrap();
        assert!(certified.rejected.is_empty(), "{label}");
        assert_eq!(out.indices, mesh.indices, "{label}: backing triangles mutated");
        assert!(out.quads.len() < initial_quads, "{label}: anomalous quad survived");
        assert!(
            fallbacks.iter().any(|f| f.reason == expected_reason),
            "{label}: expected {expected_reason:?}, got {fallbacks:?}"
        );
    };

    // 1. Folded UV chart.
    let mut m_uv = built.mesh.clone();
    m_uv.vertices[q0.corners[2] as usize].uv = [
        m_uv.vertices[q0.corners[0] as usize].uv[0] - 0.05,
        m_uv.vertices[q0.corners[0] as usize].uv[1] - 0.05,
    ];
    check_case(&m_uv, &built.face_domains, FallbackReason::IrregularChart, "folded_uv");

    // 2. Collapsed edge / extreme aspect.
    let mut m_collapse = built.mesh.clone();
    m_collapse.vertices[q0.corners[2] as usize].position =
        m_collapse.vertices[q0.corners[1] as usize].position;
    check_case(
        &m_collapse,
        &built.face_domains,
        FallbackReason::IrregularGeometry,
        "collapsed_edge",
    );

    // 3. Extreme aspect ratio via tiny limit.
    let tight = QuadQualityLimits {
        max_aspect_ratio: 1.0001,
        ..QuadQualityLimits::default()
    };
    let (out_tight, cert_tight, fb_tight) =
        demote_anomalous_quads(&built.mesh, &built.face_domains, &tight).unwrap();
    assert!(cert_tight.rejected.is_empty());
    assert!(out_tight.quads.len() < initial_quads);
    assert!(fb_tight.iter().any(|f| f.reason == FallbackReason::ExtremeAspectOrSkew));

    // 4. Twisted non-planar warp scaled to trigger dihedral warp before aspect/skew limits.
    let mut m_warp = built.mesh.clone();
    let cs = q_other.corners;
    let avg_edge = (0..4)
        .map(|i| {
            let a = Vec3::from_array(m_warp.vertices[cs[i] as usize].position);
            let b = Vec3::from_array(m_warp.vertices[cs[(i + 1) % 4] as usize].position);
            a.distance(b)
        })
        .sum::<f32>()
        / 4.0;
    let n = Vec3::from_array(m_warp.vertices[cs[2] as usize].normal);
    let p = Vec3::from_array(m_warp.vertices[cs[2] as usize].position) + n * (1.5 * avg_edge);
    m_warp.vertices[cs[2] as usize].position = p.to_array();
    check_case(
        &m_warp,
        &built.face_domains,
        FallbackReason::ExcessivePlanarityWarp,
        "twisted_warp",
    );

    // 5. NaN vertex.
    let mut m_nan = built.mesh.clone();
    m_nan.vertices[q0.corners[0] as usize].position[0] = f32::NAN;
    check_case(&m_nan, &built.face_domains, FallbackReason::NonFiniteVertex, "nan_vertex");

    // 6. Cross-seam UV span.
    let mut m_seam = built.mesh.clone();
    m_seam.vertices[q0.corners[1] as usize].uv[0] = 0.99;
    m_seam.vertices[q0.corners[2] as usize].uv[0] = 0.01;
    check_case(&m_seam, &built.face_domains, FallbackReason::CrossSeamRejected, "cross_seam");

    // 7. Domain mismatch.
    let mut domains_bad = built.face_domains.clone();
    domains_bad[q0.source_triangles[1]].chart = 999;
    check_case(&built.mesh, &domains_bad, FallbackReason::DomainMismatch, "domain_mismatch");
}

#[test]
fn rejected_authored_cells_never_invent_provenance() {
    for nonmanifold in [false, true] {
        let mut mesh = cell();
        if nonmanifold {
            mesh.indices.extend([0, 2, 4]);
        } else {
            mesh.quads[0][3] = 99;
        }
        let domains = vec![LEFT; mesh.indices.len() / 3];
        let (out, control, events) =
            demote_anomalous_quads(&mesh, &domains, &QuadQualityLimits::default()).unwrap();
        assert_eq!(out.indices, mesh.indices);
        assert!(control.quads.is_empty());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].triangles, None);
        assert_eq!(events[0].domain, None);
    }

    let mesh = cell();
    let mut domains = [LEFT; 3];
    domains[2].chart += 1;
    let (_, _, events) =
        demote_anomalous_quads(&mesh, &domains, &QuadQualityLimits::default()).unwrap();
    assert_eq!(events[0].reason, FallbackReason::DomainMismatch);
    assert_eq!(events[0].triangles, None);
    assert_eq!(events[0].domain, None);
}

#[test]
fn nonfinite_quality_limits_cannot_accept_quad() {
    let mut mesh = cell();
    for vertex in &mut mesh.vertices {
        vertex.uv[0] *= 0.1;
        vertex.position[0] *= 20.0;
    }
    let corners = mesh.quads[0];
    assert_eq!(
        validate_quad_quality(&mesh, corners, &QuadQualityLimits::default()),
        Err(FallbackReason::ExtremeAspectOrSkew)
    );
    let limits = QuadQualityLimits {
        max_aspect_ratio: f64::NAN,
        ..QuadQualityLimits::default()
    };
    assert_eq!(
        validate_quad_quality(&mesh, corners, &limits),
        Err(FallbackReason::InvalidQualityLimits)
    );
    let (_, control, events) = demote_anomalous_quads(&mesh, &[LEFT; 3], &limits).unwrap();
    assert!(control.quads.is_empty());
    assert_eq!(events[0].triangles, Some([2, 0]));
    assert_eq!(events[0].domain, Some(LEFT));
}

#[test]
fn no_welt_upper_ring_stays_at_shaft_resolution() {
    let mut recipe = Recipe::default();
    recipe.silhouette.cut_type = CutType::ThighHigh;
    recipe.silhouette.welt_height = 0.0;
    let cfg = ControlMeshConfig {
        lower_segments: 12,
        shaft_segments: 24,
        ..ControlMeshConfig::default()
    };
    let built = build_control_mesh(&recipe, &cfg).unwrap();
    for side in [LegSide::Left, LegSide::Right] {
        let last = built.seam_pairs.iter().rev().find(|p| p.side == side).unwrap();
        assert_eq!(last.upper_u_vertex - last.lower_u_vertex, 24);
    }
    assert_eq!(built.report.transition_triangles, 2 * (12 + 24));
    assert_eq!(built.report.cut_boundary_triangles, 2 * 24 * 2);
}

#[test]
fn strain_refuses_f32_overflow_and_selects_actual_uv_diagonal() {
    use glam::{DVec2, DVec3};
    let reference = Reference { metres: [1.0; 2], frequency: [1.0; 2] };
    let uv = [DVec2::ZERO, DVec2::X, DVec2::ONE, DVec2::Y];
    let p = uv.map(|v| DVec3::new(v.x * 1e20, v.y * 1e20, 0.0));
    assert_eq!(
        eval_quad_q1(p, uv, reference, 0.5, 0.5),
        Err(EvalError::DegenerateSurface)
    );
    assert_eq!(
        eval_triangle_strain([p[0], p[1], p[2]], [uv[0], uv[1], uv[2]], reference),
        Err(EvalError::DegenerateSurface)
    );
    let trap = [DVec2::ZERO, DVec2::X, DVec2::new(4.0, 1.0), DVec2::Y];
    let target = trap[0].lerp(trap[1], 0.5).lerp(trap[3].lerp(trap[2], 0.5), 0.25);
    assert_eq!(target, DVec2::new(0.875, 0.25));
    assert_eq!(super::eval::split_triangles_at_uv(trap, target).0, [0, 2, 3]);
}

#[test]
fn audit_refuses_corrupt_source_partition_and_indices() {
    let mut built = build_control_mesh(&Recipe::default(), &ControlMeshConfig::default()).unwrap();
    assert!(audit_control_mesh(&built).is_clean());

    let last = built.control.remaining_triangles.pop().unwrap();
    assert!(!audit_control_mesh(&built).is_clean());
    built.control.remaining_triangles.push(last);
    built.control.remaining_triangles.push(last);
    assert!(!audit_control_mesh(&built).is_clean());
    built.control.remaining_triangles.pop();

    built.mesh.indices.push(0);
    assert!(!audit_control_mesh(&built).is_clean());
    built.mesh.indices.pop();
    let original = built.control.quads[0].corners[0];
    built.control.quads[0].corners[0] = u32::MAX;
    assert!(!audit_control_mesh(&built).is_clean());
    built.control.quads[0].corners[0] = original;
    let original = built.mesh.indices[0];
    built.mesh.indices[0] = u32::MAX;
    assert!(!audit_control_mesh(&built).is_clean());
    built.mesh.indices[0] = original;
    assert!(audit_control_mesh(&built).is_clean());
}
