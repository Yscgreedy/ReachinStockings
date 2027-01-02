//! Integration tests for hardened external contact dynamic replay, host obstacle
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
    let sock_start = vec![[-0.02, 0.02, -0.02], [0.02, 0.02, -0.02], [0.0, 0.02, 0.02]];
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
    let obs_end = vec![[-0.04, 0.02, -0.04], [0.04, 0.02, -0.04], [0.0, 0.02, 0.04]];
    let obs_tris = vec![[0, 2, 1]];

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
    assert!(matches!(
        check.outcome,
        StepOutcome::BlockedContinuousContact { .. } | StepOutcome::Unknown { .. }
    ));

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
    let (sheet_verts, sheet_tris) = thin_sheet_quad(0.0, 0.05, 0.05);
    let sock_low = vec![
        [-0.01, -0.02, -0.01],
        [0.01, -0.02, -0.01],
        [0.0, -0.02, 0.01],
    ];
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
    assert!(
        report
            .frames
            .iter()
            .any(|f| f.feasibility_status == FeasibilityStatus::ResetToBaseline)
    );

    let reset_frame = report
        .frames
        .iter()
        .find(|f| f.target_removed_events > 0)
        .expect("must emit a target removal event");
    assert!(reset_frame.outcomes.iter().any(
        |o| matches!(o, StepOutcome::TargetRemoved { collider_id } if collider_id == "shoe_plate")
    ));
}

