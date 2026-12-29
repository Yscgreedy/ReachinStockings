//! Integration tests for external contact dynamic replay, host obstacle
//! snapshots, and the #141 simultaneous-motion continuous contact gate (#245).

use reachin_core::external_contact::RigidTransform;
use reachin_geometry::continuous_contact::Verdict;
use reachin_geometry::external_contact::dynamic_replay::{
    DynamicReplayError, FeasibilityStatus, ObstacleMotion, ObstacleMotionSample,
    ObstacleSnapshotFrame, ObstacleSurfaceKind, ObstacleSweep, ReplayConfig, SockMotionFrame,
    StepOutcome, build_knee_ankle_flex_scenario, check_simultaneous_motion,
    compare_iteration_sensitivity, compare_lod_sensitivity, compare_step_size_sensitivity,
    run_external_contact_replay,
};

fn thin_sheet_quad(y: f64, half_x: f64, half_z: f64) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    (
        vec![
            [-half_x, y, -half_z],
            [half_x, y, -half_z],
            [half_x, y, half_z],
            [-half_x, y, half_z],
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    )
}

#[test]
fn issue_141_simultaneous_motion_midstep_crossing_is_blocked_and_rolled_back() {
    // At t=0 the sock triangle sits above the moving thin obstacle (clear).
    // At t=1 the sock triangle sits below the obstacle (also clear).
    // Under simultaneous linear motion both move across each other at t=0.5.
    let sock_start: Vec<[f64; 3]> =
        vec![[-0.02, 0.02, -0.02], [0.02, 0.02, -0.02], [0.0, 0.02, 0.02]];
    let sock_end: Vec<[f64; 3]> = vec![
        [-0.02, -0.02, -0.02],
        [0.02, -0.02, -0.02],
        [0.0, -0.02, 0.02],
    ];
    let sock_tris = vec![[0, 1, 2]];

    let obs_start: Vec<[f64; 3]> = vec![
        [-0.04, -0.02, -0.04],
        [0.04, -0.02, -0.04],
        [0.0, -0.02, 0.04],
    ];
    let obs_end: Vec<[f64; 3]> =
        vec![[-0.04, 0.02, -0.04], [0.04, 0.02, -0.04], [0.0, 0.02, 0.04]];
    let obs_tris = vec![[0, 2, 1]];

    // Endpoints are separated by 0.04 m (> combined hard radius 0.002 m).
    let start_gap: f64 = (sock_start[0][1] - obs_start[0][1]).abs();
    let end_gap: f64 = (sock_end[0][1] - obs_end[0][1]).abs();
    assert!(start_gap > 0.03);
    assert!(end_gap > 0.03);

    let check = check_simultaneous_motion(
        &sock_start,
        &sock_end,
        &sock_tris,
        0.001,
        0.005,
        &[ObstacleSweep {
            collider_id: "moving_thin_plate",
            piece_id: 1,
            surface_kind: ObstacleSurfaceKind::OpenThinSheet,
            triangles: &obs_tris,
            start_vertices: &obs_start,
            end_vertices: &obs_end,
            hard_radius_m: 0.001,
            activation_radius_m: 0.005,
        }],
    )
    .expect("simultaneous motion check should succeed");

    assert_ne!(
        check.verdict,
        Verdict::CertifiedClear,
        "#141 simultaneous-motion crossing must NOT be certified clear"
    );
    assert!(
        matches!(
            check.outcome,
            StepOutcome::BlockedContinuousContact { .. } | StepOutcome::Unknown { .. }
        ),
        "expected BlockedContinuousContact or Unknown, got {:?}",
        check.outcome
    );

    // Replay must roll back to the verified static sock state on frame 1.
    let sock_frames = vec![
        SockMotionFrame {
            timestamp_s: 0.0,
            vertices: sock_start.clone(),
            hard_radius_m: Some(0.001),
            activation_radius_m: Some(0.005),
        },
        SockMotionFrame {
            timestamp_s: 0.05,
            vertices: sock_end,
            hard_radius_m: Some(0.001),
            activation_radius_m: Some(0.005),
        },
    ];
    let obs_frames = vec![
        ObstacleSnapshotFrame {
            timestamp_s: 0.0,
            colliders: vec![ObstacleMotionSample {
                collider_id: "moving_thin_plate".into(),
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
                collider_id: "moving_thin_plate".into(),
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

    let report = run_external_contact_replay(
        &sock_start,
        &sock_tris,
        &sock_frames,
        &obs_frames,
        &ReplayConfig::default(),
    )
    .expect("replay should run and roll back cleanly");

    assert_eq!(report.total_rollbacks, 1);
    assert!(matches!(
        report.frames[1].feasibility_status,
        FeasibilityStatus::RolledBackContact | FeasibilityStatus::RolledBackUnknown
    ));
    assert_eq!(report.final_sock_vertices, sock_start);
}

#[test]
fn open_thin_sheet_two_sided_crossing_both_orientations_blocked() {
    // Crossing an OpenThinSheet from below-to-above AND above-to-below must both
    // be blocked because open sheets are two-sided (no inferred inside).
    let (sheet_verts, sheet_tris) = thin_sheet_quad(0.0, 0.05, 0.05);
    let sock_low = vec![[-0.01, -0.02, -0.01], [0.01, -0.02, -0.01], [0.0, -0.02, 0.01]];
    let sock_high = vec![[-0.01, 0.02, -0.01], [0.01, 0.02, -0.01], [0.0, 0.02, 0.01]];
    let sock_tris = vec![[0, 1, 2]];

    for (start, end, label) in [
        (&sock_low, &sock_high, "below_to_above"),
        (&sock_high, &sock_low, "above_to_below"),
    ] {
        let res = check_simultaneous_motion(
            start,
            end,
            &sock_tris,
            0.0005,
            0.002,
            &[ObstacleSweep {
                collider_id: "thin_sheet",
                piece_id: 1,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                triangles: &sheet_tris,
                start_vertices: &sheet_verts,
                end_vertices: &sheet_verts,
                hard_radius_m: 0.0005,
                activation_radius_m: 0.002,
            }],
        )
        .expect("check should succeed");
        assert_ne!(
            res.verdict,
            Verdict::CertifiedClear,
            "open thin sheet crossing ({label}) must not be certified clear"
        );
    }

    // Non-manifold / unclosed obstacle declared as Closed must fail closed as Unknown.
    let res_unknown = check_simultaneous_motion(
        &sock_high,
        &sock_high,
        &sock_tris,
        0.0005,
        0.002,
        &[ObstacleSweep {
            collider_id: "bad_closed_sheet",
            piece_id: 1,
            surface_kind: ObstacleSurfaceKind::Closed,
            triangles: &sheet_tris,
            start_vertices: &sheet_verts,
            end_vertices: &sheet_verts,
            hard_radius_m: 0.0005,
            activation_radius_m: 0.002,
        }],
    )
    .expect("check should fail closed");
    assert_eq!(res_unknown.verdict, Verdict::Unknown);
    assert!(matches!(res_unknown.outcome, StepOutcome::Unknown { .. }));
}

#[test]
fn fixed_2s_knee_ankle_flex_replay_with_midrun_removal_and_reset() {
    let scenario = build_knee_ankle_flex_scenario(0.1, 2, Some(1.0));
    let report = run_external_contact_replay(
        &scenario.baseline_sock_vertices,
        &scenario.sock_triangles,
        &scenario.sock_frames,
        &scenario.obstacle_frames,
        &ReplayConfig::default(),
    )
    .expect("2s flex replay should succeed");

    assert_eq!(report.frames.len(), scenario.sock_frames.len());
    assert_eq!(report.total_rollbacks, 0);
    assert!(report.total_ccd_certificates > 0);
    assert!(report.total_target_removed_events >= 1);
    assert!(report
        .frames
        .iter()
        .any(|f| f.feasibility_status == FeasibilityStatus::ResetToBaseline));

    // Frame immediately after removal restores verified static baseline.
    let reset_frame = report
        .frames
        .iter()
        .find(|f| f.target_removed_events > 0)
        .expect("must emit a target removal event");
    assert!(reset_frame
        .outcomes
        .iter()
        .any(|o| matches!(o, StepOutcome::TargetRemoved { collider_id } if collider_id == "shoe_plate")));
}

#[test]
fn stale_target_topology_revision_reset_and_timestamp_regression_controls() {
    let (sock_base, sock_tris) = thin_sheet_quad(0.03, 0.02, 0.02);
    let (obs_base_v1, obs_tris_v1) = thin_sheet_quad(0.0, 0.04, 0.04);
    let (obs_base_v2, obs_tris_v2) = thin_sheet_quad(0.005, 0.05, 0.05);

    // 1) Timestamp regression must be rejected.
    let bad_sock_frames = vec![
        SockMotionFrame {
            timestamp_s: 0.1,
            vertices: sock_base.clone(),
            hard_radius_m: None,
            activation_radius_m: None,
        },
        SockMotionFrame {
            timestamp_s: 0.05,
            vertices: sock_base.clone(),
            hard_radius_m: None,
            activation_radius_m: None,
        },
    ];
    let bad_obs_frames = vec![
        ObstacleSnapshotFrame {
            timestamp_s: 0.1,
            colliders: vec![],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.05,
            colliders: vec![],
        },
    ];
    let err = run_external_contact_replay(
        &sock_base,
        &sock_tris,
        &bad_sock_frames,
        &bad_obs_frames,
        &ReplayConfig::default(),
    )
    .expect_err("timestamp regression must be rejected");
    assert!(matches!(err, DynamicReplayError::InvalidTimestampSequence(_)));

    // 2) Active -> inactive (stale/lost target) never reads stale transform,
    //    and topology_revision change resets interpolation cleanly.
    let sock_frames = vec![
        SockMotionFrame {
            timestamp_s: 0.0,
            vertices: sock_base.clone(),
            hard_radius_m: None,
            activation_radius_m: None,
        },
        SockMotionFrame {
            timestamp_s: 0.1,
            vertices: sock_base.clone(),
            hard_radius_m: None,
            activation_radius_m: None,
        },
        SockMotionFrame {
            timestamp_s: 0.2,
            vertices: sock_base.clone(),
            hard_radius_m: None,
            activation_radius_m: None,
        },
        SockMotionFrame {
            timestamp_s: 0.3,
            vertices: sock_base.clone(),
            hard_radius_m: None,
            activation_radius_m: None,
        },
    ];
    // Frame 0: collider active at rev 1
    // Frame 1: collider rev bumped to 2 (with different geometry) -> TopologyReset
    // Frame 2: collider active=false (with bogus far transform) -> TargetRemoved, baseline restored
    // Frame 3: collider missing -> no stale read
    let obs_frames = vec![
        ObstacleSnapshotFrame {
            timestamp_s: 0.0,
            colliders: vec![ObstacleMotionSample {
                collider_id: "seat".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_base_v1.clone(),
                triangles: obs_tris_v1.clone(),
                hard_radius_m: 0.001,
                activation_radius_m: 0.004,
                motion: ObstacleMotion::Rigid(RigidTransform::identity()),
            }],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.1,
            colliders: vec![ObstacleMotionSample {
                collider_id: "seat".into(),
                topology_revision: 2,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_base_v2.clone(),
                triangles: obs_tris_v2.clone(),
                hard_radius_m: 0.001,
                activation_radius_m: 0.004,
                motion: ObstacleMotion::Rigid(RigidTransform::identity()),
            }],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.2,
            colliders: vec![ObstacleMotionSample {
                collider_id: "seat".into(),
                topology_revision: 2,
                active: false,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_base_v2,
                triangles: obs_tris_v2,
                hard_radius_m: 0.001,
                activation_radius_m: 0.004,
                // Stale transform must NEVER be read when active == false.
                motion: ObstacleMotion::Rigid(RigidTransform {
                    translation: [999.0, 999.0, 999.0],
                    rotation_quat: [0.0, 0.0, 0.0, 1.0],
                }),
            }],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.3,
            colliders: vec![],
        },
    ];

    let report = run_external_contact_replay(
        &sock_base,
        &sock_tris,
        &sock_frames,
        &obs_frames,
        &ReplayConfig::default(),
    )
    .expect("topology reset and target removal should be handled cleanly");

    assert_eq!(report.total_topology_reset_events, 1);
    assert_eq!(report.total_target_removed_events, 1);
    assert!(report.frames[1].outcomes.iter().any(|o| matches!(
        o,
        StepOutcome::TopologyReset {
            collider_id,
            prev_revision: 1,
            next_revision: 2
        } if collider_id == "seat"
    )));
    assert_eq!(
        report.frames[2].feasibility_status,
        FeasibilityStatus::ResetToBaseline
    );
    assert!(report.frames[2].min_distance_m.is_infinite());
    assert_eq!(report.final_sock_vertices, sock_base);
}

#[test]
fn sensitivity_checks_and_deterministic_repeated_run_parity() {
    let cfg = ReplayConfig::default();

    let (coarse, fine) =
        compare_step_size_sensitivity(0.2, 2, &cfg).expect("step-size sensitivity should run");
    assert!(fine.frame_count > coarse.frame_count);
    assert_eq!(coarse.total_rollbacks, 0);
    assert_eq!(fine.total_rollbacks, 0);

    let (sub1, sub2) =
        compare_iteration_sensitivity(0.2, 2, 1, 2).expect("iteration sensitivity should run");
    assert!(sub2.total_ccd_certificates >= sub1.total_ccd_certificates);

    let lods = compare_lod_sensitivity(0.25, &[1, 2], &cfg).expect("LOD sensitivity should run");
    assert_eq!(lods.len(), 2);
    assert!(lods[1].lod_triangle_count > lods[0].lod_triangle_count);

    // Deterministic repeated-run parity.
    let scenario = build_knee_ankle_flex_scenario(0.1, 2, Some(1.2));
    let run_a = run_external_contact_replay(
        &scenario.baseline_sock_vertices,
        &scenario.sock_triangles,
        &scenario.sock_frames,
        &scenario.obstacle_frames,
        &cfg,
    )
    .expect("run A should succeed");
    let run_b = run_external_contact_replay(
        &scenario.baseline_sock_vertices,
        &scenario.sock_triangles,
        &scenario.sock_frames,
        &scenario.obstacle_frames,
        &cfg,
    )
    .expect("run B should succeed");

    assert_eq!(run_a.total_rollbacks, run_b.total_rollbacks);
    assert_eq!(run_a.total_ccd_certificates, run_b.total_ccd_certificates);
    assert_eq!(
        run_a.total_target_removed_events,
        run_b.total_target_removed_events
    );
    assert_eq!(
        run_a.total_topology_reset_events,
        run_b.total_topology_reset_events
    );
    assert_eq!(run_a.min_distance_m, run_b.min_distance_m);
    assert_eq!(run_a.max_displacement_m, run_b.max_displacement_m);
    assert_eq!(run_a.final_sock_vertices, run_b.final_sock_vertices);
    for (fa, fb) in run_a.frames.iter().zip(run_b.frames.iter()) {
        assert_eq!(fa.feasibility_status, fb.feasibility_status);
        assert_eq!(fa.outcomes, fb.outcomes);
        assert_eq!(fa.min_distance_m, fb.min_distance_m);
    }
}
