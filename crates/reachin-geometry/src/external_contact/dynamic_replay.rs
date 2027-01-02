//! Moving obstacle snapshots, continuous contact negative controls, and offline
//! replay (#245).
//!
//! **Scope & non-goals:** This module implements **offline replay only**. It
//! does **not** provide real-time generic CCD, and all distances reported here
//! are purely geometric clearance/interference metrics — **never** physical
//! shoe or contact pressure.

mod metrics;
mod scenarios;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Instant;

use reachin_core::external_contact::{
    ExternalContactError, RigidTransform, validate_rotation_matrix3, validate_snapshot_timestamps,
};
use serde::{Deserialize, Serialize};

use crate::continuous_contact::{self, Face, Id, Surface, Verdict};

use self::metrics::{compute_geometric_metrics, to_dvec3};
pub use self::scenarios::{
    FlexScenario, SensitivitySummary, build_knee_ankle_flex_scenario,
    compare_iteration_sensitivity, compare_lod_sensitivity, compare_step_size_sensitivity,
    summarize_sensitivity,
};

const EPS_UNIT: f64 = 1e-5;
const EPS_AREA_SQ: f64 = 1e-18;

/// Surface classification for a moving external obstacle.
///
/// Open thin sheets are mapped to `continuous_contact::Surface::Cloth`
/// (two-sided, never inferring a global inside).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObstacleSurfaceKind {
    Closed,
    OpenThinSheet,
}

/// Per-frame obstacle motion description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ObstacleMotion {
    /// Rigid transform applied to `base_vertices` in meters (right-handed Y-up).
    Rigid(RigidTransform),
    /// Direct deformed world-space vertex positions matching `base_vertices.len()`.
    Deformed(Vec<[f64; 3]>),
}

/// Snapshot sample for a single host moving obstacle at a frame timestamp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObstacleMotionSample {
    pub collider_id: String,
    pub topology_revision: u64,
    pub active: bool,
    pub surface_kind: ObstacleSurfaceKind,
    pub base_vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub hard_radius_m: f64,
    pub activation_radius_m: f64,
    pub motion: ObstacleMotion,
}

impl ObstacleMotionSample {
    /// Resolves world-space vertex positions for this snapshot sample, validating
    /// rigid transforms (finite translation, unit quaternion, right-handed
    /// orthonormal rotation) and deformed vertex counts/finiteness.
    pub fn resolve_vertices(&self) -> Result<Vec<[f64; 3]>, DynamicReplayError> {
        let label = format!("obstacle:{}", self.collider_id);
        let verts = match &self.motion {
            ObstacleMotion::Rigid(xf) => {
                validate_rigid_transform(&self.collider_id, xf)?;
                self.base_vertices
                    .iter()
                    .map(|&p| xf.transform_point(p))
                    .collect::<Vec<_>>()
            }
            ObstacleMotion::Deformed(positions) => {
                if positions.len() != self.base_vertices.len() {
                    return Err(DynamicReplayError::DeformedVertexCountMismatch {
                        collider_id: self.collider_id.clone(),
                        expected: self.base_vertices.len(),
                        found: positions.len(),
                    });
                }
                positions.clone()
            }
        };
        validate_vertices(&label, &verts)?;
        Ok(verts)
    }
}

/// Frame of moving obstacle snapshots at a single timestamp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObstacleSnapshotFrame {
    pub timestamp_s: f64,
    pub colliders: Vec<ObstacleMotionSample>,
}

/// Frame of moving sock vertex positions at a single timestamp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SockMotionFrame {
    pub timestamp_s: f64,
    pub vertices: Vec<[f64; 3]>,
    pub hard_radius_m: Option<f64>,
    pub activation_radius_m: Option<f64>,
}

/// Swept obstacle triangle mesh over a single step `[t_k, t_{k+1}]`.
#[derive(Clone, Copy, Debug)]
pub struct ObstacleSweep<'a> {
    pub collider_id: &'a str,
    pub piece_id: u32,
    pub surface_kind: ObstacleSurfaceKind,
    pub triangles: &'a [[u32; 3]],
    pub start_vertices: &'a [[f64; 3]],
    pub end_vertices: &'a [[f64; 3]],
    pub hard_radius_m: f64,
    pub activation_radius_m: f64,
}

/// Discrete outcome emitted for a single check or state transition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepOutcome {
    Accepted,
    BlockedContinuousContact {
        toi_lower: f64,
    },
    Unknown {
        reason: String,
    },
    TargetRemoved {
        collider_id: String,
    },
    TopologyReset {
        collider_id: String,
        prev_revision: u64,
        next_revision: u64,
    },
}

