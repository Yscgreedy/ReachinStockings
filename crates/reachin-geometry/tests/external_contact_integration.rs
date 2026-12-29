//! End-to-end integration tests for the External Contact Chain (#182):
//! - `#243` `reachin_core::external_contact` (schema validation, transforms,
//!   `ExteriorShellOnly` rejection, unbounded SDF `DiagnosticOnly` downgrade)
//! - `#244` `reachin_geometry::external_contact::static_solver` (bilateral
//!   static clearance, 3-channel report, last-feasible preservation)
//! - `#245` `reachin_geometry::external_contact::dynamic_replay` (host obstacle
//!   snapshots, `#141` simultaneous-motion continuous contact gate, 2s flex
//!   replay, removal & topology-revision reset)
//!
//! All shoe plates, liners, and motion paths here are **nominal/synthetic
//! fixtures**. Distances are purely geometric clearance metrics and do **NOT**
//! claim physical shoe pressure, comfort, or real-time general CCD.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use reachin_core::external_contact::{
    ColliderCapability, ColliderSurface, EXTERNAL_CONTACT_SCHEMA_VERSION, ExternalCollider,
    ExternalColliderSet, ExternalContactError, FrictionSpec, LengthUnit, ObstacleCategory,
    RigidTransform, SdfGrid, SdfInterpolation, SignedStatus, ThicknessAllocation,
    from_nominal_shoe_panel, query_point, validate_collider_set,
};
use reachin_core::fabric::Source;
use reachin_core::thickness::ThicknessProfile;
use reachin_geometry::continuous_contact::Verdict;
use reachin_geometry::envelope::{Offsets, Policy};
use reachin_geometry::external_contact::dynamic_replay::{
    FeasibilityStatus, ObstacleMotion, ObstacleMotionSample, ObstacleSnapshotFrame,
    ObstacleSurfaceKind, ObstacleSweep, ReplayConfig, SockMotionFrame,
    build_knee_ankle_flex_scenario, check_simultaneous_motion, run_external_contact_replay,
};
use reachin_geometry::external_contact::static_solver::{
    AnalyticPlane, BilateralStaticRequest, BodyObstacle, Feasibility, SockMesh, SolverSettings,
    offsets_from_profile, solve_bilateral_static,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct ShoeFixture {
    cases: BTreeMap<String, ShoeCase>,
}

#[derive(Deserialize)]
struct ShoeCase {
    panel_bounds_m: [f64; 4],
    authored_interference_m: f64,
}

fn default_policy() -> Policy {
    Policy {
        inner_fraction: 0.5,
        buffer_m: 1e-4,
        air_m: 0.0,
    }
}

fn full_terry_offsets() -> Offsets {
    let coupons = ThicknessProfile::coupons(true);
    let terry = &coupons[3];
    assert!(
        (terry.caliper_mm - 2.0).abs() < 1e-12,
        "expected #172/#175 full terry coupon caliper_mm == 2.0, got {}",
        terry.caliper_mm
    );
    offsets_from_profile(terry, [1.0, 1.0], default_policy())
        .expect("full terry coupon offsets should build")
}

fn make_collider_set(colliders: Vec<ExternalCollider>) -> ExternalColliderSet {
    ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders,
    }
}

fn make_plane_collider(
    id: &str,
    category: ObstacleCategory,
    origin: [f64; 3],
    normal: [f64; 3],
    bounds: Option<[[f64; 3]; 2]>,
) -> ExternalCollider {
    ExternalCollider {
        collider_id: id.into(),
        category,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::AnalyticPlane {
            origin,
            normal,
            valid_domain_bounds: bounds,
        },
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.001,
            obstacle_thickness_m: 0.0,
            sock_fraction: 1.0,
            source: Source::Nominal,
        },
        friction: FrictionSpec {
            mu_static: 0.4,
            mu_kinetic: 0.3,
            source: Source::Nominal,
        },
    }
}

fn max_vertex_diff(a: &[[f64; 3]], b: &[[f64; 3]]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .flat_map(|(pa, pb)| (0..3).map(move |k| (pa[k] - pb[k]).abs()))
        .fold(0.0, f64::max)
}

