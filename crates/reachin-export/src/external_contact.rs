//! CPU-only JSON facade for external-contact bilateral static solving (#244)
//! and offline dynamic continuous-contact replay (#245).
//!
//! Enforces strict schema/input/work budgets, preserves input bytes untouched,
//! and emits deterministic receipts (omitting wall-clock timing fields).
//! All outputs represent purely geometric clearance — never physical pressure,
//! comfort, or real-time generic CCD.

use reachin_core::external_contact::{ColliderSurface, ExternalColliderSet, validate_collider_set};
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
// CCD materializes broad-phase pair/candidate buffers. A total replay-work
// cap alone cannot bound the peak size of either buffer.
const MAX_CCD_PAIRS_PER_SWEEP: usize = 1_000_000;

fn unordered_pairs(n: usize) -> usize {
    n.saturating_mul(n.saturating_sub(1)) / 2
}

fn check_input_bytes(raw: &[u8]) -> Result<(), String> {
    if raw.len() as u64 > MAX_INPUT_BYTES {
        return Err("external-contact input exceeds 8 MiB byte budget".into());
    }
    Ok(())
}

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
    check_input_bytes(raw)?;
    let req: StaticRequest = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    if req.schema_version != 1 {
        return Err("unsupported external-contact-static schema version".into());
    }
    if req.collider_set.colliders.len() > MAX_COLLIDERS {
        return Err("external-contact-static collider count exceeds budget".into());
    }
    if req.sock.vertices.len() > MAX_SOCK_VERTICES || req.sock.triangles.len() > MAX_SOCK_TRIANGLES
    {
        return Err("external-contact-static sock mesh exceeds budget".into());
    }
    let (body_verts, body_tris) = match &req.body {
        BodyObstacle::Plane(_) => (req.sock.vertices.len(), 0),
        BodyObstacle::Mesh {
            vertices,
            triangles,
        } => (vertices.len(), triangles.len()),
    };
    if body_tris > MAX_OBS_TRIANGLES || body_verts > MAX_OBS_TRIANGLES.saturating_mul(3) {
        return Err("external-contact-static body mesh exceeds budget".into());
    }
    let body_pairs = unordered_pairs(body_tris);
    if body_pairs > MAX_CCD_PAIRS_PER_SWEEP {
        return Err(
            "external-contact-static body certificate candidate count exceeds per-sweep budget"
                .into(),
        );
    }
    let mut obs_tris = body_tris;
    let mut collider_features = 0usize;
    for c in &req.collider_set.colliders {
        if c.collider_id.len() > 128 {
            return Err("collider ID exceeds 128 UTF-8 bytes".into());
        }
        let triangles = collider_tri_count(&c.surface);
        obs_tris = obs_tris.saturating_add(triangles);
        collider_features = collider_features.saturating_add(triangles.max(1));
    }
    if obs_tris > MAX_OBS_TRIANGLES {
        return Err("external-contact-static obstacle triangle count exceeds budget".into());
    }
    let settings = req.settings.unwrap_or_default();
    if settings.max_iterations > MAX_ITERATIONS {
        return Err("external-contact-static max_iterations exceeds budget".into());
    }
    // Each projection iteration runs a push and a residual pass over
    // vertices. Reports can be computed on the final solve, a caller
    // fallback, and the unchanged baseline, each with all endpoint and
    // whole-face queries. Charge analytic colliders as one feature each.
    let features = body_tris.max(1).saturating_add(collider_features);
    let verts = req.sock.vertices.len();
    let tris = req.sock.triangles.len();
    let projection = 2usize
        .saturating_mul(settings.max_iterations)
        .saturating_mul(verts)
        .saturating_mul(features);
    let report = verts
        .saturating_mul(2)
        .saturating_add(tris.saturating_mul(7))
        .saturating_mul(features)
        .saturating_add(body_verts.saturating_mul(collider_features));
    let work = body_pairs
        .saturating_add(projection)
        .saturating_add(
            report.saturating_mul(if req.last_feasible_positions.is_some() {
                3
            } else {
                2
            }),
        );
    if work > MAX_PAIR_WORK {
        return Err("external-contact-static geometry query work exceeds budget".into());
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

    let mut bare_skin =
        serde_json::to_value(&report.bare_skin_to_obstacle).map_err(|e| e.to_string())?;
    bare_skin["penetration_area_m2"] = Value::Null;
    Ok(json!({
        "schema_version": 1,
        "input_sha256": sha256_hex(raw),
        "scope": "bilateral_static_geometric_clearance_not_pressure_or_comfort",
        "collider_warnings": validated.warnings,
        "feasibility": report.feasibility,
        "positions": report.positions,
        "sock_to_skin": report.sock_to_skin,
        "sock_to_obstacle": report.sock_to_obstacle,
        "bare_skin_to_obstacle": bare_skin,
        "metric_definitions": {
            "penetration_area_m2": "whole_sock_face_area_failing_clearance_not_clipped; bare_skin_area_unmeasured",
            "min_distance_m": "geometric_endpoint_diagnostic_or_conservative_separation_bound_not_global_exact_distance"
        },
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
    check_input_bytes(raw)?;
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
        let sock_tris = req.sock_triangles.len();
        let all_pairs = unordered_pairs(sock_tris.saturating_add(frame_obs_tris));
        if all_pairs > MAX_CCD_PAIRS_PER_SWEEP {
            return Err(
                "external-contact-replay candidate pair count exceeds per-sweep budget".into(),
            );
        }
        // Always one actual selected path, including baseline reset. CCD
        // visits same-mesh and obstacle/obstacle pairs as well; charge all
        // pairs for each substep plus endpoint sock/obstacle diagnostics.
        let frame_work = all_pairs
            .saturating_mul(config.max_substeps.max(1))
            .saturating_add(sock_tris.saturating_mul(frame_obs_tris));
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
                "uncertified_distance_pairs": f.uncertified_distance_pairs,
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
        "metric_definitions": {
            "min_distance_m": "endpoint_clearance_lower_bound_zero_for_unverified_separation",
            "penetration_area_m2": "whole_sock_face_area_possible_contact_not_clipped",
            "slip_m": "active_sock_face_absolute_displacement_not_relative_slip"
        },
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