/// Feasibility classification recorded per replay frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeasibilityStatus {
    CertifiedClear,
    RolledBackContact,
    RolledBackUnknown,
    ResetToBaseline,
}

/// Result of running the conservative continuous-time contact gate over a step.
#[derive(Clone, Debug, PartialEq)]
pub struct SimultaneousCheckResult {
    pub verdict: Verdict,
    pub outcome: StepOutcome,
    pub ccd_certificates: usize,
    pub candidate_count: usize,
    pub earliest_toi_lower: Option<f64>,
    pub reason: Option<String>,
}

/// Configuration for offline external-contact replay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReplayConfig {
    pub default_sock_hard_radius_m: f64,
    pub default_sock_activation_radius_m: f64,
    pub max_substeps: usize,
    pub restore_baseline_on_target_removal: bool,
    pub timestamp_tolerance_s: f64,
}

impl Default for ReplayConfig {
    fn default() -> Self {
        Self {
            default_sock_hard_radius_m: 0.0005,
            default_sock_activation_radius_m: 0.002,
            max_substeps: 1,
            restore_baseline_on_target_removal: true,
            timestamp_tolerance_s: 1e-9,
        }
    }
}

/// Per-frame diagnostics collected during offline replay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameMetrics {
    pub frame_index: usize,
    pub timestamp_s: f64,
    /// Endpoint clearance diagnostic; zero is a lower bound for ambiguous pairs.
    pub min_distance_m: f64,
    pub uncertified_distance_pairs: usize,
    /// Whole potentially contacting sock-face area, not clipped penetration.
    pub penetration_area_m2: f64,
    pub thickness_bound_m: f64,
    /// Maximum absolute sock displacement on potentially activated faces, not relative slip.
    pub slip_m: f64,
    pub max_displacement_m: f64,
    pub step_cost_us: u64,
    pub feasibility_status: FeasibilityStatus,
    pub rollback_count: usize,
    pub ccd_certificates: usize,
    pub target_removed_events: usize,
    pub topology_reset_events: usize,
    pub outcomes: Vec<StepOutcome>,
}

/// Aggregate result returned by `run_external_contact_replay`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplayReport {
    pub frames: Vec<FrameMetrics>,
    pub final_sock_vertices: Vec<[f64; 3]>,
    pub total_rollbacks: usize,
    pub total_ccd_certificates: usize,
    pub total_target_removed_events: usize,
    pub total_topology_reset_events: usize,
    pub min_distance_m: f64,
    pub max_penetration_area_m2: f64,
    pub max_thickness_bound_m: f64,
    pub max_slip_m: f64,
    pub max_displacement_m: f64,
    pub total_step_cost_us: u64,
}

/// Errors returned by dynamic snapshot validation and offline replay.
#[derive(Clone, Debug, PartialEq)]
pub enum DynamicReplayError {
    InvalidTimestampSequence(ExternalContactError),
    TimestampMismatch {
        frame_index: usize,
        sock_timestamp_s: f64,
        obstacle_timestamp_s: f64,
    },
    FrameCountMismatch {
        sock_frames: usize,
        obstacle_frames: usize,
    },
    EmptySequence,
    EmptyMesh {
        label: String,
    },
    TopologyMismatch {
        label: String,
        expected: usize,
        found: usize,
    },
    InconsistentObstacleTopology {
        collider_id: String,
        revision: u64,
    },
    InvalidTriangleIndex {
        label: String,
        triangle_index: usize,
        vertex_index: u32,
        vertex_count: usize,
    },
    DegenerateTriangle {
        label: String,
        triangle_index: usize,
    },
    InvalidRadii {
        label: String,
        hard_radius_m: f64,
        activation_radius_m: f64,
    },
    NonFiniteVertex {
        label: String,
        vertex_index: usize,
    },
    InvalidRigidTransform {
        collider_id: String,
        reason: String,
    },
    EmptyColliderId {
        frame_index: usize,
    },
    DuplicateColliderId {
        frame_index: usize,
        collider_id: String,
    },
    DeformedVertexCountMismatch {
        collider_id: String,
        expected: usize,
        found: usize,
    },
    InvalidConfig {
        reason: String,
    },
}