#[test]
fn full_lifecycle_243_244_245_and_remove_restores_exact_baseline() {
    // --- Stage #243: ExteriorShellOnly must be rejected ---
    let rejected = validate_collider_set(&make_collider_set(vec![ExternalCollider {
        collider_id: "exterior_shoe_shell".into(),
        category: ObstacleCategory::ShoeLiner,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::ExteriorShellOnly,
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.001,
            obstacle_thickness_m: 0.001,
            sock_fraction: 0.5,
            source: Source::Nominal,
        },
        friction: FrictionSpec {
            mu_static: 0.4,
            mu_kinetic: 0.3,
            source: Source::Nominal,
        },
    }]));
    assert!(matches!(
        rejected,
        Err(ExternalContactError::ExteriorShellOnlyRejected { .. })
    ));

    // --- Stage #243: Validated shoe liner panel & geometric query ---
    let bounds = [-0.02_f64, 0.02, -0.02, 0.02];
    let liner = from_nominal_shoe_panel("shoe_liner_panel", bounds, 0.0006, 0.0);
    let validated = validate_collider_set(&make_collider_set(vec![liner]))
        .expect("nominal shoe panel should validate");
    assert_eq!(validated.colliders.len(), 1);
    assert_eq!(
        validated.colliders[0].capability,
        ColliderCapability::ConstraintGrade
    );

    let q_inside = query_point(&validated.colliders[0], [0.0, 0.005, 0.0]);
    assert_eq!(q_inside.sign, SignedStatus::Outside);
    assert!(q_inside.min_distance_m > 0.0);

    // --- Stage #244: Bilateral static solve with 3 channels ---
    let offsets = full_terry_offsets();
    let hard_thickness = offsets.inner_m + offsets.outer_m;
    let sock_y = hard_thickness + 0.001;
    let body_y = sock_y + hard_thickness + 0.001;

    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, body_y, 0.0],
        normal: [0.0, -1.0, 0.0],
    });
    let sock = SockMesh {
        vertices: vec![
            [-0.015, sock_y, -0.015],
            [0.015, sock_y, -0.015],
            [0.015, sock_y, 0.015],
            [-0.015, sock_y, 0.015],
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        normals: Some(vec![[0.0, -1.0, 0.0]; 4]),
        pinned: vec![false; 4],
    };

    let empty_set = validate_collider_set(&ExternalColliderSet::empty(0.0)).unwrap();
    let baseline = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &empty_set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(baseline.feasibility, Feasibility::Feasible);
    assert_eq!(max_vertex_diff(&baseline.positions, &sock.vertices), 0.0);
    assert_eq!(baseline.sock_to_obstacle.min_distance_m, None);
    assert_eq!(baseline.bare_skin_to_obstacle.min_distance_m, None);

    let static_report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &validated,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(static_report.feasibility, Feasibility::Feasible);
    assert!(static_report.sock_to_skin.min_distance_m.is_some());
    assert!(static_report.sock_to_obstacle.min_distance_m.is_some());
    assert!(static_report.bare_skin_to_obstacle.min_distance_m.is_some());
    assert_eq!(static_report.sock_to_obstacle.unknown_fraction, 0.0);
    assert_eq!(static_report.material_budget.flipped_faces, 0);

    // --- Stage #245: Dynamic replay -> remove obstacle -> exact baseline ---
    let obs_verts = vec![
        [-0.02, 0.0, -0.02],
        [0.02, 0.0, -0.02],
        [0.02, 0.0, 0.02],
        [-0.02, 0.0, 0.02],
    ];
    let obs_tris = vec![[0, 2, 1], [0, 3, 2]];
    let sock_frames = vec![
        SockMotionFrame {
            timestamp_s: 0.0,
            vertices: static_report.positions.clone(),
            hard_radius_m: Some(offsets.outer_m),
            activation_radius_m: Some(offsets.outer_m + 0.004),
        },
        SockMotionFrame {
            timestamp_s: 0.1,
            vertices: static_report.positions.clone(),
            hard_radius_m: Some(offsets.outer_m),
            activation_radius_m: Some(offsets.outer_m + 0.004),
        },
        SockMotionFrame {
            timestamp_s: 0.2,
            vertices: baseline.positions.clone(),
            hard_radius_m: Some(offsets.outer_m),
            activation_radius_m: Some(offsets.outer_m + 0.004),
        },
    ];
    let obs_frames = vec![
        ObstacleSnapshotFrame {
            timestamp_s: 0.0,
            colliders: vec![ObstacleMotionSample {
                collider_id: "shoe_liner_panel".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_verts.clone(),
                triangles: obs_tris.clone(),
                hard_radius_m: 0.0005,
                activation_radius_m: 0.004,
                motion: ObstacleMotion::Rigid(RigidTransform::identity()),
            }],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.1,
            colliders: vec![ObstacleMotionSample {
                collider_id: "shoe_liner_panel".into(),
                topology_revision: 1,
                active: false,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_verts,
                triangles: obs_tris,
                hard_radius_m: 0.0005,
                activation_radius_m: 0.004,
                motion: ObstacleMotion::Rigid(RigidTransform {
                    translation: [100.0, 100.0, 100.0],
                    rotation_quat: [0.0, 0.0, 0.0, 1.0],
                }),
            }],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.2,
            colliders: vec![],
        },
    ];

    let replay = run_external_contact_replay(
        &baseline.positions,
        &sock.triangles,
        &sock_frames,
        &obs_frames,
        &ReplayConfig::default(),
    )
    .expect("lifecycle replay should succeed");
    assert_eq!(replay.total_rollbacks, 0);
    assert_eq!(replay.total_target_removed_events, 1);
    assert_eq!(
        replay.frames[1].feasibility_status,
        FeasibilityStatus::ResetToBaseline
    );
    assert_eq!(
        max_vertex_diff(&replay.final_sock_vertices, &baseline.positions),
        0.0
    );

    // Confirm #244 static baseline restoration after obstacle removal.
    let restored = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &empty_set,
        offsets,
        last_feasible_positions: Some(&static_report.positions),
        settings: SolverSettings::default(),
    });
    assert_eq!(restored.feasibility, Feasibility::Feasible);
    assert_eq!(max_vertex_diff(&restored.positions, &baseline.positions), 0.0);
}

