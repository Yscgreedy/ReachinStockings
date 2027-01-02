//! Deterministic synthetic 2 s knee/ankle flex scenario and sensitivity
//! comparison helpers for offline external-contact replay (#245).

use reachin_core::external_contact::RigidTransform;

use super::{
    DynamicReplayError, ObstacleMotion, ObstacleMotionSample, ObstacleSnapshotFrame,
    ObstacleSurfaceKind, ReplayConfig, ReplayReport, SockMotionFrame, run_external_contact_replay,
};

/// Generated fixed-duration knee/ankle flex scenario for offline testing.
#[derive(Clone, Debug)]
pub struct FlexScenario {
    pub baseline_sock_vertices: Vec<[f64; 3]>,
    pub sock_triangles: Vec<[u32; 3]>,
    pub sock_frames: Vec<SockMotionFrame>,
    pub obstacle_frames: Vec<ObstacleSnapshotFrame>,
}

/// Compact summary row used for step-size, iteration, and LOD sensitivity checks.
#[derive(Clone, Debug, PartialEq)]
pub struct SensitivitySummary {
    pub label: String,
    pub dt_s: f64,
    pub max_substeps: usize,
    pub lod_triangle_count: usize,
    pub frame_count: usize,
    pub total_rollbacks: usize,
    pub total_ccd_certificates: usize,
    pub total_target_removed_events: usize,
    pub total_topology_reset_events: usize,
    pub min_distance_m: f64,
    pub max_displacement_m: f64,
}

fn build_subdivided_patch(
    x_min: f64,
    x_max: f64,
    z_min: f64,
    z_max: f64,
    y: f64,
    divisions: usize,
) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let n = divisions.max(1);
    let mut verts = Vec::with_capacity((n + 1) * (n + 1));
    let mut tris = Vec::with_capacity(2 * n * n);
    for j in 0..=n {
        let vz = z_min + (z_max - z_min) * (j as f64 / n as f64);
        for i in 0..=n {
            let vx = x_min + (x_max - x_min) * (i as f64 / n as f64);
            verts.push([vx, y, vz]);
        }
    }
    let stride = (n + 1) as u32;
    for j in 0..n as u32 {
        for i in 0..n as u32 {
            let a = j * stride + i;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            tris.push([a, c, b]);
            tris.push([b, c, d]);
        }
    }
    (verts, tris)
}

/// Builds a deterministic 2.0s knee/ankle flex trajectory (`extend/flex/hold/return`)
/// paired with a moving shoe plate (`OpenThinSheet`) and a seat obstacle
/// (`OpenThinSheet`). Optionally removes the shoe plate after `remove_after_s`.
pub fn build_knee_ankle_flex_scenario(
    dt_s: f64,
    lod_divisions: usize,
    remove_after_s: Option<f64>,
) -> FlexScenario {
    let dt = dt_s.max(0.01);
    let duration_s = 2.0_f64;
    let steps = (duration_s / dt).round().max(1.0) as usize;

    let (baseline_sock_vertices, sock_triangles) =
        build_subdivided_patch(-0.04, 0.04, -0.04, 0.04, 0.03, lod_divisions);
    let (shoe_plate_base, shoe_plate_tris) =
        build_subdivided_patch(-0.06, 0.06, -0.06, 0.06, 0.0, 1);
    let (seat_base, seat_tris) =
        build_subdivided_patch(-0.08, 0.08, -0.20, -0.10, 0.05, 1);

    let mut sock_frames = Vec::with_capacity(steps + 1);
    let mut obstacle_frames = Vec::with_capacity(steps + 1);

    for k in 0..=steps {
        let t = (k as f64 * dt).min(duration_s);
        let phase = if t < 0.5 {
            t / 0.5
        } else if t < 1.0 {
            1.0 - (t - 0.5) / 0.5 * 0.6
        } else if t < 1.5 {
            0.4
        } else {
            0.4 * (1.0 - (t - 1.5) / 0.5)
        };

        let sock_offset_y = 0.012 * phase;
        let sock_offset_z = 0.015 * phase;
        let sock_verts = baseline_sock_vertices
            .iter()
            .map(|p| [p[0], p[1] + sock_offset_y, p[2] + sock_offset_z])
            .collect();

        sock_frames.push(SockMotionFrame {
            timestamp_s: t,
            vertices: sock_verts,
            hard_radius_m: None,
            activation_radius_m: None,
        });

        let mut colliders = Vec::new();
        let shoe_active = remove_after_s.is_none_or(|cutoff| t <= cutoff);
        if shoe_active {
            colliders.push(ObstacleMotionSample {
                collider_id: "shoe_plate".into(),
                topology_revision: 1,
                active: true,
                surface_kind: ObstacleSurfaceKind::OpenThinSheet,
                base_vertices: shoe_plate_base.clone(),
                triangles: shoe_plate_tris.clone(),
                hard_radius_m: 0.001,
                activation_radius_m: 0.004,
                motion: ObstacleMotion::Rigid(RigidTransform {
                    translation: [0.0, 0.004 * phase, 0.01 * phase],
                    rotation_quat: [0.0, 0.0, 0.0, 1.0],
                }),
            });
        }
        colliders.push(ObstacleMotionSample {
            collider_id: "seat".into(),
            topology_revision: 1,
            active: true,
            surface_kind: ObstacleSurfaceKind::OpenThinSheet,
            base_vertices: seat_base.clone(),
            triangles: seat_tris.clone(),
            hard_radius_m: 0.001,
            activation_radius_m: 0.005,
            motion: ObstacleMotion::Rigid(RigidTransform::identity()),
        });

        obstacle_frames.push(ObstacleSnapshotFrame {
            timestamp_s: t,
            colliders,
        });
    }

    FlexScenario {
        baseline_sock_vertices,
        sock_triangles,
        sock_frames,
        obstacle_frames,
    }
}