impl fmt::Display for DynamicReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTimestampSequence(e) => write!(f, "invalid snapshot timestamps: {e}"),
            Self::TimestampMismatch {
                frame_index,
                sock_timestamp_s,
                obstacle_timestamp_s,
            } => write!(
                f,
                "timestamp mismatch at frame {frame_index}: sock={sock_timestamp_s}s obstacle={obstacle_timestamp_s}s"
            ),
            Self::FrameCountMismatch {
                sock_frames,
                obstacle_frames,
            } => write!(
                f,
                "frame count mismatch: sock={sock_frames} obstacle={obstacle_frames}"
            ),
            Self::EmptySequence => write!(f, "replay sequence must contain at least one frame"),
            Self::EmptyMesh { label } => {
                write!(f, "{label}: mesh must have vertices and triangles")
            }
            Self::TopologyMismatch {
                label,
                expected,
                found,
            } => write!(
                f,
                "{label}: vertex count mismatch (expected {expected}, found {found})"
            ),
            Self::InconsistentObstacleTopology {
                collider_id,
                revision,
            } => write!(
                f,
                "obstacle '{collider_id}' changes ordered topology or surface kind without a revision change ({revision})"
            ),
            Self::InvalidTriangleIndex {
                label,
                triangle_index,
                vertex_index,
                vertex_count,
            } => write!(
                f,
                "{label}: triangle {triangle_index} references vertex {vertex_index} >= {vertex_count}"
            ),
            Self::DegenerateTriangle {
                label,
                triangle_index,
            } => write!(
                f,
                "{label}: triangle {triangle_index} has duplicate indices or degenerate/non-finite area"
            ),
            Self::InvalidRadii {
                label,
                hard_radius_m,
                activation_radius_m,
            } => write!(
                f,
                "{label}: invalid radii (hard={hard_radius_m}, activation={activation_radius_m})"
            ),
            Self::NonFiniteVertex {
                label,
                vertex_index,
            } => write!(
                f,
                "{label}: vertex {vertex_index} contains non-finite value"
            ),
            Self::InvalidRigidTransform {
                collider_id,
                reason,
            } => write!(
                f,
                "obstacle '{collider_id}': invalid rigid transform: {reason}"
            ),
            Self::EmptyColliderId { frame_index } => {
                write!(f, "frame {frame_index}: collider_id must not be empty")
            }
            Self::DuplicateColliderId {
                frame_index,
                collider_id,
            } => write!(
                f,
                "frame {frame_index}: duplicate collider_id '{collider_id}'"
            ),
            Self::DeformedVertexCountMismatch {
                collider_id,
                expected,
                found,
            } => write!(
                f,
                "obstacle '{collider_id}': deformed vertex count mismatch (expected {expected}, found {found})"
            ),
            Self::InvalidConfig { reason } => write!(f, "invalid replay config: {reason}"),
        }
    }
}

impl std::error::Error for DynamicReplayError {}

#[derive(Clone, Debug)]
struct CachedObstacle {
    revision: u64,
    surface_kind: ObstacleSurfaceKind,
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    hard_radius_m: f64,
    activation_radius_m: f64,
}

fn validate_rigid_transform(
    collider_id: &str,
    xf: &RigidTransform,
) -> Result<(), DynamicReplayError> {
    if !xf.translation.iter().all(|v| v.is_finite()) {
        return Err(DynamicReplayError::InvalidRigidTransform {
            collider_id: collider_id.to_string(),
            reason: "translation contains non-finite value".into(),
        });
    }
    if !xf.rotation_quat.iter().all(|v| v.is_finite()) {
        return Err(DynamicReplayError::InvalidRigidTransform {
            collider_id: collider_id.to_string(),
            reason: "rotation_quat contains non-finite value".into(),
        });
    }
    let norm = xf.rotation_quat.iter().map(|v| v * v).sum::<f64>().sqrt();
    if !norm.is_finite() || (norm - 1.0).abs() > EPS_UNIT {
        return Err(DynamicReplayError::InvalidRigidTransform {
            collider_id: collider_id.to_string(),
            reason: format!("quaternion must be unit length (norm={norm})"),
        });
    }
    validate_rotation_matrix3(xf.to_matrix3()).map_err(|e| {
        DynamicReplayError::InvalidRigidTransform {
            collider_id: collider_id.to_string(),
            reason: e.to_string(),
        }
    })
}

fn validate_vertices(label: &str, vertices: &[[f64; 3]]) -> Result<(), DynamicReplayError> {
    for (i, v) in vertices.iter().enumerate() {
        if !v[0].is_finite() || !v[1].is_finite() || !v[2].is_finite() {
            return Err(DynamicReplayError::NonFiniteVertex {
                label: label.to_string(),
                vertex_index: i,
            });
        }
    }
    Ok(())
}

