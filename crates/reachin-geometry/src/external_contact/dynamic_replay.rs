//! Moving obstacle snapshots, continuous contact negative controls, and offline
//! replay (#245).
//!
//! **Scope & non-goals:** This module implements **offline replay only**. It
//! does **not** provide real-time generic CCD, and all distances reported here
//! are purely geometric clearance/interference metrics — **never** physical
//! shoe or contact pressure.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Instant;

use glam::DVec3;
use reachin_core::external_contact::{
    ExternalContactError, RigidTransform, validate_snapshot_timestamps,
};

use crate::continuous_contact::{self, Face, Id, Surface, Verdict};

/// Surface classification for a moving external obstacle.
///
/// Open thin sheets are mapped to `continuous_contact::Surface::Cloth`
/// (two-sided, never inferring a global inside).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObstacleSurfaceKind {
    Closed,
    OpenThinSheet,
}

/// Per-frame obstacle motion description.
#[derive(Clone, Debug, PartialEq)]
pub enum ObstacleMotion {
    /// Rigid transform applied to `base_vertices` in meters (right-handed Y-up).
    Rigid(RigidTransform),
    /// Direct deformed world-space vertex positions matching `base_vertices.len()`.
    Deformed(Vec<[f64; 3]>),
}

/// Snapshot sample for a single host moving obstacle at a frame timestamp.
#[derive(Clone, Debug, PartialEq)]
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
    /// Resolves world-space vertex positions for this snapshot sample.
    ///
    /// Returns an error if `motion` is `Deformed` with a mismatched vertex count
    /// or if any resolved coordinate is non-finite.
    pub fn resolve_vertices(&self) -> Result<Vec<[f64; 3]>, DynamicReplayError> {
        let label = format!("obstacle:{}", self.collider_id);
        let verts = match &self.motion {
            ObstacleMotion::Rigid(xf) => self
                .base_vertices
                .iter()
                .map(|&p| xf.transform_point(p))
                .collect::<Vec<_>>(),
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
#[derive(Clone, Debug, PartialEq)]
pub struct ObstacleSnapshotFrame {
    pub timestamp_s: f64,
    pub colliders: Vec<ObstacleMotionSample>,
}

/// Frame of moving sock vertex positions at a single timestamp.
#[derive(Clone, Debug, PartialEq)]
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
#[derive(Clone, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq)]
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
#[derive(Clone, Debug, PartialEq)]
pub struct FrameMetrics {
    pub frame_index: usize,
    pub timestamp_s: f64,
    pub min_distance_m: f64,
    pub penetration_area_m2: f64,
    pub thickness_bound_m: f64,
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
#[derive(Clone, Debug, PartialEq)]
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
    InvalidTriangleIndex {
        label: String,
        triangle_index: usize,
        vertex_index: u32,
        vertex_count: usize,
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
            Self::InvalidTriangleIndex {
                label,
                triangle_index,
                vertex_index,
                vertex_count,
            } => write!(
                f,
                "{label}: triangle {triangle_index} references vertex {vertex_index} >= {vertex_count}"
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
            } => write!(f, "{label}: vertex {vertex_index} contains non-finite value"),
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
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    hard_radius_m: f64,
    activation_radius_m: f64,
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
    for (ti, tri) in triangles.iter().enumerate() {
        for &idx in tri {
            if idx as usize >= nv {
                return Err(DynamicReplayError::InvalidTriangleIndex {
                    label: label.to_string(),
                    triangle_index: ti,
                    vertex_index: idx,
                    vertex_count: nv,
                });
            }
        }
    }
    Ok(())
}

fn to_dvec3(p: [f64; 3]) -> DVec3 {
    DVec3::new(p[0], p[1], p[2])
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
/// triangles (`piece_id >= 1`).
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
    for (idx, obs) in obstacles.iter().enumerate() {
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
        let piece_id = if obs.piece_id == 0 || !used_piece_ids.insert(obs.piece_id) {
            let fallback = (idx as u32).saturating_add(1);
            used_piece_ids.insert(fallback);
            fallback
        } else {
            obs.piece_id
        };
        let surface = match obs.surface_kind {
            ObstacleSurfaceKind::Closed => Surface::Body,
            ObstacleSurfaceKind::OpenThinSheet => Surface::Cloth,
        };
        push_faces(
            &mut faces,
            surface,
            ObstacleSweep {
                piece_id,
                ..*obs
            },
        );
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
            (StepOutcome::Unknown { reason: msg.clone() }, None, Some(msg))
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

fn closest_point_distance_tri(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> f64 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    p.distance(a + ab * v + ac * w)
}

fn compute_geometric_metrics(
    prev_sock: &[[f64; 3]],
    sock_verts: &[[f64; 3]],
    sock_tris: &[[u32; 3]],
    sock_hard_m: f64,
    active_obstacles: &BTreeMap<String, CachedObstacle>,
) -> (f64, f64, f64, f64, f64) {
    let max_displacement_m = prev_sock
        .iter()
        .zip(sock_verts.iter())
        .map(|(a, b)| to_dvec3(*a).distance(to_dvec3(*b)))
        .fold(0.0_f64, f64::max);

    if active_obstacles.is_empty() {
        return (f64::INFINITY, 0.0, 0.0, 0.0, max_displacement_m);
    }

    let mut min_distance_m = f64::INFINITY;
    let mut thickness_bound_m = 0.0_f64;
    let mut slip_m = 0.0_f64;

    for obs in active_obstacles.values() {
        thickness_bound_m = thickness_bound_m.max(sock_hard_m + obs.hard_radius_m);
        for (vi, &p) in sock_verts.iter().enumerate() {
            let pd = to_dvec3(p);
            for tri in &obs.triangles {
                let d = closest_point_distance_tri(
                    pd,
                    to_dvec3(obs.vertices[tri[0] as usize]),
                    to_dvec3(obs.vertices[tri[1] as usize]),
                    to_dvec3(obs.vertices[tri[2] as usize]),
                );
                if d < min_distance_m {
                    min_distance_m = d;
                }
                if d <= sock_hard_m + obs.activation_radius_m {
                    let disp = to_dvec3(prev_sock[vi]).distance(pd);
                    if disp > slip_m {
                        slip_m = disp;
                    }
                }
            }
        }
    }

    let mut penetration_area_m2 = 0.0_f64;
    for tri in sock_tris {
        let a = to_dvec3(sock_verts[tri[0] as usize]);
        let b = to_dvec3(sock_verts[tri[1] as usize]);
        let c = to_dvec3(sock_verts[tri[2] as usize]);
        let centroid = (a + b + c) / 3.0;
        let area = 0.5 * (b - a).cross(c - a).length();
        let mut penetrating = false;
        for obs in active_obstacles.values() {
            let threshold = sock_hard_m + obs.hard_radius_m;
            for ot in &obs.triangles {
                let d = closest_point_distance_tri(
                    centroid,
                    to_dvec3(obs.vertices[ot[0] as usize]),
                    to_dvec3(obs.vertices[ot[1] as usize]),
                    to_dvec3(obs.vertices[ot[2] as usize]),
                );
                if d < threshold {
                    penetrating = true;
                    break;
                }
            }
            if penetrating {
                break;
            }
        }
        if penetrating {
            penetration_area_m2 += area;
        }
    }

    (
        min_distance_m,
        penetration_area_m2,
        thickness_bound_m,
        slip_m,
        max_displacement_m,
    )
}

/// Runs an offline replay over paired sock motion frames and host obstacle
/// snapshot frames, enforcing monotonic timestamps, target-removal rollback,
/// topology-revision interpolation resets, and conservative continuous contact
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
        validate_vertices(&format!("sock_frame[{frame_index}]"), &sock_frame.vertices)?;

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
        let mut rollback_count = 0usize;
        let mut ccd_certificates = 0usize;
        let mut target_removed_this_frame = false;

        // Track which cached colliders are present and active in this frame.
        let mut seen_active = BTreeSet::new();
        let mut frame_sweeps_owned: Vec<OwnedSweep> = Vec::new();
        let mut next_cache: BTreeMap<String, CachedObstacle> = BTreeMap::new();

        for sample in &obs_frame.colliders {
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

            let start_verts = match active_cache.get(&sample.collider_id) {
                Some(prev) if prev.revision == sample.topology_revision => {
                    if prev.vertices.len() == resolved_end.len() {
                        prev.vertices.clone()
                    } else {
                        outcomes.push(StepOutcome::TopologyReset {
                            collider_id: sample.collider_id.clone(),
                            prev_revision: prev.revision,
                            next_revision: sample.topology_revision,
                        });
                        topology_reset_events += 1;
                        resolved_end.clone()
                    }
                }
                Some(prev) => {
                    outcomes.push(StepOutcome::TopologyReset {
                        collider_id: sample.collider_id.clone(),
                        prev_revision: prev.revision,
                        next_revision: sample.topology_revision,
                    });
                    topology_reset_events += 1;
                    resolved_end.clone()
                }
                None => resolved_end.clone(),
            };

            frame_sweeps_owned.push(OwnedSweep {
                collider_id: sample.collider_id.clone(),
                surface_kind: sample.surface_kind,
                triangles: sample.triangles.clone(),
                start_vertices: start_verts,
                end_vertices: resolved_end.clone(),
                hard_radius_m: sample.hard_radius_m,
                activation_radius_m: sample.activation_radius_m,
            });
            next_cache.insert(
                sample.collider_id.clone(),
                CachedObstacle {
                    revision: sample.topology_revision,
                    vertices: resolved_end,
                    triangles: sample.triangles.clone(),
                    hard_radius_m: sample.hard_radius_m,
                    activation_radius_m: sample.activation_radius_m,
                },
            );
        }

        // Any previously active collider missing from this frame is explicitly removed.
        for prev_id in active_cache.keys() {
            if !seen_active.contains(prev_id)
                && !outcomes.iter().any(|o| matches!(o, StepOutcome::TargetRemoved { collider_id } if collider_id == prev_id))
            {
                outcomes.push(StepOutcome::TargetRemoved {
                    collider_id: prev_id.clone(),
                });
                target_removed_events += 1;
                target_removed_this_frame = true;
            }
        }

        let prev_sock = current_sock.clone();
        let mut feasibility_status = FeasibilityStatus::CertifiedClear;
        let mut accepted = true;

        if !frame_sweeps_owned.is_empty() {
            let substeps = config.max_substeps;
            let mut sub_sock_start = prev_sock.clone();
            let mut sub_obs_starts: Vec<Vec<[f64; 3]>> = frame_sweeps_owned
                .iter()
                .map(|s| s.start_vertices.clone())
                .collect();

            for step in 1..=substeps {
                let t = step as f64 / substeps as f64;
                let sub_sock_end = if step == substeps {
                    sock_frame.vertices.clone()
                } else {
                    lerp_vertices(&prev_sock, &sock_frame.vertices, t)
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
                        outcomes.push(StepOutcome::BlockedContinuousContact { toi_lower });
                        feasibility_status = FeasibilityStatus::RolledBackContact;
                        rollback_count += 1;
                        accepted = false;
                        break;
                    }
                    StepOutcome::Unknown { reason } => {
                        outcomes.push(StepOutcome::Unknown { reason });
                        feasibility_status = FeasibilityStatus::RolledBackUnknown;
                        rollback_count += 1;
                        accepted = false;
                        break;
                    }
                    other => {
                        outcomes.push(other);
                    }
                }
            }
        }

        if accepted {
            if target_removed_this_frame && config.restore_baseline_on_target_removal {
                current_sock = baseline_sock_vertices.to_vec();
                feasibility_status = FeasibilityStatus::ResetToBaseline;
            } else {
                current_sock = sock_frame.vertices.clone();
                outcomes.push(StepOutcome::Accepted);
            }
            active_cache = next_cache;
        } else {
            // Roll back to last feasible sock state; still update active_cache removals/resets
            // so we never read stale transforms from a removed obstacle on the next frame.
            current_sock = prev_sock.clone();
            active_cache = next_cache;
        }

        let (min_distance_m, penetration_area_m2, thickness_bound_m, slip_m, max_displacement_m) =
            compute_geometric_metrics(
                &prev_sock,
                &current_sock,
                sock_triangles,
                sock_hard,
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
        // Piecewise extend (0..0.5), flex (0.5..1.0), hold (1.0..1.5), return (1.5..2.0).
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
