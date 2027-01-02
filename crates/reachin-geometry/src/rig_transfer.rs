//! Provenanced host rig and shape-target transfer across LODs, subdivision,
//! and UV/tangent corner splits (#220).
//!
//! This module does not enlarge `GarmentVertex`, `SurfaceSample`, `MAX_JOINTS`,
//! or `Skeleton`. Unbound vertices, lost LOD faces, cross-side neighbors, and
//! ambiguous bridge neighborhoods fail closed or report explicit
//! `VertexRigStatus::Unavailable` — never fabricated weights or blind nearest
//! neighbor fallbacks.

use std::collections::BTreeMap;

use glam::DVec3;
use reachin_body::host_rig::{
    HostPose, HostRigV1, JointInfluence, JointSide, WEIGHT_NORM_TOLERANCE,
};
use reachin_body::semantic::SemanticSide;
use serde::{Deserialize, Serialize};

use crate::mesh_types::{FaceRetention, GeneratedMesh, SourceFaceReference};
use crate::render_subdivision::LinearSubdivisionPlan;

pub const RIG_TRANSFER_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeamAncestorKind {
    UvSeam,
    ToeClosureRidge,
    CutBoundary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeamAncestor {
    pub kind: SeamAncestorKind,
    pub ancestor_id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeRegionKind {
    CrossToeBridge,
    SuspendedGap,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BridgeAnchor {
    pub garment_vertex: u32,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum VertexBindingInput {
    SourceTriangle {
        source_triangle: u32,
        source_vertices: [u32; 3],
        barycentric: [f64; 3],
        side: SemanticSide,
        bind_position: [f64; 3],
        seam_ancestor: Option<SeamAncestor>,
    },
    ConstrainedBridge {
        region: BridgeRegionKind,
        side: SemanticSide,
        bind_position: [f64; 3],
        anchors: Vec<BridgeAnchor>,
        seam_ancestor: Option<SeamAncestor>,
    },
    Unbound {
        side: SemanticSide,
        reason: UnavailableReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostQuantization {
    None,
    Unorm8,
    Unorm16,
    Float32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransferPolicy {
    pub require_external_host_rig: bool,
    /// `None` preserves all influences (no forced 4/16 limit).
    pub max_influences: Option<usize>,
    /// Maximum discarded weight mass allowed when `max_influences` truncates.
    pub max_truncation_loss: f64,
    pub quantization: HostQuantization,
    pub allow_constrained_bridges: bool,
    /// Max Euclidean spread among bridge anchor displacement vectors across
    /// verification poses before rejecting the neighborhood as ambiguous.
    pub max_pose_prediction_spread_m: f64,
    pub expected_topology_sha256: Option<String>,
    pub fail_on_unavailable: bool,
}

impl Default for TransferPolicy {
    fn default() -> Self {
        Self {
            require_external_host_rig: true,
            max_influences: None,
            max_truncation_loss: 1e-3,
            quantization: HostQuantization::None,
            allow_constrained_bridges: true,
            max_pose_prediction_spread_m: 0.015,
            expected_topology_sha256: None,
            fail_on_unavailable: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum UnavailableReason {
    MissingBinding,
    InvalidBindPosition,
    SourceTopologyChanged,
    CrossSideBinding {
        expected: SemanticSide,
        found: JointSide,
    },
    UnreliableBridgeNeighborhood {
        detail: String,
    },
    AmbiguousPosePrediction {
        max_spread_m: f64,
        limit_m: f64,
    },
    TruncationBudgetExceeded {
        dropped_weight: f64,
        limit: f64,
    },
    LodSimplificationLost {
        fate: String,
    },
    BundledReferenceRigRejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum VertexRigStatus {
    Bound,
    Unavailable { reason: UnavailableReason },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransferredProvenance {
    SourceTriangle {
        source_triangle: u32,
        source_vertices: [u32; 3],
        barycentric: [f64; 3],
    },
    ConstrainedBridge {
        region: BridgeRegionKind,
        anchor_vertices: Vec<u32>,
    },
    SubdividedFromCoarse {
        coarse_vertices: [u32; 3],
        numerator: [u8; 3],
        denominator: u8,
    },
    RetainedFromLod0 {
        lod0_vertex: u32,
    },
    TangentSplitFromRaw {
        raw_vertex: u32,
    },
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferredShapeDelta {
    pub target_id: String,
    pub position_delta: [f64; 3],
    pub normal_delta: Option<[f64; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantizationDiagnostics {
    pub mode: HostQuantization,
    pub max_weight_error: f64,
    pub max_position_error_m: f64,
    /// Quantized integer weights (u8 stored in u16 for Unorm8, u16 for Unorm16, empty for Float32).
    pub quantized_weights: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferredVertexRig {
    pub status: VertexRigStatus,
    pub side: SemanticSide,
    pub provenance: TransferredProvenance,
    pub seam_ancestor: Option<SeamAncestor>,
    pub influences: Vec<JointInfluence>,
    pub raw_influence_count: usize,
    pub dropped_weight: f64,
    pub shape_deltas: Vec<TransferredShapeDelta>,
    pub bind_readback_error_m: Option<f64>,
    pub quantization: Option<QuantizationDiagnostics>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferredRigMesh {
    pub version: u32,
    pub lod: u8,
    pub rig_id: String,
    pub rig_revision: u32,
    pub source_topology_sha256: String,
    /// Digest of the exact validated host rig, including weights and shape targets.
    pub source_rig_sha256: String,
    pub vertices: Vec<TransferredVertexRig>,
    pub bound_count: usize,
    pub unavailable_count: usize,
    pub max_weight_norm_error: f64,
    pub max_bind_readback_error_m: f64,
    pub max_dropped_weight: f64,
    pub max_quantization_weight_error: f64,
    pub max_quantization_position_error_m: f64,
}

impl TransferredRigMesh {
    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoseVerificationReport {
    pub checked_vertices: usize,
    pub unavailable_vertices: usize,
    pub cross_side_violations: usize,
    pub max_readback_error_m: Option<f64>,
}

fn unavailable_vertex(side: SemanticSide, reason: UnavailableReason, seam: Option<SeamAncestor>) -> TransferredVertexRig {
    TransferredVertexRig {
        status: VertexRigStatus::Unavailable { reason },
        side,
        provenance: TransferredProvenance::Unavailable,
        seam_ancestor: seam,
        influences: Vec::new(),
        raw_influence_count: 0,
        dropped_weight: 0.0,
        shape_deltas: Vec::new(),
        bind_readback_error_m: None,
        quantization: None,
    }
}

type QuantizedInfluences = (
    Vec<JointInfluence>,
    usize,
    f64,
    f64,
    Option<QuantizationDiagnostics>,
);

fn finalize_influences(
    rig: &HostRigV1,
    side: SemanticSide,
    weights_map: BTreeMap<String, f64>,
    bind_position: [f64; 3],
    policy: &TransferPolicy,
    verification_poses: &[HostPose],
) -> Result<QuantizedInfluences, UnavailableReason> {
    if bind_position.iter().any(|component| !component.is_finite()) {
        return Err(UnavailableReason::InvalidBindPosition);
    }
    let mut entries: Vec<JointInfluence> = weights_map
        .into_iter()
        .filter(|(_, w)| *w > 0.0)
        .map(|(joint_id, weight)| JointInfluence { joint_id, weight })
        .collect();
    if entries.is_empty() {
        return Err(UnavailableReason::MissingBinding);
    }
    for inf in &entries {
        if !inf.weight.is_finite() || inf.weight < 0.0 {
            return Err(UnavailableReason::MissingBinding);
        }
        let Some(joint) = rig.joint(&inf.joint_id) else {
            return Err(UnavailableReason::MissingBinding);
        };
        if !joint.side.matches_semantic_side(side) {
            return Err(UnavailableReason::CrossSideBinding {
                expected: side,
                found: joint.side,
            });
        }
    }

    // Deterministic ordering: weight descending, then joint_id ascending.
    entries.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.joint_id.cmp(&b.joint_id))
    });

    let raw_count = entries.len();
    let total_raw: f64 = entries.iter().map(|e| e.weight).sum();
    if !total_raw.is_finite() || total_raw <= 0.0 {
        return Err(UnavailableReason::MissingBinding);
    }
    for e in &mut entries {
        e.weight /= total_raw;
    }

    let mut dropped_weight = 0.0_f64;
    if let Some(cap) = policy.max_influences
        && entries.len() > cap
    {
        if cap == 0 {
            return Err(UnavailableReason::TruncationBudgetExceeded {
                dropped_weight: 1.0,
                limit: policy.max_truncation_loss,
            });
        }
        dropped_weight = entries[cap..].iter().map(|e| e.weight).sum();
        if dropped_weight > policy.max_truncation_loss + 1e-12 {
            return Err(UnavailableReason::TruncationBudgetExceeded {
                dropped_weight,
                limit: policy.max_truncation_loss,
            });
        }
        entries.truncate(cap);
        let kept_sum: f64 = entries.iter().map(|e| e.weight).sum();
        if kept_sum <= 0.0 {
            return Err(UnavailableReason::MissingBinding);
        }
        for e in &mut entries {
            e.weight /= kept_sum;
        }
    }

    let norm_err = (entries.iter().map(|e| e.weight).sum::<f64>() - 1.0).abs();
    if norm_err > WEIGHT_NORM_TOLERANCE {
        return Err(UnavailableReason::MissingBinding);
    }

    let quantization = compute_quantization(rig, bind_position, &entries, policy.quantization, verification_poses);
    Ok((entries, raw_count, dropped_weight, norm_err, quantization))
}

fn quantize_largest_remainder(weights: &[f64], scale: u32) -> Vec<u16> {
    let mut floors: Vec<u32> = Vec::with_capacity(weights.len());
    let mut rems: Vec<(usize, f64)> = Vec::with_capacity(weights.len());
    let mut sum = 0u32;
    for (i, &w) in weights.iter().enumerate() {
        let exact = (w * f64::from(scale)).clamp(0.0, f64::from(scale));
        let fl = exact.floor() as u32;
        floors.push(fl);
        rems.push((i, exact - f64::from(fl)));
        sum += fl;
    }
    let remaining = scale.saturating_sub(sum) as usize;
    rems.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for &(idx, _) in rems.iter().take(remaining) {
        floors[idx] += 1;
    }
    floors.into_iter().map(|v| v as u16).collect()
}

fn compute_quantization(
    rig: &HostRigV1,
    bind_position: [f64; 3],
    entries: &[JointInfluence],
    mode: HostQuantization,
    poses: &[HostPose],
) -> Option<QuantizationDiagnostics> {
    if mode == HostQuantization::None {
        return None;
    }
    let weights: Vec<f64> = entries.iter().map(|e| e.weight).collect();
    let (dequant, quantized_weights): (Vec<f64>, Vec<u16>) = match mode {
        HostQuantization::None => unreachable!(),
        HostQuantization::Unorm8 => {
            let q = quantize_largest_remainder(&weights, 255);
            let dq = q.iter().map(|&v| f64::from(v) / 255.0).collect();
            (dq, q)
        }
        HostQuantization::Unorm16 => {
            let q = quantize_largest_remainder(&weights, 65535);
            let dq = q.iter().map(|&v| f64::from(v) / 65535.0).collect();
            (dq, q)
        }
        HostQuantization::Float32 => {
            let dq = weights.iter().map(|&w| f64::from(w as f32)).collect();
            (dq, Vec::new())
        }
    };
    let max_weight_error = weights
        .iter()
        .zip(&dequant)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f64, f64::max);

    let q_infs: Vec<JointInfluence> = entries
        .iter()
        .zip(&dequant)
        .map(|(e, &w)| JointInfluence {
            joint_id: e.joint_id.clone(),
            weight: w,
        })
        .collect();
    let mut max_position_error_m = 0.0_f64;
    let bind_pose = rig.bind_pose();
    for pose in std::iter::once(&bind_pose).chain(poses.iter()) {
        if let (Ok(p_ref), Ok(p_q)) = (
            rig.evaluate_point(bind_position, entries, &[], pose),
            rig.evaluate_point(bind_position, &q_infs, &[], pose),
        ) {
            let err = (DVec3::from_array(p_ref) - DVec3::from_array(p_q)).length();
            if err > max_position_error_m {
                max_position_error_m = err;
            }
        }
    }

    Some(QuantizationDiagnostics {
        mode,
        max_weight_error,
        max_position_error_m,
        quantized_weights,
    })
}

fn interpolate_shape_deltas(
    rig: &HostRigV1,
    vertex_weights: &[(u32, f64)],
) -> Vec<TransferredShapeDelta> {
    let mut pos_map: BTreeMap<String, DVec3> = BTreeMap::new();
    let mut norm_map: BTreeMap<String, DVec3> = BTreeMap::new();
    let mut has_norm: BTreeMap<String, bool> = BTreeMap::new();
    for target in &rig.as_input().shape_targets {
        for &(sv, w) in vertex_weights {
            if let Some(d) = target.deltas.iter().find(|d| d.vertex == sv) {
                *pos_map.entry(target.id.clone()).or_insert(DVec3::ZERO) +=
                    DVec3::from_array(d.position_delta) * w;
                if let Some(nd) = d.normal_delta {
                    *norm_map.entry(target.id.clone()).or_insert(DVec3::ZERO) +=
                        DVec3::from_array(nd) * w;
                    has_norm.insert(target.id.clone(), true);
                }
            }
        }
    }
    pos_map
        .into_iter()
        .map(|(target_id, pd)| {
            let normal_delta = has_norm
                .get(&target_id)
                .copied()
                .unwrap_or(false)
                .then(|| norm_map.get(&target_id).copied().unwrap_or(DVec3::ZERO).to_array());
            TransferredShapeDelta {
                target_id,
                position_delta: pd.to_array(),
                normal_delta,
            }
        })
        .collect()
}

fn interpolate_vertex_shape_deltas(
    anchor_deltas: &[(&[TransferredShapeDelta], f64)],
) -> Vec<TransferredShapeDelta> {
    let mut pos_map: BTreeMap<String, DVec3> = BTreeMap::new();
    let mut norm_map: BTreeMap<String, DVec3> = BTreeMap::new();
    let mut has_norm: BTreeMap<String, bool> = BTreeMap::new();
    for &(deltas, w) in anchor_deltas {
        for d in deltas {
            *pos_map.entry(d.target_id.clone()).or_insert(DVec3::ZERO) +=
                DVec3::from_array(d.position_delta) * w;
            if let Some(nd) = d.normal_delta {
                *norm_map.entry(d.target_id.clone()).or_insert(DVec3::ZERO) +=
                    DVec3::from_array(nd) * w;
                has_norm.insert(d.target_id.clone(), true);
            }
        }
    }
    pos_map
        .into_iter()
        .map(|(target_id, pd)| {
            let normal_delta = has_norm
                .get(&target_id)
                .copied()
                .unwrap_or(false)
                .then(|| norm_map.get(&target_id).copied().unwrap_or(DVec3::ZERO).to_array());
            TransferredShapeDelta {
                target_id,
                position_delta: pd.to_array(),
                normal_delta,
            }
        })
        .collect()
}

fn tally_mesh(
    lod: u8,
    rig: &HostRigV1,
    source_rig_sha256: String,
    vertices: Vec<TransferredVertexRig>,
    max_weight_norm_error: f64,
) -> TransferredRigMesh {
    let mut bound_count = 0usize;
    let mut unavailable_count = 0usize;
    let mut max_bind_readback_error_m = 0.0_f64;
    let mut max_dropped_weight = 0.0_f64;
    let mut max_quantization_weight_error = 0.0_f64;
    let mut max_quantization_position_error_m = 0.0_f64;
    for v in &vertices {
        match v.status {
            VertexRigStatus::Bound => bound_count += 1,
            VertexRigStatus::Unavailable { .. } => unavailable_count += 1,
        }
        if let Some(e) = v.bind_readback_error_m {
            max_bind_readback_error_m = max_bind_readback_error_m.max(e);
        }
        max_dropped_weight = max_dropped_weight.max(v.dropped_weight);
        if let Some(q) = &v.quantization {
            max_quantization_weight_error = max_quantization_weight_error.max(q.max_weight_error);
            max_quantization_position_error_m =
                max_quantization_position_error_m.max(q.max_position_error_m);
        }
    }
    TransferredRigMesh {
        version: RIG_TRANSFER_VERSION,
        lod,
        rig_id: rig.as_input().rig_id.clone(),
        rig_revision: rig.as_input().rig_revision,
        source_topology_sha256: rig.as_input().bind_mesh.topology_sha256.clone(),
        source_rig_sha256,
        vertices,
        bound_count,
        unavailable_count,
        max_weight_norm_error,
        max_bind_readback_error_m,
        max_dropped_weight,
        max_quantization_weight_error,
        max_quantization_position_error_m,
    }
}

fn validate_transfer_context(
    rig: &HostRigV1,
    verification_poses: &[HostPose],
    policy: &TransferPolicy,
) -> Result<(), String> {
    if !policy.max_truncation_loss.is_finite()
        || !(0.0..=1.0).contains(&policy.max_truncation_loss)
    {
        return Err("max_truncation_loss must be finite and in [0, 1]".into());
    }
    if !policy.max_pose_prediction_spread_m.is_finite() || policy.max_pose_prediction_spread_m < 0.0
    {
        return Err("max_pose_prediction_spread_m must be finite and nonnegative".into());
    }
    if policy.require_external_host_rig {
        rig.require_external_host_rig()?;
    }
    if let Some(expected_hash) = &policy.expected_topology_sha256
        && *expected_hash != rig.as_input().bind_mesh.topology_sha256
    {
        return Err(format!(
            "source topology hash mismatch: expected {expected_hash:?}, got {:?}",
            rig.as_input().bind_mesh.topology_sha256
        ));
    }
    for pose in verification_poses {
        rig.validate_pose(pose)?;
    }
    Ok(())
}

fn require_matching_host_rig(rig: &HostRigV1, transferred: &TransferredRigMesh) -> Result<(), String> {
    let input = rig.as_input();
    if transferred.version != RIG_TRANSFER_VERSION {
        return Err(format!("unsupported rig transfer version {}", transferred.version));
    }
    if transferred.rig_id != input.rig_id || transferred.rig_revision != input.rig_revision {
        return Err("host rig identity or revision differs from the transfer source".into());
    }
    if transferred.source_topology_sha256 != input.bind_mesh.topology_sha256 {
        return Err("host topology digest differs from the transfer source".into());
    }
    if transferred.source_rig_sha256 != rig.digest_sha256()? {
        return Err("host rig content digest differs from the transfer source".into());
    }
    Ok(())
}

/// Transfers host rig weights and shape targets onto LOD0 vertices using
/// explicit source-triangle bindings and constrained same-side bridge anchors.
pub fn transfer_rig_to_lod0(
    rig: &HostRigV1,
    bindings: &[VertexBindingInput],
    verification_poses: &[HostPose],
    policy: &TransferPolicy,
) -> Result<TransferredRigMesh, String> {
    validate_transfer_context(rig, verification_poses, policy)?;
    let source_rig_sha256 = rig.digest_sha256()?;
    let bind_mesh = &rig.as_input().bind_mesh;
    let source_tris = bind_mesh.indices.as_chunks::<3>().0;
    let mut results: Vec<Option<TransferredVertexRig>> = vec![None; bindings.len()];
    let mut max_norm_err = 0.0_f64;

    // Pass 1: SourceTriangle and Unbound vertices.
    for (vi, binding) in bindings.iter().enumerate() {
        match binding {
            VertexBindingInput::SourceTriangle {
                source_triangle,
                source_vertices,
                barycentric,
                side,
                bind_position,
                seam_ancestor,
            } => {
                let fail_or_unavail = |reason: UnavailableReason| -> Result<TransferredVertexRig, String> {
                    if policy.fail_on_unavailable {
                        Err(format!("vertex {vi}: {reason:?}"))
                    } else {
                        Ok(unavailable_vertex(*side, reason, *seam_ancestor))
                    }
                };
                let Some(&actual_tri) = source_tris.get(*source_triangle as usize) else {
                    results[vi] = Some(fail_or_unavail(UnavailableReason::SourceTopologyChanged)?);
                    continue;
                };
                if actual_tri != *source_vertices {
                    results[vi] = Some(fail_or_unavail(UnavailableReason::SourceTopologyChanged)?);
                    continue;
                }
                if barycentric.iter().any(|b| !b.is_finite() || *b < -1e-9)
                    || (barycentric[0] + barycentric[1] + barycentric[2] - 1.0).abs()
                        > WEIGHT_NORM_TOLERANCE
                {
                    results[vi] = Some(fail_or_unavail(UnavailableReason::MissingBinding)?);
                    continue;
                }
                let mut side_err = None;
                for &sv in source_vertices {
                    let sv_side = bind_mesh.vertex_sides[sv as usize];
                    if !sv_side.matches_semantic_side(*side) {
                        side_err = Some(UnavailableReason::CrossSideBinding {
                            expected: *side,
                            found: sv_side,
                        });
                        break;
                    }
                }
                if let Some(reason) = side_err {
                    results[vi] = Some(fail_or_unavail(reason)?);
                    continue;
                }

                let mut weights_map: BTreeMap<String, f64> = BTreeMap::new();
                let mut interp_bind = DVec3::ZERO;
                let mut vw = Vec::with_capacity(3);
                for (&sv, &bw) in source_vertices.iter().zip(barycentric) {
                    let w = bw.max(0.0);
                    interp_bind += DVec3::from_array(bind_mesh.positions[sv as usize]) * w;
                    vw.push((sv, w));
                    for inf in &rig.as_input().vertex_influences[sv as usize] {
                        *weights_map.entry(inf.joint_id.clone()).or_insert(0.0) += inf.weight * w;
                    }
                }
                let bind_err = (interp_bind - DVec3::from_array(*bind_position)).length();
                if !bind_err.is_finite() {
                    results[vi] = Some(fail_or_unavail(UnavailableReason::InvalidBindPosition)?);
                    continue;
                }
                match finalize_influences(
                    rig,
                    *side,
                    weights_map,
                    *bind_position,
                    policy,
                    verification_poses,
                ) {
                    Ok((influences, raw_count, dropped, norm_err, quantization)) => {
                        max_norm_err = max_norm_err.max(norm_err);
                        let shape_deltas = interpolate_shape_deltas(rig, &vw);
                        results[vi] = Some(TransferredVertexRig {
                            status: VertexRigStatus::Bound,
                            side: *side,
                            provenance: TransferredProvenance::SourceTriangle {
                                source_triangle: *source_triangle,
                                source_vertices: *source_vertices,
                                barycentric: *barycentric,
                            },
                            seam_ancestor: *seam_ancestor,
                            influences,
                            raw_influence_count: raw_count,
                            dropped_weight: dropped,
                            shape_deltas,
                            bind_readback_error_m: Some(bind_err),
                            quantization,
                        });
                    }
                    Err(reason) => {
                        results[vi] = Some(fail_or_unavail(reason)?);
                    }
                }
            }
            VertexBindingInput::Unbound { side, reason } => {
                if policy.fail_on_unavailable {
                    return Err(format!("vertex {vi} unbound: {reason:?}"));
                }
                results[vi] = Some(unavailable_vertex(*side, reason.clone(), None));
            }
            VertexBindingInput::ConstrainedBridge { .. } => {}
        }
    }

    // Pass 2: Constrained bridges (cross-toe / suspended gap).
    let bind_pose = rig.bind_pose();
    for (vi, binding) in bindings.iter().enumerate() {
        let VertexBindingInput::ConstrainedBridge {
            region,
            side,
            bind_position,
            anchors,
            seam_ancestor,
        } = binding
        else {
            continue;
        };
        let fail_or_unavail = |reason: UnavailableReason| -> Result<TransferredVertexRig, String> {
            if policy.fail_on_unavailable {
                Err(format!("bridge vertex {vi}: {reason:?}"))
            } else {
                Ok(unavailable_vertex(*side, reason, *seam_ancestor))
            }
        };
        if !policy.allow_constrained_bridges || anchors.is_empty() {
            results[vi] = Some(fail_or_unavail(
                UnavailableReason::UnreliableBridgeNeighborhood {
                    detail: "constrained bridges disallowed or empty anchor list".into(),
                },
            )?);
            continue;
        }
        let mut wsum = 0.0_f64;
        let mut invalid: Option<UnavailableReason> = None;
        let mut primary_anchors = Vec::with_capacity(anchors.len());
        for a in anchors {
            if !a.weight.is_finite() || a.weight < 0.0 {
                invalid = Some(UnavailableReason::UnreliableBridgeNeighborhood {
                    detail: "invalid bridge anchor weight".into(),
                });
                break;
            }
            wsum += a.weight;
            let anchor_index = a.garment_vertex as usize;
            let Some(VertexBindingInput::SourceTriangle {
                bind_position: anchor_position,
                ..
            }) = bindings.get(anchor_index)
            else {
                invalid = Some(UnavailableReason::UnreliableBridgeNeighborhood {
                    detail: format!(
                        "anchor {} must name a primary source triangle binding",
                        a.garment_vertex
                    ),
                });
                break;
            };
            let Some(Some(anchor_rig)) = results.get(anchor_index) else {
                invalid = Some(UnavailableReason::UnreliableBridgeNeighborhood {
                    detail: format!("anchor {} is unresolved", a.garment_vertex),
                });
                break;
            };
            if anchor_rig.status != VertexRigStatus::Bound {
                invalid = Some(UnavailableReason::UnreliableBridgeNeighborhood {
                    detail: format!("anchor {} is unavailable", a.garment_vertex),
                });
                break;
            }
            if anchor_rig.side != *side {
                invalid = Some(UnavailableReason::CrossSideBinding {
                    expected: *side,
                    found: match anchor_rig.side {
                        SemanticSide::Left => JointSide::Left,
                        SemanticSide::Right => JointSide::Right,
                    },
                });
                break;
            }
            primary_anchors.push((a, anchor_rig, *anchor_position));
        }
        if invalid.is_none() && (wsum - 1.0).abs() > WEIGHT_NORM_TOLERANCE {
            invalid = Some(UnavailableReason::UnreliableBridgeNeighborhood {
                detail: format!("bridge anchor weights sum to {wsum}"),
            });
        }
        if let Some(reason) = invalid {
            results[vi] = Some(fail_or_unavail(reason)?);
            continue;
        }

        // Pose-prediction consistency check across anchors.
        let mut max_spread = 0.0_f64;
        for pose in verification_poses {
            let mut disps = Vec::with_capacity(anchors.len());
            for &(_, a_rig, a_bind) in &primary_anchors {
                let deltas_ref: Vec<(&str, [f64; 3])> = a_rig
                    .shape_deltas
                    .iter()
                    .map(|d| (d.target_id.as_str(), d.position_delta))
                    .collect();
                let p_bind = rig.evaluate_point(a_bind, &a_rig.influences, &deltas_ref, &bind_pose)?;
                let p_posed = rig.evaluate_point(a_bind, &a_rig.influences, &deltas_ref, pose)?;
                disps.push(DVec3::from_array(p_posed) - DVec3::from_array(p_bind));
            }
            for i in 0..disps.len() {
                for j in (i + 1)..disps.len() {
                    max_spread = max_spread.max((disps[i] - disps[j]).length());
                }
            }
        }
        if max_spread > policy.max_pose_prediction_spread_m {
            results[vi] = Some(fail_or_unavail(UnavailableReason::AmbiguousPosePrediction {
                max_spread_m: max_spread,
                limit_m: policy.max_pose_prediction_spread_m,
            })?);
            continue;
        }

        let mut weights_map: BTreeMap<String, f64> = BTreeMap::new();
        let mut anchor_deltas: Vec<(&[TransferredShapeDelta], f64)> = Vec::new();
        let mut anchor_vertices = Vec::with_capacity(anchors.len());
        for (a, a_rig, _) in primary_anchors {
            anchor_vertices.push(a.garment_vertex);
            anchor_deltas.push((&a_rig.shape_deltas, a.weight));
            for inf in &a_rig.influences {
                *weights_map.entry(inf.joint_id.clone()).or_insert(0.0) += inf.weight * a.weight;
            }
        }
        match finalize_influences(
            rig,
            *side,
            weights_map,
            *bind_position,
            policy,
            verification_poses,
        ) {
            Ok((influences, raw_count, dropped, norm_err, quantization)) => {
                max_norm_err = max_norm_err.max(norm_err);
                let shape_deltas = interpolate_vertex_shape_deltas(&anchor_deltas);
                results[vi] = Some(TransferredVertexRig {
                    status: VertexRigStatus::Bound,
                    side: *side,
                    provenance: TransferredProvenance::ConstrainedBridge {
                        region: *region,
                        anchor_vertices,
                    },
                    seam_ancestor: *seam_ancestor,
                    influences,
                    raw_influence_count: raw_count,
                    dropped_weight: dropped,
                    shape_deltas,
                    bind_readback_error_m: None,
                    quantization,
                });
            }
            Err(reason) => {
                results[vi] = Some(fail_or_unavail(reason)?);
            }
        }
    }

    let vertices: Vec<TransferredVertexRig> = results
        .into_iter()
        
        .map(|v| v.unwrap_or_else(|| unavailable_vertex(SemanticSide::Left, UnavailableReason::MissingBinding, None)))
        .collect();
    Ok(tally_mesh(0, rig, source_rig_sha256, vertices, max_norm_err))
}

/// Converts actual mesher `SourceFaceReference`s into per-vertex bindings.
pub fn bindings_from_source_faces(
    mesh: &GeneratedMesh,
    faces: &[SourceFaceReference],
    side: SemanticSide,
) -> Result<Vec<VertexBindingInput>, String> {
    if faces.len() != mesh.tri_count() {
        return Err(format!(
            "source face count {} does not match mesh triangle count {}",
            faces.len(),
            mesh.tri_count()
        ));
    }
    let mut out: Vec<Option<VertexBindingInput>> = vec![None; mesh.vertices.len()];
    for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let src = &faces[ti];
        for (k, &vi) in tri.iter().enumerate() {
            let v = vi as usize;
            if out[v].is_none() {
                let p = mesh.vertices[v].position;
                out[v] = Some(VertexBindingInput::SourceTriangle {
                    source_triangle: src.source_triangle,
                    source_vertices: src.source_vertices,
                    barycentric: src.barycentric[k],
                    side,
                    bind_position: [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])],
                    seam_ancestor: None,
                });
            }
        }
    }
    Ok(out
        .into_iter()
        .map(|b| {
            b.unwrap_or(VertexBindingInput::Unbound {
                side,
                reason: UnavailableReason::MissingBinding,
            })
        })
        .collect())
}

/// Transfers a coarse `TransferredRigMesh` across a `LinearSubdivisionPlan`
/// using exact dyadic barycentric weights.
pub fn transfer_across_subdivision(
    rig: &HostRigV1,
    coarse: &TransferredRigMesh,
    coarse_bind_positions: &[[f64; 3]],
    plan: &LinearSubdivisionPlan,
    policy: &TransferPolicy,
    verification_poses: &[HostPose],
) -> Result<TransferredRigMesh, String> {
    require_matching_host_rig(rig, coarse)?;
    validate_transfer_context(rig, verification_poses, policy)?;
    if coarse.vertices.len() != plan.coarse_vertex_count()
        || coarse_bind_positions.len() != plan.coarse_vertex_count()
    {
        return Err("coarse rig/positions length does not match subdivision plan".into());
    }
    let denom = f64::from(plan.denominator());
    let out_count = plan.stats().vertices;
    let mut out = Vec::with_capacity(out_count);
    let mut max_norm_err = 0.0_f64;

    for vi in 0..out_count {
        let (cvs, num) = plan
            .vertex_sample(vi)
            .ok_or_else(|| format!("missing subdivision sample for vertex {vi}"))?;
        let primary_side = coarse.vertices[cvs[0] as usize].side;
        let seam_ancestor = coarse.vertices[cvs[0] as usize].seam_ancestor;
        let mut weights_map: BTreeMap<String, f64> = BTreeMap::new();
        let mut deltas_in: Vec<(&[TransferredShapeDelta], f64)> = Vec::new();
        let mut interp_bind = DVec3::ZERO;
        let mut invalid: Option<UnavailableReason> = None;

        for (&cv, &n) in cvs.iter().zip(&num) {
            if n == 0 {
                continue;
            }
            let w = f64::from(n) / denom;
            let cv_rig = &coarse.vertices[cv as usize];
            if cv_rig.status != VertexRigStatus::Bound {
                invalid = Some(UnavailableReason::MissingBinding);
                break;
            }
            if cv_rig.side != primary_side {
                invalid = Some(UnavailableReason::CrossSideBinding {
                    expected: primary_side,
                    found: match cv_rig.side {
                        SemanticSide::Left => JointSide::Left,
                        SemanticSide::Right => JointSide::Right,
                    },
                });
                break;
            }
            interp_bind += DVec3::from_array(coarse_bind_positions[cv as usize]) * w;
            deltas_in.push((&cv_rig.shape_deltas, w));
            for inf in &cv_rig.influences {
                *weights_map.entry(inf.joint_id.clone()).or_insert(0.0) += inf.weight * w;
            }
        }
        if let Some(reason) = invalid {
            if policy.fail_on_unavailable {
                return Err(format!("subdivided vertex {vi}: {reason:?}"));
            }
            out.push(unavailable_vertex(primary_side, reason, seam_ancestor));
            continue;
        }
        match finalize_influences(
            rig,
            primary_side,
            weights_map,
            interp_bind.to_array(),
            policy,
            verification_poses,
        ) {
            Ok((influences, raw_count, dropped, norm_err, quantization)) => {
                max_norm_err = max_norm_err.max(norm_err);
                let shape_deltas = interpolate_vertex_shape_deltas(&deltas_in);
                out.push(TransferredVertexRig {
                    status: VertexRigStatus::Bound,
                    side: primary_side,
                    provenance: TransferredProvenance::SubdividedFromCoarse {
                        coarse_vertices: cvs,
                        numerator: num,
                        denominator: plan.denominator(),
                    },
                    seam_ancestor,
                    influences,
                    raw_influence_count: raw_count,
                    dropped_weight: dropped,
                    shape_deltas,
                    bind_readback_error_m: Some(0.0),
                    quantization,
                });
            }
            Err(reason) => {
                if policy.fail_on_unavailable {
                    return Err(format!("subdivided vertex {vi}: {reason:?}"));
                }
                out.push(unavailable_vertex(primary_side, reason, seam_ancestor));
            }
        }
    }
    Ok(tally_mesh(
        coarse.lod,
        rig,
        coarse.source_rig_sha256.clone(),
        out,
        max_norm_err,
    ))
}

/// Transfers LOD0 rig bindings to a simplified LOD1/LOD2 strictly along
/// surviving `FaceRetention::Retained` faces. Lost faces are reported as
/// `Unavailable(LodSimplificationLost)` — never re-projected spatially.
pub fn transfer_to_retained_lod(
    lod_index: u8,
    lod0_mesh: &GeneratedMesh,
    lod0_rig: &TransferredRigMesh,
    lod_mesh: &GeneratedMesh,
    retention: &[FaceRetention],
    fail_on_unavailable: bool,
) -> Result<TransferredRigMesh, String> {
    if retention.len() != lod0_mesh.tri_count() {
        return Err(format!(
            "retention length {} does not match LOD0 triangle count {}",
            retention.len(),
            lod0_mesh.tri_count()
        ));
    }
    if lod0_rig.vertices.len() != lod0_mesh.vertices.len() {
        return Err("LOD0 rig vertex count does not match LOD0 mesh".into());
    }
    let lod0_tris = lod0_mesh.indices.as_chunks::<3>().0;
    let lod_tris = lod_mesh.indices.as_chunks::<3>().0;
    let mut mapped: Vec<Option<(u32, TransferredVertexRig)>> = vec![None; lod_mesh.vertices.len()];
    let default_side = lod0_rig
        .vertices
        .first()
        .map_or(SemanticSide::Left, |v| v.side);

    for (src_ti, fate) in retention.iter().enumerate() {
        let FaceRetention::Retained { output_triangle } = *fate else {
            continue;
        };
        let src_tri = lod0_tris[src_ti];
        let dst_tri = lod_tris
            .get(output_triangle as usize)
            .ok_or_else(|| format!("retained output triangle {output_triangle} out of bounds"))?;
        for (&s_vi, &d_vi) in src_tri.iter().zip(dst_tri) {
            let s_rig = &lod0_rig.vertices[s_vi as usize];
            if let Some((prev_s_vi, _)) = &mapped[d_vi as usize] {
                if *prev_s_vi != s_vi {
                    return Err(format!(
                        "LOD{lod_index} vertex {d_vi} claimed by two distinct LOD0 vertices ({prev_s_vi} vs {s_vi})"
                    ));
                }
                continue;
            }
            let mut cloned = s_rig.clone();
            cloned.provenance = TransferredProvenance::RetainedFromLod0 { lod0_vertex: s_vi };
            mapped[d_vi as usize] = Some((s_vi, cloned));
        }
    }

    let mut out = Vec::with_capacity(lod_mesh.vertices.len());
    let mut max_norm_err = 0.0_f64;
    for (vi, entry) in mapped.into_iter().enumerate() {
        match entry {
            Some((_, v)) => {
                match &v.status {
                    VertexRigStatus::Bound => {
                        let sum: f64 = v.influences.iter().map(|i| i.weight).sum();
                        max_norm_err = max_norm_err.max((sum - 1.0).abs());
                    }
                    VertexRigStatus::Unavailable { reason } if fail_on_unavailable => {
                        return Err(format!(
                            "LOD{lod_index} vertex {vi} has unavailable retained binding: {reason:?}"
                        ));
                    }
                    VertexRigStatus::Unavailable { .. } => {}
                }
                out.push(v);
            }
            None => {
                if fail_on_unavailable {
                    return Err(format!(
                        "LOD{lod_index} vertex {vi} has no surviving retained LOD0 face"
                    ));
                }
                out.push(unavailable_vertex(
                    default_side,
                    UnavailableReason::LodSimplificationLost {
                        fate: "collapsed_or_replaced".into(),
                    },
                    None,
                ));
            }
        }
    }

    Ok(TransferredRigMesh {
        version: RIG_TRANSFER_VERSION,
        lod: lod_index,
        rig_id: lod0_rig.rig_id.clone(),
        rig_revision: lod0_rig.rig_revision,
        source_topology_sha256: lod0_rig.source_topology_sha256.clone(),
        source_rig_sha256: lod0_rig.source_rig_sha256.clone(),
        bound_count: out
            .iter()
            .filter(|v| v.status == VertexRigStatus::Bound)
            .count(),
        unavailable_count: out
            .iter()
            .filter(|v| v.status != VertexRigStatus::Bound)
            .count(),
        vertices: out,
        max_weight_norm_error: max_norm_err,
        max_bind_readback_error_m: lod0_rig.max_bind_readback_error_m,
        max_dropped_weight: lod0_rig.max_dropped_weight,
        max_quantization_weight_error: lod0_rig.max_quantization_weight_error,
        max_quantization_position_error_m: lod0_rig.max_quantization_position_error_m,
    })
}

/// Transfers rig data across UV/tangent-domain corner splitting by walking
/// raw and split index streams in lockstep. Preserves `seam_ancestor` and
/// identical weights across duplicated seam corners.
pub fn transfer_across_corner_split(
    raw_mesh: &GeneratedMesh,
    raw_rig: &TransferredRigMesh,
    split_mesh: &GeneratedMesh,
) -> Result<TransferredRigMesh, String> {
    if raw_mesh.indices.len() != split_mesh.indices.len() {
        return Err("raw and split index streams have different corner counts".into());
    }
    if raw_rig.vertices.len() != raw_mesh.vertices.len() {
        return Err("raw rig vertex count does not match raw mesh".into());
    }
    let mut mapped: Vec<Option<(u32, TransferredVertexRig)>> =
        vec![None; split_mesh.vertices.len()];
    for (&r_vi, &s_vi) in raw_mesh.indices.iter().zip(&split_mesh.indices) {
        let rv = &raw_mesh.vertices[r_vi as usize];
        let sv = &split_mesh.vertices[s_vi as usize];
        if rv.position != sv.position || rv.uv != sv.uv {
            return Err(format!(
                "corner split mismatch between raw vertex {r_vi} and split vertex {s_vi}"
            ));
        }
        if let Some((prev_r, _)) = &mapped[s_vi as usize] {
            if *prev_r != r_vi {
                return Err(format!(
                    "split vertex {s_vi} maps to multiple raw vertices ({prev_r} vs {r_vi})"
                ));
            }
            continue;
        }
        let mut cloned = raw_rig.vertices[r_vi as usize].clone();
        cloned.provenance = TransferredProvenance::TangentSplitFromRaw { raw_vertex: r_vi };
        mapped[s_vi as usize] = Some((r_vi, cloned));
    }

    let vertices: Vec<TransferredVertexRig> = mapped
        .into_iter()
        .enumerate()
        .map(|(i, e)| {
            e.map(|(_, v)| v)
                .ok_or_else(|| format!("unreferenced split vertex {i}"))
        })
        .collect::<Result<_, _>>()?;
    Ok(TransferredRigMesh {
        version: RIG_TRANSFER_VERSION,
        lod: raw_rig.lod,
        rig_id: raw_rig.rig_id.clone(),
        rig_revision: raw_rig.rig_revision,
        source_topology_sha256: raw_rig.source_topology_sha256.clone(),
        source_rig_sha256: raw_rig.source_rig_sha256.clone(),
        bound_count: vertices
            .iter()
            .filter(|v| v.status == VertexRigStatus::Bound)
            .count(),
        unavailable_count: vertices
            .iter()
            .filter(|v| v.status != VertexRigStatus::Bound)
            .count(),
        vertices,
        max_weight_norm_error: raw_rig.max_weight_norm_error,
        max_bind_readback_error_m: raw_rig.max_bind_readback_error_m,
        max_dropped_weight: raw_rig.max_dropped_weight,
        max_quantization_weight_error: raw_rig.max_quantization_weight_error,
        max_quantization_position_error_m: raw_rig.max_quantization_position_error_m,
    })
}

/// Evaluates LBS + shape targets for every bound vertex in `pose`, verifying
/// zero cross-side joint weights and optional posed readback accuracy.
pub fn verify_pose_side_and_readback(
    rig: &HostRigV1,
    transferred: &TransferredRigMesh,
    bind_positions: &[[f64; 3]],
    pose: &HostPose,
    expected_posed_positions: Option<&[[f64; 3]]>,
    max_err_m: f64,
) -> Result<PoseVerificationReport, String> {
    require_matching_host_rig(rig, transferred)?;
    rig.validate_pose(pose)?;
    if !max_err_m.is_finite() || max_err_m < 0.0 {
        return Err("posed readback tolerance must be finite and nonnegative".into());
    }
    if transferred.vertices.len() != bind_positions.len() {
        return Err("transferred rig and bind_positions length mismatch".into());
    }
    if bind_positions.iter().flatten().any(|component| !component.is_finite()) {
        return Err("non-finite posed readback bind position".into());
    }
    if let Some(expected) = expected_posed_positions {
        if expected.len() != bind_positions.len() {
            return Err("expected_posed_positions length mismatch".into());
        }
        if expected.iter().flatten().any(|component| !component.is_finite()) {
            return Err("non-finite expected posed readback position".into());
        }
    }
    let mut checked = 0usize;
    let mut unavailable = 0usize;
    let mut cross_side = 0usize;
    let mut max_err: Option<f64> = None;

    for (i, v) in transferred.vertices.iter().enumerate() {
        if v.status != VertexRigStatus::Bound {
            unavailable += 1;
            continue;
        }
        checked += 1;
        for inf in &v.influences {
            let joint = rig
                .joint(&inf.joint_id)
                .ok_or_else(|| format!("vertex {i} references unknown joint {:?}", inf.joint_id))?;
            if !joint.side.matches_semantic_side(v.side) {
                cross_side += 1;
            }
        }
        let deltas_ref: Vec<(&str, [f64; 3])> = v
            .shape_deltas
            .iter()
            .map(|d| (d.target_id.as_str(), d.position_delta))
            .collect();
        let actual = rig.evaluate_point(bind_positions[i], &v.influences, &deltas_ref, pose)?;
        if actual.iter().any(|component| !component.is_finite()) {
            return Err(format!("vertex {i} has a non-finite posed readback position"));
        }
        if let Some(exp) = expected_posed_positions {
            let err = (DVec3::from_array(actual) - DVec3::from_array(exp[i])).length();
            if !err.is_finite() {
                return Err(format!("vertex {i} has a non-finite posed readback error"));
            }
            max_err = Some(max_err.map_or(err, |m| m.max(err)));
            if err > max_err_m {
                return Err(format!(
                    "vertex {i} posed readback error {err:.3e} m exceeds {max_err_m:.3e} m"
                ));
            }
        }
    }
    if cross_side > 0 {
        return Err(format!("detected {cross_side} cross-side joint bindings"));
    }
    Ok(PoseVerificationReport {
        checked_vertices: checked,
        unavailable_vertices: unavailable,
        cross_side_violations: cross_side,
        max_readback_error_m: max_err,
    })
}