fn validate_radii(
    label: &str,
    hard_radius_m: f64,
    activation_radius_m: f64,
) -> Result<(), DynamicReplayError> {
    if !hard_radius_m.is_finite()
        || !activation_radius_m.is_finite()
        || hard_radius_m < 0.0
        || activation_radius_m < hard_radius_m
    {
        return Err(DynamicReplayError::InvalidRadii {
            label: label.to_string(),
            hard_radius_m,
            activation_radius_m,
        });
    }
    Ok(())
}

fn validate_mesh(
    label: &str,
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Result<(), DynamicReplayError> {
    if vertices.is_empty() || triangles.is_empty() {
        return Err(DynamicReplayError::EmptyMesh {
            label: label.to_string(),
        });
    }
    validate_vertices(label, vertices)?;
    let nv = vertices.len();
    for (ti, &[a, b, c]) in triangles.iter().enumerate() {
        for idx in [a, b, c] {
            if idx as usize >= nv {
                return Err(DynamicReplayError::InvalidTriangleIndex {
                    label: label.to_string(),
                    triangle_index: ti,
                    vertex_index: idx,
                    vertex_count: nv,
                });
            }
        }
        if a == b || b == c || a == c {
            return Err(DynamicReplayError::DegenerateTriangle {
                label: label.to_string(),
                triangle_index: ti,
            });
        }
        let va = to_dvec3(vertices[a as usize]);
        let vb = to_dvec3(vertices[b as usize]);
        let vc = to_dvec3(vertices[c as usize]);
        let area_sq = 0.25 * (vb - va).cross(vc - va).length_squared();
        if !area_sq.is_finite() || area_sq <= EPS_AREA_SQ {
            return Err(DynamicReplayError::DegenerateTriangle {
                label: label.to_string(),
                triangle_index: ti,
            });
        }
    }
    Ok(())
}

fn lerp_vertices(start: &[[f64; 3]], end: &[[f64; 3]], t: f64) -> Vec<[f64; 3]> {
    start
        .iter()
        .zip(end.iter())
        .map(|(a, b)| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        })
        .collect()
}

struct OwnedSweep {
    collider_id: String,
    surface_kind: ObstacleSurfaceKind,
    triangles: Vec<[u32; 3]>,
    start_vertices: Vec<[f64; 3]>,
    end_vertices: Vec<[f64; 3]>,
    hard_radius_m: f64,
    activation_radius_m: f64,
}

fn push_faces(out: &mut Vec<Face>, surface: Surface, sweep: ObstacleSweep<'_>) {
    for (ti, &tri) in sweep.triangles.iter().enumerate() {
        let start = [
            to_dvec3(sweep.start_vertices[tri[0] as usize]),
            to_dvec3(sweep.start_vertices[tri[1] as usize]),
            to_dvec3(sweep.start_vertices[tri[2] as usize]),
        ];
        let end = [
            to_dvec3(sweep.end_vertices[tri[0] as usize]),
            to_dvec3(sweep.end_vertices[tri[1] as usize]),
            to_dvec3(sweep.end_vertices[tri[2] as usize]),
        ];
        out.push(Face {
            id: Id {
                piece_id: sweep.piece_id,
                primitive_id: ti as u32,
            },
            surface,
            physical_vertex_id: tri,
            start,
            end,
            hard_m: sweep.hard_radius_m,
            activation_m: sweep.activation_radius_m,
        });
    }
}

