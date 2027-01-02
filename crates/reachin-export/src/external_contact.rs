//! CPU-only JSON facade for external-contact bilateral static solving (#244)
//! and offline dynamic continuous-contact replay (#245).
//!
//! Enforces strict schema/input/work budgets, preserves input bytes untouched,
//! and emits deterministic receipts (omitting wall-clock timing fields).
//! All outputs represent purely geometric clearance — never physical pressure,
//! comfort, or real-time generic CCD.

use reachin_core::external_contact::{
    ColliderSurface, ExternalColliderSet, validate_collider_set,
};
use reachin_core::thickness::{Receipt, ThicknessProfile};
use reachin_geometry::envelope::{Offsets, Policy};
use reachin_geometry::external_contact::dynamic_replay::{
    ObstacleSnapshotFrame, ReplayConfig, SockMotionFrame, run_external_contact_replay,
};
use reachin_geometry::external_contact::static_solver::{
    BilateralStaticRequest, BodyObstacle, SockMesh, SolverSettings, offsets_from_profile,
    solve_bilateral_static,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Maximum JSON request payload size accepted by the CLI entrypoints.
pub const MAX_INPUT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_COLLIDERS: usize = 64;
const MAX_SOCK_VERTICES: usize = 10_000;
const MAX_SOCK_TRIANGLES: usize = 20_000;
const MAX_OBS_TRIANGLES: usize = 20_000;
const MAX_ITERATIONS: usize = 512;
const MAX_FRAMES: usize = 512;
const MAX_SUBSTEPS: usize = 16;
const MAX_PAIR_WORK: usize = 20_000_000;

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum ThicknessInput {
    Explicit {
        inner_m: f64,
        outer_m: f64,
    },
    Coupon {
        coupon_index: usize,
        #[serde(default = "default_stretch")]
        stretch: [f64; 2],
        #[serde(default = "default_inner_fraction")]
        inner_fraction: f64,
        #[serde(default = "default_buffer_m")]
        buffer_m: f64,
        #[serde(default)]
        air_m: f64,
    },
}

fn default_stretch() -> [f64; 2] {
    [1.0, 1.0]
}

fn default_inner_fraction() -> f64 {
    0.5
}

fn default_buffer_m() -> f64 {
    1e-4
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StaticRequest {
    schema_version: u32,
    sock: SockMesh,
    body: BodyObstacle,
    collider_set: ExternalColliderSet,
    thickness: ThicknessInput,
    #[serde(default)]
    last_feasible_positions: Option<Vec<[f64; 3]>>,
    #[serde(default)]
    settings: Option<SolverSettings>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplayRequest {
    schema_version: u32,
    baseline_sock_vertices: Vec<[f64; 3]>,
    sock_triangles: Vec<[u32; 3]>,
    sock_frames: Vec<SockMotionFrame>,
    obstacle_frames: Vec<ObstacleSnapshotFrame>,
    #[serde(default)]
    config: Option<ReplayConfig>,
}

fn finite_opt(v: f64) -> Option<f64> {
    if v.is_finite() { Some(v) } else { None }
}

fn sha256_hex(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn collider_tri_count(surface: &ColliderSurface) -> usize {
    match surface {
        ColliderSurface::ClosedSolid { triangles, .. }
        | ColliderSurface::OpenSingleSided { triangles, .. }
        | ColliderSurface::ThinSheet { triangles, .. } => triangles.len(),
        _ => 0,
    }
}

fn build_offsets(input: &ThicknessInput) -> Result<Offsets, String> {
    match *input {
        ThicknessInput::Explicit { inner_m, outer_m } => {
            if !inner_m.is_finite()
                || !outer_m.is_finite()
                || inner_m < 1e-7
                || outer_m < 1e-7
                || !(inner_m + outer_m).is_finite()
            {
                return Err(
                    "explicit thickness requires finite inner_m and outer_m >= 1e-7 m".into(),
                );
            }
            let total = inner_m + outer_m;
            Ok(Offsets {
                material: Receipt {
                    thickness_m: total,
                    ..Receipt::default()
                },
                inner_m,
                outer_m,
                soft_inner_m: inner_m,
                soft_outer_m: outer_m,
                air_m: 0.0,
            })
        }
        ThicknessInput::Coupon {
            coupon_index,
            stretch,
            inner_fraction,
            buffer_m,
            air_m,
        } => {
            let coupons = ThicknessProfile::coupons(true);
            let profile = coupons
                .get(coupon_index)
                .ok_or_else(|| format!("coupon_index {coupon_index} out of range (0..4)"))?;
            offsets_from_profile(
                profile,
                stretch,
                Policy {
                    inner_fraction,
                    buffer_m,
                    air_m,
                },
            )
        }
    }
}

/// Validates and evaluates a JSON request for the `#244` bilateral static solver.
pub fn eval_static_json(raw: &[u8]) -> Result<Value, String> {
    let req: StaticRequest = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    if req.schema_version != 1 {
        return Err("unsupported external-contact-static schema version".into());
    }
    if req.collider_set.colliders.len() > MAX_COLLIDERS {
        return Err("external-contact-static collider count exceeds budget".into());
    }
    if req.sock.vertices.len() > MAX_SOCK_VERTICES
        || req.sock.triangles.len() > MAX_SOCK_TRIANGLES
    {
        return Err("external-contact-static sock mesh exceeds budget".into());
    }
    let body_tris = match &req.body {
        BodyObstacle::Plane(_) => 0,
        BodyObstacle::Mesh { triangles, .. } => triangles.len(),
    };
    if body_tris > MAX_OBS_TRIANGLES {
        return Err("external-contact-static body mesh exceeds budget".into());
    }
    let mut obs_tris = body_tris;
    for c in &req.collider_set.colliders {
        if c.collider_id.len() > 128 {
            return Err("collider ID exceeds 128 UTF-8 bytes".into());
        }
        obs_tris = obs_tris.saturating_add(collider_tri_count(&c.surface));
    }
    if obs_tris > MAX_OBS_TRIANGLES {
        return Err("external-contact-static obstacle triangle count exceeds budget".into());
    }
    let pair_work = req.sock.triangles.len().saturating_mul(obs_tris.max(1));
    if pair_work > MAX_PAIR_WORK {
        return Err("external-contact-static triangle-pair work exceeds budget".into());
    }

    let settings = req.settings.unwrap_or_default();
    if settings.max_iterations > MAX_ITERATIONS {
        return Err("external-contact-static max_iterations exceeds budget".into());
    }
    let offsets = build_offsets(&req.thickness)?;
    let validated = validate_collider_set(&req.collider_set).map_err(|e| e.to_string())?;

    let report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &req.sock,
        body: &req.body,
        colliders: &validated,
        offsets,
        last_feasible_positions: req.last_feasible_positions.as_deref(),
        settings,
    });

    Ok(json!({
        "schema_version": 1,
        "input_sha256": sha256_hex(raw),
        "scope": "bilateral_static_geometric_clearance_not_pressure_or_comfort",
        "collider_warnings": validated.warnings,
        "feasibility": report.feasibility,
        "positions": report.positions,
        "sock_to_skin": report.sock_to_skin,
        "sock_to_obstacle": report.sock_to_obstacle,
        "bare_skin_to_obstacle": report.bare_skin_to_obstacle,
        "local_thickness_m": report.local_thickness_m,
        "max_displacement_m": finite_opt(report.max_displacement_m),
        "material_budget": {
            "reference_area_m2": finite_opt(report.material_budget.reference_area_m2),
            "solved_area_m2": finite_opt(report.material_budget.solved_area_m2),
            "area_margin_ratio": finite_opt(report.material_budget.area_margin_ratio),
            "flipped_faces": report.material_budget.flipped_faces,
        },
        "residual_m": finite_opt(report.residual_m),
        "iterations": report.iterations,
        "diagnostics": report.diagnostics,
    }))
}

/// Validates and evaluates a JSON request for the `#245` offline dynamic replay.
///
/// Wall-clock timings (`step_cost_us` / `total_step_cost_us`) are omitted so
/// repeated runs emit byte-identical JSON receipts.
pub fn eval_replay_json(raw: &[u8]) -> Result<Value, String> {
    let req: ReplayRequest = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    if req.schema_version != 1 {
        return Err("unsupported external-contact-replay schema version".into());
    }
    if req.baseline_sock_vertices.len() > MAX_SOCK_VERTICES
        || req.sock_triangles.len() > MAX_SOCK_TRIANGLES
    {
        return Err("external-contact-replay sock mesh exceeds budget".into());
    }
    if req.sock_frames.len() > MAX_FRAMES || req.obstacle_frames.len() > MAX_FRAMES {
        return Err("external-contact-replay frame count exceeds budget".into());
    }
    let config = req.config.unwrap_or_default();
    if config.max_substeps > MAX_SUBSTEPS {
        return Err("external-contact-replay max_substeps exceeds budget".into());
    }

    let mut total_pair_work = 0usize;
    for frame in &req.obstacle_frames {
        if frame.colliders.len() > MAX_COLLIDERS {
            return Err("external-contact-replay collider count exceeds budget".into());
        }
        let mut frame_obs_tris = 0usize;
        for c in &frame.colliders {
            if c.collider_id.len() > 128 {
                return Err("collider ID exceeds 128 UTF-8 bytes".into());
            }
            if c.active {
                frame_obs_tris = frame_obs_tris.saturating_add(c.triangles.len());
            }
        }
        if frame_obs_tris > MAX_OBS_TRIANGLES {
            return Err("external-contact-replay obstacle triangle count exceeds budget".into());
        }
        let frame_work = req
            .sock_triangles
            .len()
            .saturating_mul(frame_obs_tris.max(1))
            .saturating_mul(config.max_substeps.max(1));
        total_pair_work = total_pair_work.saturating_add(frame_work);
    }
    if total_pair_work > MAX_PAIR_WORK {
        return Err("external-contact-replay triangle-pair work exceeds budget".into());
    }

    let report = run_external_contact_replay(
        &req.baseline_sock_vertices,
        &req.sock_triangles,
        &req.sock_frames,
        &req.obstacle_frames,
        &config,
    )
    .map_err(|e| e.to_string())?;

    let frames: Vec<Value> = report
        .frames
        .iter()
        .map(|f| {
            json!({
                "frame_index": f.frame_index,
                "timestamp_s": f.timestamp_s,
                "min_distance_m": finite_opt(f.min_distance_m),
                "penetration_area_m2": finite_opt(f.penetration_area_m2),
                "thickness_bound_m": finite_opt(f.thickness_bound_m),
                "slip_m": finite_opt(f.slip_m),
                "max_displacement_m": finite_opt(f.max_displacement_m),
                "feasibility_status": f.feasibility_status,
                "rollback_count": f.rollback_count,
                "ccd_certificates": f.ccd_certificates,
                "target_removed_events": f.target_removed_events,
                "topology_reset_events": f.topology_reset_events,
                "outcomes": f.outcomes,
            })
        })
        .collect();

    Ok(json!({
        "schema_version": 1,
        "input_sha256": sha256_hex(raw),
        "scope": "offline_continuous_contact_replay_not_realtime_ccd_or_pressure",
        "total_rollbacks": report.total_rollbacks,
        "total_ccd_certificates": report.total_ccd_certificates,
        "total_target_removed_events": report.total_target_removed_events,
        "total_topology_reset_events": report.total_topology_reset_events,
        "min_distance_m": finite_opt(report.min_distance_m),
        "max_penetration_area_m2": finite_opt(report.max_penetration_area_m2),
        "max_thickness_bound_m": finite_opt(report.max_thickness_bound_m),
        "max_slip_m": finite_opt(report.max_slip_m),
        "max_displacement_m": finite_opt(report.max_displacement_m),
        "final_sock_vertices": report.final_sock_vertices,
        "frames": frames,
    }))
}