#[test]
fn twelve_nominal_shoe_plates_with_full_terry_coupon_and_replay_check() {
    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/fixtures/shoe_contact_reference_v1.json");
    let raw = fs::read_to_string(&fixture_path).expect("read shoe_contact_reference_v1.json");
    let fixture: ShoeFixture = serde_json::from_str(&raw).expect("parse shoe fixture");
    assert_eq!(fixture.cases.len(), 12, "expected all 12 nominal shoe plates");

    let offsets = full_terry_offsets();
    let hard_thickness = offsets.inner_m + offsets.outer_m;
    assert!(
        hard_thickness >= 0.002,
        "full terry hard thickness should be at least 2.0 mm, got {hard_thickness}"
    );

    for (name, case) in &fixture.cases {
        let [x0, x1, z0, z1] = case.panel_bounds_m;
        let mx = 0.1 * (x1 - x0);
        let mz = 0.1 * (z1 - z0);
        let sock_y = hard_thickness + case.authored_interference_m.max(0.0005);
        let body_y = sock_y + hard_thickness + 0.001;

        // #243 validation
        let collider = from_nominal_shoe_panel(
            name,
            case.panel_bounds_m,
            case.authored_interference_m,
            0.0,
        );
        let set = validate_collider_set(&make_collider_set(vec![collider]))
            .unwrap_or_else(|e| panic!("case {name} failed #243 validation: {e}"));

        // #244 bilateral static solve with #172/#175 full terry coupon
        let body = BodyObstacle::Plane(AnalyticPlane {
            origin: [0.0, body_y, 0.0],
            normal: [0.0, -1.0, 0.0],
        });
        let sock = SockMesh {
            vertices: vec![
                [x0 + mx, sock_y, z0 + mz],
                [x1 - mx, sock_y, z0 + mz],
                [x1 - mx, sock_y, z1 - mz],
                [x0 + mx, sock_y, z1 - mz],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            normals: Some(vec![[0.0, -1.0, 0.0]; 4]),
            pinned: vec![false; 4],
        };
        let report = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert_eq!(
            report.feasibility,
            Feasibility::Feasible,
            "case {name} failed #244 static solve: {:?}",
            report.feasibility
        );
        assert_eq!(report.sock_to_obstacle.unknown_fraction, 0.0);
        assert!(report.sock_to_skin.min_distance_m.is_some());
        assert!(report.bare_skin_to_obstacle.min_distance_m.is_some());
        assert!(report.sock_to_obstacle.min_distance_m.unwrap() >= 0.0);
        assert_eq!(report.material_budget.flipped_faces, 0);

        // #245 continuous contact check on the solved static pose against the plate
        let plate_verts = vec![
            [x0, 0.0, z0],
            [x1, 0.0, z0],
            [x1, 0.0, z1],
            [x0, 0.0, z1],
        ];
        let plate_tris = vec![[0, 2, 1], [0, 3, 2]];
        let check = check_simultaneous_motion(
            &report.positions,
            &report.positions,
            &sock.triangles,
            offsets.outer_m,
            offsets.outer_m + 0.002,
            &[ObstacleSweep {
                collider_id: name,
                piece_id: 1,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                triangles: &plate_tris,
                start_vertices: &plate_verts,
                end_vertices: &plate_verts,
                hard_radius_m: 0.0005,
                activation_radius_m: 0.002,
            }],
        )
        .unwrap_or_else(|e| panic!("case {name} failed #245 check: {e}"));
        assert_eq!(
            check.verdict,
            Verdict::CertifiedClear,
            "case {name} should be CertifiedClear under #245 replay check"
        );
    }

    // Exercise the 2s knee/ankle flex scenario with mid-run removal & reset.
    let scenario = build_knee_ankle_flex_scenario(0.1, 2, Some(1.0));
    let replay = run_external_contact_replay(
        &scenario.baseline_sock_vertices,
        &scenario.sock_triangles,
        &scenario.sock_frames,
        &scenario.obstacle_frames,
        &ReplayConfig::default(),
    )
    .expect("2s knee/ankle flex replay should succeed");
    assert_eq!(replay.total_rollbacks, 0);
    assert!(replay.total_ccd_certificates > 0);
    assert!(replay.total_target_removed_events >= 1);
    assert!(
        replay
            .frames
            .iter()
            .any(|f| f.feasibility_status == FeasibilityStatus::ResetToBaseline)
    );
}

#[test]
fn issue_141_negative_control_rollback_preserves_244_static_baseline() {
    let offsets = full_terry_offsets();
    let hard_thickness = offsets.inner_m + offsets.outer_m;

    // Initial verified #244 static baseline above the obstacle at y = +0.02 m.
    let sock_start = vec![
        [-0.02, 0.02, -0.02],
        [0.02, 0.02, -0.02],
        [0.0, 0.02, 0.02],
    ];
    let sock_end = vec![
        [-0.02, -0.02, -0.02],
        [0.02, -0.02, -0.02],
        [0.0, -0.02, 0.02],
    ];
    let sock_tris = vec![[0, 1, 2]];

    let obs_start = vec![
        [-0.04, -0.02, -0.04],
        [0.04, -0.02, -0.04],
        [0.0, -0.02, 0.04],
    ];
    let obs_end = vec![
        [-0.04, 0.02, -0.04],
        [0.04, 0.02, -0.04],
        [0.0, 0.02, 0.04],
    ];
    let obs_tris = vec![[0, 2, 1]];

    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.02 + hard_thickness + 0.002, 0.0],
        normal: [0.0, -1.0, 0.0],
    });
    let sock_mesh = SockMesh {
        vertices: sock_start.clone(),
        triangles: sock_tris.clone(),
        normals: Some(vec![[0.0, -1.0, 0.0]; 3]),
        pinned: vec![false; 3],
    };
    let start_set = validate_collider_set(&make_collider_set(vec![make_plane_collider(
        "moving_plate",
        ObstacleCategory::ExternalObstacle,
        [0.0, -0.02, 0.0],
        [0.0, 1.0, 0.0],
        None,
    )]))
    .unwrap();
    let static_baseline = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock_mesh,
        body: &body,
        colliders: &start_set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(static_baseline.feasibility, Feasibility::Feasible);

    // #141 simultaneous crossing: clear endpoints at t=0 and t=1, crossing at t=0.5.
    let sock_frames = vec![
        SockMotionFrame {
            timestamp_s: 0.0,
            vertices: static_baseline.positions.clone(),
            hard_radius_m: Some(offsets.outer_m),
            activation_radius_m: Some(offsets.outer_m + 0.004),
        },
        SockMotionFrame {
            timestamp_s: 0.05,
            vertices: sock_end,
            hard_radius_m: Some(offsets.outer_m),
            activation_radius_m: Some(offsets.outer_m + 0.004),
        },
    ];
    let obs_frames = vec![
        ObstacleSnapshotFrame {
            timestamp_s: 0.0,
            colliders: vec![ObstacleMotionSample {
                collider_id: "moving_plate".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_start.clone(),
                triangles: obs_tris.clone(),
                hard_radius_m: 0.001,
                activation_radius_m: 0.005,
                motion: ObstacleMotion::Deformed(obs_start),
            }],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.05,
            colliders: vec![ObstacleMotionSample {
                collider_id: "moving_plate".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_end.clone(),
                triangles: obs_tris,
                hard_radius_m: 0.001,
                activation_radius_m: 0.005,
                motion: ObstacleMotion::Deformed(obs_end),
            }],
        },
    ];

    let replay = run_external_contact_replay(
        &static_baseline.positions,
        &sock_tris,
        &sock_frames,
        &obs_frames,
        &ReplayConfig::default(),
    )
    .expect("replay should record rollback rather than panicking");
    assert_eq!(replay.total_rollbacks, 1);
    assert!(matches!(
        replay.frames[1].feasibility_status,
        FeasibilityStatus::RolledBackContact | FeasibilityStatus::RolledBackUnknown
    ));
    assert_eq!(
        max_vertex_diff(&replay.final_sock_vertices, &static_baseline.positions),
        0.0,
        "rollback must preserve the verified #244 static baseline exactly"
    );
}