/// Runs the conservative continuous-time triangle-pair gate
/// (`crate::continuous_contact::certify`) over a simultaneous motion step
/// involving both moving sock triangles (`piece_id = 0`) and moving obstacle
/// triangles (`piece_id >= 1`, uniquely assigned without collisions).
///
/// Open thin sheets are always treated as `Surface::Cloth` (two-sided, never
/// inferring a global inside). Any `PotentialContact` or `Unknown` verdict is
/// fail-closed and never certified clear.
pub fn check_simultaneous_motion(
    sock_start: &[[f64; 3]],
    sock_end: &[[f64; 3]],
    sock_triangles: &[[u32; 3]],
    sock_hard_m: f64,
    sock_activation_m: f64,
    obstacles: &[ObstacleSweep<'_>],
) -> Result<SimultaneousCheckResult, DynamicReplayError> {
    if sock_start.len() != sock_end.len() {
        return Err(DynamicReplayError::TopologyMismatch {
            label: "sock".into(),
            expected: sock_start.len(),
            found: sock_end.len(),
        });
    }
    validate_mesh("sock_start", sock_start, sock_triangles)?;
    validate_mesh("sock_end", sock_end, sock_triangles)?;
    validate_radii("sock", sock_hard_m, sock_activation_m)?;

    let mut faces = Vec::with_capacity(
        sock_triangles.len() + obstacles.iter().map(|o| o.triangles.len()).sum::<usize>(),
    );
    push_faces(
        &mut faces,
        Surface::Cloth,
        ObstacleSweep {
            collider_id: "sock",
            piece_id: 0,
            surface_kind: ObstacleSurfaceKind::OpenThinSheet,
            triangles: sock_triangles,
            start_vertices: sock_start,
            end_vertices: sock_end,
            hard_radius_m: sock_hard_m,
            activation_radius_m: sock_activation_m,
        },
    );

    let mut used_piece_ids = BTreeSet::new();
    used_piece_ids.insert(0u32);
    let mut next_piece_id = 1u32;
    for obs in obstacles {
        let label = format!("obstacle:{}", obs.collider_id);
        if obs.start_vertices.len() != obs.end_vertices.len() {
            return Err(DynamicReplayError::TopologyMismatch {
                label,
                expected: obs.start_vertices.len(),
                found: obs.end_vertices.len(),
            });
        }
        validate_mesh(&label, obs.start_vertices, obs.triangles)?;
        validate_mesh(&label, obs.end_vertices, obs.triangles)?;
        validate_radii(&label, obs.hard_radius_m, obs.activation_radius_m)?;
        let piece_id = if obs.piece_id != 0 && used_piece_ids.insert(obs.piece_id) {
            obs.piece_id
        } else {
            while !used_piece_ids.insert(next_piece_id) {
                next_piece_id = next_piece_id.checked_add(1).ok_or_else(|| {
                    DynamicReplayError::InvalidConfig {
                        reason: "obstacle piece_id space exhausted".into(),
                    }
                })?;
            }
            next_piece_id
        };
        let surface = match obs.surface_kind {
            ObstacleSurfaceKind::Closed => Surface::Body,
            ObstacleSurfaceKind::OpenThinSheet => Surface::Cloth,
        };
        push_faces(&mut faces, surface, ObstacleSweep { piece_id, ..*obs });
    }

    let report = continuous_contact::certify(&faces);
    let (outcome, earliest_toi_lower, reason) = match report.verdict {
        Verdict::CertifiedClear => (StepOutcome::Accepted, None, None),
        Verdict::PotentialContact { toi_lower } => (
            StepOutcome::BlockedContinuousContact { toi_lower },
            Some(toi_lower),
            Some(format!(
                "continuous contact detected (toi_lower={toi_lower:.6})"
            )),
        ),
        Verdict::Unknown => {
            let msg = "continuous_contact returned Unknown (uncertified or ambiguous)".to_string();
            (
                StepOutcome::Unknown {
                    reason: msg.clone(),
                },
                None,
                Some(msg),
            )
        }
    };

    Ok(SimultaneousCheckResult {
        verdict: report.verdict,
        outcome,
        ccd_certificates: report.certificates,
        candidate_count: report.candidates.len(),
        earliest_toi_lower,
        reason,
    })
}

fn certify_substepped_sweep(
    sock_start: &[[f64; 3]],
    sock_end: &[[f64; 3]],
    sock_triangles: &[[u32; 3]],
    sock_hard: f64,
    sock_act: f64,
    frame_sweeps_owned: &[OwnedSweep],
    substeps: usize,
) -> Result<(usize, Option<StepOutcome>), DynamicReplayError> {
    let mut ccd_certificates = 0usize;
    let mut sub_sock_start = sock_start.to_vec();
    let mut sub_obs_starts: Vec<Vec<[f64; 3]>> = frame_sweeps_owned
        .iter()
        .map(|s| s.start_vertices.clone())
        .collect();

    for step in 1..=substeps {
        let t = step as f64 / substeps as f64;
        let sub_sock_end = if step == substeps {
            sock_end.to_vec()
        } else {
            lerp_vertices(sock_start, sock_end, t)
        };
        let sub_obs_ends: Vec<Vec<[f64; 3]>> = frame_sweeps_owned
            .iter()
            .map(|s| {
                if step == substeps {
                    s.end_vertices.clone()
                } else {
                    lerp_vertices(&s.start_vertices, &s.end_vertices, t)
                }
            })
            .collect();

        let sweeps: Vec<ObstacleSweep<'_>> = frame_sweeps_owned
            .iter()
            .enumerate()
            .map(|(i, s)| ObstacleSweep {
                collider_id: s.collider_id.as_str(),
                piece_id: (i as u32) + 1,
                surface_kind: s.surface_kind,
                triangles: s.triangles.as_slice(),
                start_vertices: sub_obs_starts[i].as_slice(),
                end_vertices: sub_obs_ends[i].as_slice(),
                hard_radius_m: s.hard_radius_m,
                activation_radius_m: s.activation_radius_m,
            })
            .collect();

        let check = check_simultaneous_motion(
            &sub_sock_start,
            &sub_sock_end,
            sock_triangles,
            sock_hard,
            sock_act,
            &sweeps,
        )?;
        ccd_certificates += check.ccd_certificates;

        match check.outcome {
            StepOutcome::Accepted => {
                sub_sock_start = sub_sock_end;
                sub_obs_starts = sub_obs_ends;
            }
            StepOutcome::BlockedContinuousContact { toi_lower } => {
                let toi_lower = ((step - 1) as f64 + toi_lower) / substeps as f64;
                return Ok((
                    ccd_certificates,
                    Some(StepOutcome::BlockedContinuousContact { toi_lower }),
                ));
            }
            blocked => return Ok((ccd_certificates, Some(blocked))),
        }
    }
    Ok((ccd_certificates, None))
}

/// Runs an offline replay over paired sock motion frames and host obstacle
/// snapshot frames, enforcing monotonic timestamps, strict rigid-transform and
/// duplicate-ID validation, topology-revision interpolation resets, certified
/// target-removal baseline restoration, and conservative continuous contact
/// gating via `check_simultaneous_motion`.
pub fn run_external_contact_replay(
    baseline_sock_vertices: &[[f64; 3]],
    sock_triangles: &[[u32; 3]],
    sock_frames: &[SockMotionFrame],
    obstacle_frames: &[ObstacleSnapshotFrame],
    config: &ReplayConfig,
) -> Result<ReplayReport, DynamicReplayError> {
    if config.max_substeps == 0 {
        return Err(DynamicReplayError::InvalidConfig {
            reason: "max_substeps must be >= 1".into(),
        });
    }
    if !config.timestamp_tolerance_s.is_finite() || config.timestamp_tolerance_s < 0.0 {
        return Err(DynamicReplayError::InvalidConfig {
            reason: "timestamp_tolerance_s must be finite and >= 0".into(),
        });
    }
    validate_radii(
        "config.default_sock",
        config.default_sock_hard_radius_m,
        config.default_sock_activation_radius_m,
    )?;
    validate_mesh("baseline_sock", baseline_sock_vertices, sock_triangles)?;

    if sock_frames.is_empty() || obstacle_frames.is_empty() {
        return Err(DynamicReplayError::EmptySequence);
    }
    if sock_frames.len() != obstacle_frames.len() {
        return Err(DynamicReplayError::FrameCountMismatch {
            sock_frames: sock_frames.len(),
            obstacle_frames: obstacle_frames.len(),
        });
    }

    let sock_ts: Vec<f64> = sock_frames.iter().map(|f| f.timestamp_s).collect();
    let obs_ts: Vec<f64> = obstacle_frames.iter().map(|f| f.timestamp_s).collect();
    validate_snapshot_timestamps(&sock_ts).map_err(DynamicReplayError::InvalidTimestampSequence)?;
    validate_snapshot_timestamps(&obs_ts).map_err(DynamicReplayError::InvalidTimestampSequence)?;

    for (i, (st, ot)) in sock_ts.iter().zip(obs_ts.iter()).enumerate() {
        if (*st - *ot).abs() > config.timestamp_tolerance_s {
            return Err(DynamicReplayError::TimestampMismatch {
                frame_index: i,
                sock_timestamp_s: *st,
                obstacle_timestamp_s: *ot,
            });
        }
    }

    let mut current_sock = baseline_sock_vertices.to_vec();
    let mut active_cache: BTreeMap<String, CachedObstacle> = BTreeMap::new();
    let mut previous_sock_radii = None::<(f64, f64)>;
    let mut frames_out = Vec::with_capacity(sock_frames.len());

    let mut total_rollbacks = 0usize;
    let mut total_ccd_certificates = 0usize;
    let mut total_target_removed_events = 0usize;
    let mut total_topology_reset_events = 0usize;
    let mut agg_min_distance = f64::INFINITY;
    let mut agg_max_pen_area = 0.0_f64;
    let mut agg_max_thickness = 0.0_f64;
    let mut agg_max_slip = 0.0_f64;
    let mut agg_max_disp = 0.0_f64;
    let mut agg_cost_us = 0u64;

    for (frame_index, (sock_frame, obs_frame)) in
        sock_frames.iter().zip(obstacle_frames.iter()).enumerate()
    {
        let start_clock = Instant::now();
        if sock_frame.vertices.len() != baseline_sock_vertices.len() {
            return Err(DynamicReplayError::TopologyMismatch {
                label: format!("sock_frame[{frame_index}]"),
                expected: baseline_sock_vertices.len(),
                found: sock_frame.vertices.len(),
            });
        }
        validate_mesh(
            &format!("sock_frame[{frame_index}]"),
            &sock_frame.vertices,
            sock_triangles,
        )?;

        let sock_hard = sock_frame
            .hard_radius_m
            .unwrap_or(config.default_sock_hard_radius_m);
        let sock_act = sock_frame
            .activation_radius_m
            .unwrap_or(config.default_sock_activation_radius_m);
        validate_radii(&format!("sock_frame[{frame_index}]"), sock_hard, sock_act)?;

        let mut outcomes = Vec::new();
        let mut target_removed_events = 0usize;
        let mut topology_reset_events = 0usize;
        let mut target_removed_this_frame = false;

        let mut frame_ids = BTreeSet::new();
        let mut seen_active = BTreeSet::new();
        let mut frame_sweeps_owned: Vec<OwnedSweep> = Vec::new();
        let mut next_cache: BTreeMap<String, CachedObstacle> = BTreeMap::new();

        for sample in &obs_frame.colliders {
            if sample.collider_id.trim().is_empty() {
                return Err(DynamicReplayError::EmptyColliderId { frame_index });
            }
            if !frame_ids.insert(sample.collider_id.as_str()) {
                return Err(DynamicReplayError::DuplicateColliderId {
                    frame_index,
                    collider_id: sample.collider_id.clone(),
                });
            }

            if !sample.active {
                if active_cache.contains_key(&sample.collider_id) {
                    outcomes.push(StepOutcome::TargetRemoved {
                        collider_id: sample.collider_id.clone(),
                    });
                    target_removed_events += 1;
                    target_removed_this_frame = true;
                }
                continue;
            }

            let resolved_end = sample.resolve_vertices()?;
            let label = format!("obstacle:{}", sample.collider_id);
            validate_mesh(&label, &resolved_end, &sample.triangles)?;
            validate_radii(&label, sample.hard_radius_m, sample.activation_radius_m)?;
            seen_active.insert(sample.collider_id.clone());

            let (start_verts, sweep_hard, sweep_activation) =
                match active_cache.get(&sample.collider_id) {
                    Some(prev) if prev.revision == sample.topology_revision => {
                        if prev.vertices.len() != resolved_end.len()
                            || prev.triangles != sample.triangles
                            || prev.surface_kind != sample.surface_kind
                        {
                            return Err(DynamicReplayError::InconsistentObstacleTopology {
                                collider_id: sample.collider_id.clone(),
                                revision: prev.revision,
                            });
                        }
                        (
                            prev.vertices.clone(),
                            prev.hard_radius_m.max(sample.hard_radius_m),
                            prev.activation_radius_m.max(sample.activation_radius_m),
                        )
                    }
                    prev => {
                        if let Some(prev) = prev {
                            outcomes.push(StepOutcome::TopologyReset {
                                collider_id: sample.collider_id.clone(),
                                prev_revision: prev.revision,
                                next_revision: sample.topology_revision,
                            });
                            topology_reset_events += 1;
                        }
                        // Birth/revision change is a discrete input event; certify
                        // against the new snapshot held fixed, not unknown motion.
                        (
                            resolved_end.clone(),
                            sample.hard_radius_m,
                            sample.activation_radius_m,
                        )
                    }
                };

            frame_sweeps_owned.push(OwnedSweep {
                collider_id: sample.collider_id.clone(),
                surface_kind: sample.surface_kind,
                triangles: sample.triangles.clone(),
                start_vertices: start_verts,
                end_vertices: resolved_end.clone(),
                hard_radius_m: sweep_hard,
                activation_radius_m: sweep_activation,
            });
            next_cache.insert(
                sample.collider_id.clone(),
                CachedObstacle {
                    revision: sample.topology_revision,
                    surface_kind: sample.surface_kind,
                    vertices: resolved_end,
                    triangles: sample.triangles.clone(),
                    hard_radius_m: sample.hard_radius_m,
                    activation_radius_m: sample.activation_radius_m,
                },
            );
        }

        for prev_id in active_cache.keys() {
            if !seen_active.contains(prev_id)
                && !outcomes.iter().any(
                    |o| matches!(o, StepOutcome::TargetRemoved { collider_id } if collider_id == prev_id),
                )
            {
                outcomes.push(StepOutcome::TargetRemoved {
                    collider_id: prev_id.clone(),
                });
                target_removed_events += 1;
                target_removed_this_frame = true;
            }
        }

        let prev_sock = current_sock.clone();
        let reset = target_removed_this_frame && config.restore_baseline_on_target_removal;
        let requested = if reset {
            baseline_sock_vertices
        } else {
            &sock_frame.vertices
        };
        let (prev_hard, prev_activation) = previous_sock_radii.unwrap_or((sock_hard, sock_act));
        let swept_hard = sock_hard.max(prev_hard);
        let swept_activation = sock_act.max(prev_activation);
        // Always certify the path that will actually be applied, including
        // same-piece contact on obstacle-free frames and baseline reset.
        let (ccd_certificates, blocked) = certify_substepped_sweep(
            &prev_sock,
            requested,
            sock_triangles,
            swept_hard,
            swept_activation,
            &frame_sweeps_owned,
            config.max_substeps,
        )?;
        let mut rollback_count = 0;
        let feasibility_status = if let Some(outcome) = blocked {
            let status = match &outcome {
                StepOutcome::BlockedContinuousContact { .. } => {
                    FeasibilityStatus::RolledBackContact
                }
                _ => FeasibilityStatus::RolledBackUnknown,
            };
            outcomes.push(outcome);
            rollback_count = 1;
            status
        } else {
            current_sock = requested.to_vec();
            if reset {
                FeasibilityStatus::ResetToBaseline
            } else {
                outcomes.push(StepOutcome::Accepted);
                FeasibilityStatus::CertifiedClear
            }
        };
        previous_sock_radii = Some(if rollback_count == 0 {
            (sock_hard, sock_act)
        } else {
            // Do not forget the last accepted envelope on a rejected frame.
            (swept_hard, swept_activation)
        });
        active_cache = next_cache;

        let (
            min_distance_m,
            penetration_area_m2,
            thickness_bound_m,
            slip_m,
            max_displacement_m,
            uncertified_distance_pairs,
        ) = compute_geometric_metrics(
            &prev_sock,
            &current_sock,
            sock_triangles,
            previous_sock_radii.unwrap().0,
            &active_cache,
        );
        let step_cost_us = start_clock.elapsed().as_micros() as u64;

        total_rollbacks += rollback_count;
        total_ccd_certificates += ccd_certificates;
        total_target_removed_events += target_removed_events;
        total_topology_reset_events += topology_reset_events;
        if min_distance_m < agg_min_distance {
            agg_min_distance = min_distance_m;
        }
        agg_max_pen_area = agg_max_pen_area.max(penetration_area_m2);
        agg_max_thickness = agg_max_thickness.max(thickness_bound_m);
        agg_max_slip = agg_max_slip.max(slip_m);
        agg_max_disp = agg_max_disp.max(max_displacement_m);
        agg_cost_us = agg_cost_us.saturating_add(step_cost_us);

        frames_out.push(FrameMetrics {
            frame_index,
            timestamp_s: sock_frame.timestamp_s,
            min_distance_m,
            uncertified_distance_pairs,
            penetration_area_m2,
            thickness_bound_m,
            slip_m,
            max_displacement_m,
            step_cost_us,
            feasibility_status,
            rollback_count,
            ccd_certificates,
            target_removed_events,
            topology_reset_events,
            outcomes,
        });
    }

    Ok(ReplayReport {
        frames: frames_out,
        final_sock_vertices: current_sock,
        total_rollbacks,
        total_ccd_certificates,
        total_target_removed_events,
        total_topology_reset_events,
        min_distance_m: agg_min_distance,
        max_penetration_area_m2: agg_max_pen_area,
        max_thickness_bound_m: agg_max_thickness,
        max_slip_m: agg_max_slip,
        max_displacement_m: agg_max_disp,
        total_step_cost_us: agg_cost_us,
    })
}