#[test]
fn stale_target_topology_revision_reset_and_timestamp_regression_controls() {
    let (sock_base, sock_tris) = thin_sheet_quad(0.03, 0.02, 0.02);
    let (obs_base_v1, obs_tris_v1) = thin_sheet_quad(0.0, 0.04, 0.04);
    let (obs_base_v2, obs_tris_v2) = thin_sheet_quad(0.005, 0.05, 0.05);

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
    assert!(matches!(
        err,
        DynamicReplayError::InvalidTimestampSequence(_)
    ));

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
    let obs_frames = vec![
        ObstacleSnapshotFrame {
            timestamp_s: 0.0,
            colliders: vec![ObstacleMotionSample {
                collider_id: "seat".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_base_v1,
                triangles: obs_tris_v1,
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

#[test]
fn rejects_invalid_rigid_transform_and_duplicate_collider_id() {
    let (sock_base, sock_tris) = thin_sheet_quad(0.03, 0.02, 0.02);
    let (obs_base, obs_tris) = thin_sheet_quad(0.0, 0.04, 0.04);
    let sock_frames = vec![SockMotionFrame {
        timestamp_s: 0.0,
        vertices: sock_base.clone(),
        hard_radius_m: None,
        activation_radius_m: None,
    }];

    // Non-unit quaternion.
    let bad_quat = vec![ObstacleSnapshotFrame {
        timestamp_s: 0.0,
        colliders: vec![ObstacleMotionSample {
            collider_id: "obs".into(),
            topology_revision: 1,
            active: true,
            surface_kind: ObstacleSurfaceKind::OpenThinSheet,
            base_vertices: obs_base.clone(),
            triangles: obs_tris.clone(),
            hard_radius_m: 0.001,
            activation_radius_m: 0.004,
            motion: ObstacleMotion::Rigid(RigidTransform {
                translation: [0.0; 3],
                rotation_quat: [0.0, 0.0, 0.0, 2.0],
            }),
        }],
    }];
    assert!(matches!(
        run_external_contact_replay(
            &sock_base,
            &sock_tris,
            &sock_frames,
            &bad_quat,
            &ReplayConfig::default()
        ),
        Err(DynamicReplayError::InvalidRigidTransform { .. })
    ));

    // Non-finite translation.
    let bad_trans = vec![ObstacleSnapshotFrame {
        timestamp_s: 0.0,
        colliders: vec![ObstacleMotionSample {
            collider_id: "obs".into(),
            topology_revision: 1,
            active: true,
            surface_kind: ObstacleSurfaceKind::OpenThinSheet,
            base_vertices: obs_base.clone(),
            triangles: obs_tris.clone(),
            hard_radius_m: 0.001,
            activation_radius_m: 0.004,
            motion: ObstacleMotion::Rigid(RigidTransform {
                translation: [f64::NAN, 0.0, 0.0],
                rotation_quat: [0.0, 0.0, 0.0, 1.0],
            }),
        }],
    }];
    assert!(matches!(
        run_external_contact_replay(
            &sock_base,
            &sock_tris,
            &sock_frames,
            &bad_trans,
            &ReplayConfig::default()
        ),
        Err(DynamicReplayError::InvalidRigidTransform { .. })
    ));

    // Duplicate collider_id within the same frame.
    let sample = ObstacleMotionSample {
        collider_id: "dup".into(),
        topology_revision: 1,
        active: true,
        surface_kind: ObstacleSurfaceKind::OpenThinSheet,
        base_vertices: obs_base,
        triangles: obs_tris,
        hard_radius_m: 0.001,
        activation_radius_m: 0.004,
        motion: ObstacleMotion::Rigid(RigidTransform::identity()),
    };
    let dup_frame = vec![ObstacleSnapshotFrame {
        timestamp_s: 0.0,
        colliders: vec![sample.clone(), sample],
    }];
    assert!(matches!(
        run_external_contact_replay(
            &sock_base,
            &sock_tris,
            &sock_frames,
            &dup_frame,
            &ReplayConfig::default()
        ),
        Err(DynamicReplayError::DuplicateColliderId { .. })
    ));
}

#[test]
fn target_removal_baseline_reset_blocked_by_remaining_active_obstacle() {
    let (sock_baseline, sock_tris) = thin_sheet_quad(0.0, 0.02, 0.02);
    let (sock_safe, _) = thin_sheet_quad(0.04, 0.02, 0.02);
    let (obs_a, obs_tris) = thin_sheet_quad(-0.04, 0.04, 0.04);
    let (obs_b_blocking, _) = thin_sheet_quad(0.015, 0.04, 0.04);

    // Frame 0: sock is safely at y=0.04; obstacle A at y=-0.04.
    // Frame 1: obstacle A removed, obstacle B appears at y=0.015 right between sock_safe (0.04)
    //          and baseline (0.0). Resetting to baseline would cross obstacle B -> MUST fail closed!
    let sock_frames = vec![
        SockMotionFrame {
            timestamp_s: 0.0,
            vertices: sock_safe.clone(),
            hard_radius_m: Some(0.001),
            activation_radius_m: Some(0.004),
        },
        SockMotionFrame {
            timestamp_s: 0.1,
            vertices: sock_safe.clone(),
            hard_radius_m: Some(0.001),
            activation_radius_m: Some(0.004),
        },
    ];
    let obs_frames = vec![
        ObstacleSnapshotFrame {
            timestamp_s: 0.0,
            colliders: vec![ObstacleMotionSample {
                collider_id: "obs_a".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_a,
                triangles: obs_tris.clone(),
                hard_radius_m: 0.001,
                activation_radius_m: 0.004,
                motion: ObstacleMotion::Rigid(RigidTransform::identity()),
            }],
        },
        ObstacleSnapshotFrame {
            timestamp_s: 0.1,
            colliders: vec![ObstacleMotionSample {
                collider_id: "obs_b".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: obs_b_blocking,
                triangles: obs_tris,
                hard_radius_m: 0.001,
                activation_radius_m: 0.004,
                motion: ObstacleMotion::Rigid(RigidTransform::identity()),
            }],
        },
    ];

    let rep = run_external_contact_replay(
        &sock_baseline,
        &sock_tris,
        &sock_frames,
        &obs_frames,
        &ReplayConfig::default(),
    )
    .expect("replay should fail closed instead of teleporting through obs_b");
    assert_eq!(rep.total_target_removed_events, 1);
    assert_eq!(rep.total_rollbacks, 1);
    assert!(matches!(
        rep.frames[1].feasibility_status,
        FeasibilityStatus::RolledBackContact | FeasibilityStatus::RolledBackUnknown
    ));
    assert_eq!(rep.final_sock_vertices, sock_safe);

    // Control: the requested pose crosses B, but the selected reset path
    // does not. Only the trajectory that will be applied is relevant.
    let mut lower_obstacles = obs_frames;
    for p in &mut lower_obstacles[1].colliders[0].base_vertices {
        p[1] = -0.015;
    }
    let mut irrelevant_target = sock_frames;
    for p in &mut irrelevant_target[1].vertices {
        p[1] = -0.04;
    }
    let good = run_external_contact_replay(
        &sock_baseline,
        &sock_tris,
        &irrelevant_target,
        &lower_obstacles,
        &ReplayConfig::default(),
    )
    .unwrap();
    assert_eq!(
        good.frames[1].feasibility_status,
        FeasibilityStatus::ResetToBaseline
    );
    assert_eq!(good.final_sock_vertices, sock_baseline);
}

#[test]
fn exact_triangle_triangle_replay_metrics_catch_non_centroid_piercing() {
    // Large sock triangle at y=0.0; thin spike pierces near (0.04, 0.0, -0.05),
    // far from all 3 vertices and far from centroid (0.0, 0.0, -0.033).
    let sock_verts = vec![[-0.10, 0.0, -0.10], [0.10, 0.0, -0.10], [0.0, 0.0, 0.10]];
    let sock_tris = vec![[0, 1, 2]];
    let sock_area = 0.5 * 0.20 * 0.20;

    let spike_verts = vec![
        [0.04, -0.02, -0.06],
        [0.045, 0.02, -0.05],
        [0.035, -0.02, -0.04],
    ];
    let spike_tris = vec![[0, 1, 2]];

    let sock_frames = vec![SockMotionFrame {
        timestamp_s: 0.0,
        vertices: sock_verts.clone(),
        hard_radius_m: Some(0.0005),
        activation_radius_m: Some(0.002),
    }];
    let obs_frames = vec![ObstacleSnapshotFrame {
        timestamp_s: 0.0,
        colliders: vec![ObstacleMotionSample {
            collider_id: "spike".into(),
            topology_revision: 1,
            active: true,
            surface_kind: ObstacleSurfaceKind::OpenThinSheet,
            base_vertices: spike_verts,
            triangles: spike_tris,
            hard_radius_m: 0.0005,
            activation_radius_m: 0.002,
            motion: ObstacleMotion::Rigid(RigidTransform::identity()),
        }],
    }];

    let rep = run_external_contact_replay(
        &sock_verts,
        &sock_tris,
        &sock_frames,
        &obs_frames,
        &ReplayConfig::default(),
    )
    .expect("replay should report exact metrics");
    assert_eq!(rep.total_rollbacks, 1);
    assert_eq!(rep.frames[0].min_distance_m, 0.0);
    assert!(rep.frames[0].uncertified_distance_pairs > 0);
    assert!((rep.frames[0].penetration_area_m2 - sock_area).abs() < 1e-12);
}

#[test]
fn simultaneous_motion_collision_free_piece_ids() {
    let sock_start = vec![[-0.01, 0.04, -0.01], [0.01, 0.04, -0.01], [0.0, 0.04, 0.01]];
    let sock_tris = vec![[0, 1, 2]];
    let (obs1, obs_tris) = thin_sheet_quad(0.0, 0.02, 0.02);
    let (obs2, _) = thin_sheet_quad(-0.04, 0.02, 0.02);

    // Intentionally pass duplicate piece_id=1 on both obstacles; allocation must keep them disjoint.
    let check = check_simultaneous_motion(
        &sock_start,
        &sock_start,
        &sock_tris,
        0.0005,
        0.002,
        &[
            ObstacleSweep {
                collider_id: "obs_1",
                piece_id: 1,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                triangles: &obs_tris,
                start_vertices: &obs1,
                end_vertices: &obs1,
                hard_radius_m: 0.0005,
                activation_radius_m: 0.002,
            },
            ObstacleSweep {
                collider_id: "obs_2",
                piece_id: 1,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                triangles: &obs_tris,
                start_vertices: &obs2,
                end_vertices: &obs2,
                hard_radius_m: 0.0005,
                activation_radius_m: 0.002,
            },
        ],
    )
    .expect("duplicate piece_id should be reassigned cleanly");
    assert_eq!(check.verdict, Verdict::CertifiedClear);
}

#[test]
fn obstacle_free_frames_still_check_degenerate_endpoints_and_self_contact() {
    let (top, top_tris) = thin_sheet_quad(0.02, 0.02, 0.02);
    let (bottom, _) = thin_sheet_quad(-0.02, 0.02, 0.02);
    let mut triangles = top_tris.clone();
    triangles.extend(top_tris.iter().map(|t| t.map(|i| i + top.len() as u32)));
    let mut start = top.clone();
    start.extend_from_slice(&bottom);
    let mut target = bottom.clone();
    target.extend_from_slice(&top);
    let obstacles = [ObstacleSnapshotFrame {
        timestamp_s: 0.0,
        colliders: Vec::new(),
    }];
    let mut socks = [SockMotionFrame {
        timestamp_s: 0.0,
        vertices: target,
        hard_radius_m: None,
        activation_radius_m: None,
    }];
    let report = run_external_contact_replay(
        &start,
        &triangles,
        &socks,
        &obstacles,
        &ReplayConfig::default(),
    )
    .unwrap();
    assert_eq!(
        report.frames[0].feasibility_status,
        FeasibilityStatus::RolledBackContact
    );
    assert_eq!(report.final_sock_vertices, start);
    socks[0].vertices[2] = socks[0].vertices[1];
    assert!(matches!(
        run_external_contact_replay(
            &start,
            &triangles,
            &socks,
            &obstacles,
            &ReplayConfig::default()
        ),
        Err(DynamicReplayError::DegenerateTriangle { .. })
    ));
}

#[test]
fn replay_binds_revision_topology_and_reports_frame_relative_toi() {
    let (start, tris) = thin_sheet_quad(0.04, 0.02, 0.02);
    let (end, _) = thin_sheet_quad(-0.01, 0.02, 0.02);
    let (obstacle, obs_tris) = thin_sheet_quad(0.0, 0.04, 0.04);
    let sample = ObstacleMotionSample {
        collider_id: "plate".into(),
        topology_revision: 1,
        active: true,
        surface_kind: ObstacleSurfaceKind::OpenThinSheet,
        base_vertices: obstacle,
        triangles: obs_tris,
        hard_radius_m: 0.0005,
        activation_radius_m: 0.001,
        motion: ObstacleMotion::Rigid(RigidTransform::identity()),
    };
    let socks = [start.clone(), end]
        .into_iter()
        .enumerate()
        .map(|(i, vertices)| SockMotionFrame {
            timestamp_s: i as f64,
            vertices,
            hard_radius_m: Some(0.0005),
            activation_radius_m: Some(0.001),
        })
        .collect::<Vec<_>>();
    let mut obstacles = [0., 1.].map(|t| ObstacleSnapshotFrame {
        timestamp_s: t,
        colliders: vec![sample.clone()],
    });
    let solve = |obs: &[ObstacleSnapshotFrame], max_substeps| {
        run_external_contact_replay(
            &start,
            &tris,
            &socks,
            obs,
            &ReplayConfig {
                max_substeps,
                ..ReplayConfig::default()
            },
        )
    };
    let toi = |rep: reachin_geometry::external_contact::dynamic_replay::ReplayReport| {
        rep.frames[1]
            .outcomes
            .iter()
            .find_map(|o| match o {
                StepOutcome::BlockedContinuousContact { toi_lower } => Some(*toi_lower),
                _ => None,
            })
            .unwrap()
    };
    let a = toi(solve(&obstacles, 1).unwrap());
    let b = toi(solve(&obstacles, 4).unwrap());
    assert!(
        (0.75..=0.80).contains(&a) && (a - b).abs() < 1e-3,
        "whole-frame bounds {a} vs {b}"
    );

    obstacles[1].colliders[0].triangles.swap(0, 1);
    assert!(matches!(
        solve(&obstacles, 1),
        Err(DynamicReplayError::InconsistentObstacleTopology { .. })
    ));
    obstacles[1].colliders[0].topology_revision += 1;
    let revised = solve(&obstacles, 1).unwrap();
    assert!(
        revised.frames[1]
            .outcomes
            .iter()
            .any(|o| matches!(o, StepOutcome::TopologyReset { .. }))
    );
    obstacles[1].colliders[0]
        .triangles
        .clone_from(&sample.triangles);
    obstacles[1].colliders[0].topology_revision = 1;
    obstacles[1].colliders[0].surface_kind = ObstacleSurfaceKind::Closed;
    assert!(matches!(
        solve(&obstacles, 1),
        Err(DynamicReplayError::InconsistentObstacleTopology { .. })
    ));
}