#[test]
fn unbounded_diagnostic_only_sdf_is_rejected_and_never_certified() {
    let offsets = full_terry_offsets();
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let sock = SockMesh {
        vertices: vec![
            [-0.02, 0.005, -0.02],
            [0.02, 0.005, -0.02],
            [0.02, 0.005, 0.02],
            [-0.02, 0.005, 0.02],
        ],
        triangles: vec![[0, 2, 1], [0, 3, 2]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 4]),
        pinned: vec![false; 4],
    };

    let mut sdf_collider = make_plane_collider(
        "unbounded_sdf_liner",
        ObstacleCategory::ShoeLiner,
        [0.0, 0.02, 0.0],
        [0.0, -1.0, 0.0],
        None,
    );
    sdf_collider.sdf = Some(SdfGrid {
        origin: [0.0, 0.0, 0.0],
        voxel_size_m: 0.01,
        dims: [2, 2, 2],
        values: vec![0.01; 8],
        interpolation: SdfInterpolation::Trilinear,
        error_bound_m: None,
    });

    // #243 downgrades missing error_bound_m to DiagnosticOnly.
    let validated = validate_collider_set(&make_collider_set(vec![sdf_collider]))
        .expect("unbounded SDF should downgrade instead of silently claiming constraint grade");
    assert_eq!(
        validated.colliders[0].capability,
        ColliderCapability::DiagnosticOnly
    );

    let q = query_point(&validated.colliders[0], [0.0, 0.005, 0.0]);
    assert_eq!(q.capability, ColliderCapability::DiagnosticOnly);

    // #244 refuses to certify DiagnosticOnly colliders without last_feasible.
    let infeasible = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &validated,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        infeasible.feasibility,
        Feasibility::Infeasible { .. }
    ));

    // With last_feasible, #244 preserves it unchanged rather than solving against DiagnosticOnly.
    let preserved = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &validated,
        offsets,
        last_feasible_positions: Some(&sock.vertices),
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        preserved.feasibility,
        Feasibility::PreservedLastFeasible { .. }
    ));
    assert_eq!(max_vertex_diff(&preserved.positions, &sock.vertices), 0.0);
}