/// Summarizes a `ReplayReport` into a sensitivity row for comparisons.
pub fn summarize_sensitivity(
    label: impl Into<String>,
    dt_s: f64,
    max_substeps: usize,
    lod_triangle_count: usize,
    report: &ReplayReport,
) -> SensitivitySummary {
    SensitivitySummary {
        label: label.into(),
        dt_s,
        max_substeps,
        lod_triangle_count,
        frame_count: report.frames.len(),
        total_rollbacks: report.total_rollbacks,
        total_ccd_certificates: report.total_ccd_certificates,
        total_target_removed_events: report.total_target_removed_events,
        total_topology_reset_events: report.total_topology_reset_events,
        min_distance_m: report.min_distance_m,
        max_displacement_m: report.max_displacement_m,
    }
}

/// Compares replay sensitivity at `dt_s` vs `dt_s / 2.0`.
pub fn compare_step_size_sensitivity(
    dt_s: f64,
    lod_divisions: usize,
    config: &ReplayConfig,
) -> Result<(SensitivitySummary, SensitivitySummary), DynamicReplayError> {
    let coarse = build_knee_ankle_flex_scenario(dt_s, lod_divisions, None);
    let coarse_rep = run_external_contact_replay(
        &coarse.baseline_sock_vertices,
        &coarse.sock_triangles,
        &coarse.sock_frames,
        &coarse.obstacle_frames,
        config,
    )?;
    let fine_dt = dt_s * 0.5;
    let fine = build_knee_ankle_flex_scenario(fine_dt, lod_divisions, None);
    let fine_rep = run_external_contact_replay(
        &fine.baseline_sock_vertices,
        &fine.sock_triangles,
        &fine.sock_frames,
        &fine.obstacle_frames,
        config,
    )?;
    Ok((
        summarize_sensitivity(
            "dt",
            dt_s,
            config.max_substeps,
            coarse.sock_triangles.len(),
            &coarse_rep,
        ),
        summarize_sensitivity(
            "dt/2",
            fine_dt,
            config.max_substeps,
            fine.sock_triangles.len(),
            &fine_rep,
        ),
    ))
}

/// Compares replay sensitivity across two substep/iteration budgets.
pub fn compare_iteration_sensitivity(
    dt_s: f64,
    lod_divisions: usize,
    low_substeps: usize,
    high_substeps: usize,
) -> Result<(SensitivitySummary, SensitivitySummary), DynamicReplayError> {
    let scenario = build_knee_ankle_flex_scenario(dt_s, lod_divisions, None);
    let low_cfg = ReplayConfig {
        max_substeps: low_substeps,
        ..ReplayConfig::default()
    };
    let high_cfg = ReplayConfig {
        max_substeps: high_substeps,
        ..ReplayConfig::default()
    };
    let low_rep = run_external_contact_replay(
        &scenario.baseline_sock_vertices,
        &scenario.sock_triangles,
        &scenario.sock_frames,
        &scenario.obstacle_frames,
        &low_cfg,
    )?;
    let high_rep = run_external_contact_replay(
        &scenario.baseline_sock_vertices,
        &scenario.sock_triangles,
        &scenario.sock_frames,
        &scenario.obstacle_frames,
        &high_cfg,
    )?;
    Ok((
        summarize_sensitivity(
            format!("substeps={low_substeps}"),
            dt_s,
            low_substeps,
            scenario.sock_triangles.len(),
            &low_rep,
        ),
        summarize_sensitivity(
            format!("substeps={high_substeps}"),
            dt_s,
            high_substeps,
            scenario.sock_triangles.len(),
            &high_rep,
        ),
    ))
}

/// Compares replay sensitivity across multiple sock mesh LOD subdivision levels.
pub fn compare_lod_sensitivity(
    dt_s: f64,
    lod_levels: &[usize],
    config: &ReplayConfig,
) -> Result<Vec<SensitivitySummary>, DynamicReplayError> {
    let mut out = Vec::with_capacity(lod_levels.len());
    for &div in lod_levels {
        let scenario = build_knee_ankle_flex_scenario(dt_s, div, None);
        let rep = run_external_contact_replay(
            &scenario.baseline_sock_vertices,
            &scenario.sock_triangles,
            &scenario.sock_frames,
            &scenario.obstacle_frames,
            config,
        )?;
        out.push(summarize_sensitivity(
            format!("lod={div}"),
            dt_s,
            config.max_substeps,
            scenario.sock_triangles.len(),
            &rep,
        ));
    }
    Ok(out)
}
