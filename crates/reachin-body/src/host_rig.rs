//! Optional versioned host rig and shape-target contract (v1).
//!
//! This module does not enlarge `SurfaceSample`, `GarmentVertex`, `MAX_JOINTS`,
//! or `Skeleton`. It never treats the bundled 14-bone reference skeleton as an
//! external character's original rig.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::semantic::{NeutralAsset, SemanticSide};

pub const HOST_RIG_VERSION: u32 = 1;
pub const WEIGHT_NORM_TOLERANCE: f64 = 1e-6;
pub const IBM_IDENTITY_TOLERANCE: f64 = 1e-5;

const BUNDLED_REF_RIG_PREFIXES: &[&str] = &["ue5_lower_body_reference", "reachin_bundled_reference"];

fn valid_id(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn compute_topology_sha256(vertex_count: usize, indices: &[u32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update((vertex_count as u64).to_le_bytes());
    hasher.update((indices.len() as u64).to_le_bytes());
    for &idx in indices {
        hasher.update(idx.to_le_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Distinguishes an authored external character host rig from the bundled
/// 14-bone reference skeleton used internally by ReachinStockings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostRigOrigin {
    ExternalHost,
    BundledReference,
}

impl HostRigOrigin {
    pub fn require_external_host_rig(&self) -> Result<(), String> {
        if *self != Self::ExternalHost {
            return Err(
                "bundled reference skeleton cannot be used as an external character host rig"
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointSide {
    Left,
    Right,
    Center,
    Unknown,
}

impl JointSide {
    /// Returns true only when this side is compatible with `target`.
    /// Left/Right never match each other; Unknown is never silently accepted.
    pub fn matches_semantic_side(self, target: SemanticSide) -> bool {
        match (self, target) {
            (Self::Center, _) => true,
            (Self::Left, SemanticSide::Left) => true,
            (Self::Right, SemanticSide::Right) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostJoint {
    pub id: String,
    pub parent_id: Option<String>,
    pub side: JointSide,
    pub bind_world_matrix: [f64; 16],
    pub inverse_bind_matrix: [f64; 16],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostBindMesh {
    pub positions: Vec<[f64; 3]>,
    pub indices: Vec<u32>,
    pub vertex_sides: Vec<JointSide>,
    pub topology_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointInfluence {
    pub joint_id: String,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeVertexDelta {
    pub vertex: u32,
    pub position_delta: [f64; 3],
    pub normal_delta: Option<[f64; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostShapeTarget {
    pub id: String,
    pub deltas: Vec<ShapeVertexDelta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostRigInput {
    pub version: u32,
    pub origin: HostRigOrigin,
    pub source: NeutralAsset,
    pub rig_id: String,
    pub rig_revision: u32,
    pub joints: Vec<HostJoint>,
    pub bind_mesh: HostBindMesh,
    pub vertex_influences: Vec<Vec<JointInfluence>>,
    pub shape_targets: Vec<HostShapeTarget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostPose {
    pub joint_world_matrices: BTreeMap<String, [f64; 16]>,
    pub shape_weights: BTreeMap<String, f64>,
}

/// Validated v1 host rig contract. Supports arbitrary joint counts (>16),
/// non-standard joint names, twist bones, >4 influences per vertex, and sparse
/// shape targets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HostRigV1(HostRigInput);

impl<'de> Deserialize<'de> for HostRigV1 {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let StrictJson(value) = StrictJson::deserialize(input)?;
        let parsed: HostRigInput =
            serde_json::from_value(value.clone()).map_err(D::Error::custom)?;
        let shape = serde_json::to_value(&parsed).map_err(D::Error::custom)?;
        assert_wire_shape(&value, &shape).map_err(D::Error::custom)?;
        Self::try_from(parsed).map_err(D::Error::custom)
    }
}

fn assert_wire_shape(input: &Value, expected: &Value) -> Result<(), &'static str> {
    match (input, expected) {
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, value) in a {
                assert_wire_shape(value, b.get(key).ok_or("unrecognized host rig field")?)?;
            }
            Ok(())
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (value, shape) in a.iter().zip(b) {
                assert_wire_shape(value, shape)?;
            }
            Ok(())
        }
        (Value::Number(_), Value::Number(_))
        | (Value::String(_), Value::String(_))
        | (Value::Bool(_), Value::Bool(_))
        | (Value::Null, Value::Null) => Ok(()),
        _ => Err("host rig wire requires named fields and matching JSON types"),
    }
}

struct StrictJson(Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, SeqAccess, Visitor};
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = StrictJson;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON with unique object keys and finite numbers")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<StrictJson, A::Error> {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(A::Error::custom(format!("duplicate field {key}")));
                    }
                    fields.insert(key, map.next_value::<StrictJson>()?.0);
                }
                Ok(StrictJson(Value::Object(fields)))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<StrictJson, A::Error> {
                let mut items = Vec::new();
                while let Some(StrictJson(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(StrictJson(Value::Array(items)))
            }

            fn visit_str<E: Error>(self, value: &str) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::String(value.into())))
            }

            fn visit_bool<E: Error>(self, value: bool) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Bool(value)))
            }

            fn visit_unit<E: Error>(self) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Null))
            }

            fn visit_u64<E: Error>(self, value: u64) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Number(value.into())))
            }

            fn visit_i64<E: Error>(self, value: i64) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Number(value.into())))
            }

            fn visit_f64<E: Error>(self, value: f64) -> Result<StrictJson, E> {
                let number = serde_json::Number::from_f64(value)
                    .ok_or_else(|| E::custom("non-finite number in host rig JSON"))?;
                Ok(StrictJson(Value::Number(number)))
            }
        }
        input.deserialize_any(Reader)
    }
}

fn validate_mat4_finite_invertible(m: &[f64; 16], label: &str) -> Result<DMat4, String> {
    if m.iter().any(|v| !v.is_finite()) {
        return Err(format!("non-finite entry in {label}"));
    }
    let mat = DMat4::from_cols_array(m);
    let det = mat.determinant();
    if !det.is_finite() || det.abs() <= 1e-12 {
        return Err(format!("singular matrix in {label} (det={det})"));
    }
    Ok(mat)
}

impl TryFrom<HostRigInput> for HostRigV1 {
    type Error = String;

    fn try_from(input: HostRigInput) -> Result<Self, String> {
        if input.version != HOST_RIG_VERSION {
            return Err(format!(
                "unsupported host rig version {}; expected {HOST_RIG_VERSION}",
                input.version
            ));
        }
        if !valid_id(&input.source.mesh_id)
            || !valid_id(&input.source.neutral_pose_id)
            || input.source.mesh_revision == 0
            || input.source.neutral_pose_revision == 0
        {
            return Err("invalid source mesh/neutral pose identity or revision".into());
        }
        if !valid_id(&input.rig_id) || input.rig_revision == 0 {
            return Err("invalid rig_id or zero rig_revision".into());
        }
        if input.joints.is_empty() {
            return Err("host rig must declare at least one joint".into());
        }

        // Validate joints, unique IDs, and IBM * bind_world ≈ I.
        let mut joint_map: BTreeMap<&str, &HostJoint> = BTreeMap::new();
        for (i, joint) in input.joints.iter().enumerate() {
            if !valid_id(&joint.id) {
                return Err(format!("joints[{i}]: invalid joint id {:?}", joint.id));
            }
            if joint_map.insert(joint.id.as_str(), joint).is_some() {
                return Err(format!("joints[{i}]: duplicate joint id {:?}", joint.id));
            }
            let bind = validate_mat4_finite_invertible(
                &joint.bind_world_matrix,
                &format!("joints[{i}].bind_world_matrix"),
            )?;
            let ibm = validate_mat4_finite_invertible(
                &joint.inverse_bind_matrix,
                &format!("joints[{i}].inverse_bind_matrix"),
            )?;
            let prod = ibm * bind;
            let cols = prod.to_cols_array();
            let id_cols = DMat4::IDENTITY.to_cols_array();
            let max_err = cols
                .iter()
                .zip(&id_cols)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f64, f64::max);
            if max_err > IBM_IDENTITY_TOLERANCE {
                return Err(format!(
                    "joints[{i}] ({}): inverse_bind_matrix * bind_world_matrix deviates from identity by {max_err:.3e} (> {IBM_IDENTITY_TOLERANCE:.3e})",
                    joint.id
                ));
            }
        }

        // Validate parent links and acyclicity.
        let mut visited = BTreeSet::new();
        for joint in &input.joints {
            if visited.contains(joint.id.as_str()) {
                continue;
            }
            let mut path = BTreeSet::new();
            let mut current = joint.id.as_str();
            while !visited.contains(current) {
                if !path.insert(current) {
                    return Err(format!("cyclic joint hierarchy at {current:?}"));
                }
                let node = joint_map[current];
                let Some(parent_id) = node.parent_id.as_deref() else {
                    break;
                };
                if !joint_map.contains_key(parent_id) {
                    return Err(format!(
                        "joint {:?} references unknown parent {:?}",
                        node.id, parent_id
                    ));
                }
                current = parent_id;
            }
            visited.extend(path);
        }

        // Validate bind mesh.
        let mesh = &input.bind_mesh;
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            return Err("bind_mesh must have non-empty positions and indices".into());
        }
        if !mesh.indices.len().is_multiple_of(3) {
            return Err("bind_mesh.indices length must be a multiple of 3".into());
        }
        if mesh.vertex_sides.len() != mesh.positions.len() {
            return Err("bind_mesh.vertex_sides length must match bind_mesh.positions".into());
        }
        for (i, pos) in mesh.positions.iter().enumerate() {
            if pos.iter().any(|v| !v.is_finite()) {
                return Err(format!("bind_mesh.positions[{i}] contains non-finite value"));
            }
        }
        let vcount = mesh.positions.len();
        for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            if tri[0] as usize >= vcount || tri[1] as usize >= vcount || tri[2] as usize >= vcount {
                return Err(format!("bind_mesh triangle {t} index out of bounds"));
            }
            if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
                return Err(format!("bind_mesh triangle {t} repeats a corner index"));
            }
        }
        let expected_hash = compute_topology_sha256(vcount, &mesh.indices);
        if mesh.topology_sha256 != expected_hash {
            return Err(format!(
                "bind_mesh.topology_sha256 mismatch: declared {:?}, computed {:?}",
                mesh.topology_sha256, expected_hash
            ));
        }

        // Validate vertex influences (arbitrary >4 influences and >16 joints).
        if input.vertex_influences.len() != vcount {
            return Err(
                "vertex_influences length must match bind_mesh.positions length".into(),
            );
        }
        for (vi, infs) in input.vertex_influences.iter().enumerate() {
            if infs.is_empty() {
                return Err(format!("vertex_influences[{vi}] is empty"));
            }
            let mut seen_joints = BTreeSet::new();
            let mut sum = 0.0_f64;
            for inf in infs {
                if !inf.weight.is_finite() || inf.weight < 0.0 {
                    return Err(format!(
                        "vertex_influences[{vi}] ({}) has invalid weight {}",
                        inf.joint_id, inf.weight
                    ));
                }
                if !joint_map.contains_key(inf.joint_id.as_str()) {
                    return Err(format!(
                        "vertex_influences[{vi}] references unknown joint {:?}",
                        inf.joint_id
                    ));
                }
                if !seen_joints.insert(inf.joint_id.as_str()) {
                    return Err(format!(
                        "vertex_influences[{vi}] duplicates joint {:?}",
                        inf.joint_id
                    ));
                }
                sum += inf.weight;
            }
            if (sum - 1.0).abs() > WEIGHT_NORM_TOLERANCE {
                return Err(format!(
                    "vertex_influences[{vi}] weight sum {sum} deviates from 1.0 by more than {WEIGHT_NORM_TOLERANCE:.3e}"
                ));
            }
        }

        // Validate shape targets.
        let mut target_ids = BTreeSet::new();
        for (ti, target) in input.shape_targets.iter().enumerate() {
            if !valid_id(&target.id) {
                return Err(format!("shape_targets[{ti}]: invalid target id"));
            }
            if !target_ids.insert(target.id.as_str()) {
                return Err(format!(
                    "shape_targets[{ti}]: duplicate target id {:?}",
                    target.id
                ));
            }
            let mut seen_verts = BTreeSet::new();
            for delta in &target.deltas {
                if delta.vertex as usize >= vcount {
                    return Err(format!(
                        "shape_targets[{}] vertex {} out of bounds",
                        target.id, delta.vertex
                    ));
                }
                if !seen_verts.insert(delta.vertex) {
                    return Err(format!(
                        "shape_targets[{}] duplicates vertex {}",
                        target.id, delta.vertex
                    ));
                }
                if delta.position_delta.iter().any(|v| !v.is_finite()) {
                    return Err(format!(
                        "shape_targets[{}] vertex {} has non-finite position_delta",
                        target.id, delta.vertex
                    ));
                }
                if let Some(nd) = delta.normal_delta
                    && nd.iter().any(|v| !v.is_finite())
                {
                    return Err(format!(
                        "shape_targets[{}] vertex {} has non-finite normal_delta",
                        target.id, delta.vertex
                    ));
                }
            }
        }

        Ok(Self(input))
    }
}

impl HostRigV1 {
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn as_input(&self) -> &HostRigInput {
        &self.0
    }

    pub fn digest_sha256(&self) -> Result<String, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        Ok(sha256_hex(&bytes))
    }

    pub fn require_external_host_rig(&self) -> Result<(), String> {
        self.0.origin.require_external_host_rig()?;
        let lower = self.0.rig_id.to_ascii_lowercase();
        if BUNDLED_REF_RIG_PREFIXES.iter().any(|p| lower.starts_with(p)) {
            return Err(format!(
                "rig_id {:?} matches bundled reference skeleton provenance and cannot masquerade as an external character host rig",
                self.0.rig_id
            ));
        }
        Ok(())
    }

    pub fn joint(&self, id: &str) -> Option<&HostJoint> {
        self.0.joints.iter().find(|j| j.id == id)
    }

    pub fn bind_pose(&self) -> HostPose {
        let joint_world_matrices = self
            .0
            .joints
            .iter()
            .map(|j| (j.id.clone(), j.bind_world_matrix))
            .collect();
        let shape_weights = self
            .0
            .shape_targets
            .iter()
            .map(|t| (t.id.clone(), 0.0))
            .collect();
        HostPose {
            joint_world_matrices,
            shape_weights,
        }
    }

    pub fn validate_pose(&self, pose: &HostPose) -> Result<(), String> {
        for joint in &self.0.joints {
            let Some(m) = pose.joint_world_matrices.get(&joint.id) else {
                return Err(format!("pose missing joint world matrix for {:?}", joint.id));
            };
            validate_mat4_finite_invertible(m, &format!("pose.joint_world_matrices[{}]", joint.id))?;
        }
        let known_targets: BTreeSet<&str> =
            self.0.shape_targets.iter().map(|t| t.id.as_str()).collect();
        for (target_id, &w) in &pose.shape_weights {
            if !known_targets.contains(target_id.as_str()) {
                return Err(format!("pose references unknown shape target {target_id:?}"));
            }
            if !w.is_finite() {
                return Err(format!("pose shape weight for {target_id:?} is non-finite"));
            }
        }
        Ok(())
    }

    /// Evaluates shape deltas followed by linear blend skinning in `f64`.
    pub fn evaluate_point(
        &self,
        bind_position: [f64; 3],
        influences: &[JointInfluence],
        shape_deltas: &[(&str, [f64; 3])],
        pose: &HostPose,
    ) -> Result<[f64; 3], String> {
        if bind_position.iter().any(|v| !v.is_finite()) {
            return Err("non-finite bind_position".into());
        }
        let mut shaped = DVec3::from_array(bind_position);
        for &(target_id, delta) in shape_deltas {
            if delta.iter().any(|v| !v.is_finite()) {
                return Err(format!("non-finite shape delta for {target_id:?}"));
            }
            let w = pose.shape_weights.get(target_id).copied().unwrap_or(0.0);
            if !w.is_finite() {
                return Err(format!("non-finite shape weight for {target_id:?}"));
            }
            shaped += DVec3::from_array(delta) * w;
        }
        let mut out = DVec3::ZERO;
        let mut wsum = 0.0_f64;
        for inf in influences {
            if !inf.weight.is_finite() || inf.weight < 0.0 {
                return Err(format!("invalid influence weight for {:?}", inf.joint_id));
            }
            let joint = self
                .joint(&inf.joint_id)
                .ok_or_else(|| format!("unknown joint {:?}", inf.joint_id))?;
            let world = pose
                .joint_world_matrices
                .get(&inf.joint_id)
                .ok_or_else(|| format!("pose missing joint world matrix for {:?}", inf.joint_id))?;
            let m_world = validate_mat4_finite_invertible(world, &inf.joint_id)?;
            let m_ibm = DMat4::from_cols_array(&joint.inverse_bind_matrix);
            out += (m_world * (m_ibm * shaped.extend(1.0))).truncate() * inf.weight;
            wsum += inf.weight;
        }
        if (wsum - 1.0).abs() > WEIGHT_NORM_TOLERANCE {
            return Err(format!(
                "influence weights sum to {wsum} (tolerance {WEIGHT_NORM_TOLERANCE:.3e})"
            ));
        }
        Ok(out.to_array())
    }

    pub fn source_shape_deltas(&self, vertex: usize) -> Vec<(&str, [f64; 3])> {
        let v = vertex as u32;
        self.0
            .shape_targets
            .iter()
            .filter_map(|t| {
                t.deltas
                    .iter()
                    .find(|d| d.vertex == v)
                    .map(|d| (t.id.as_str(), d.position_delta))
            })
            .collect()
    }

    pub fn evaluate_source_vertex(&self, vertex: usize, pose: &HostPose) -> Result<[f64; 3], String> {
        let pos = self
            .0
            .bind_mesh
            .positions
            .get(vertex)
            .copied()
            .ok_or_else(|| format!("source vertex {vertex} out of bounds"))?;
        let infs = &self.0.vertex_influences[vertex];
        let deltas = self.source_shape_deltas(vertex);
        self.evaluate_point(pos, infs, &deltas, pose)
    }

    pub fn evaluate_source_triangle_barycentric(
        &self,
        triangle: usize,
        bary: [f64; 3],
        pose: &HostPose,
    ) -> Result<[f64; 3], String> {
        let tri = self
            .0
            .bind_mesh
            .indices
            .as_chunks::<3>()
            .0
            .get(triangle)
            .copied()
            .ok_or_else(|| format!("source triangle {triangle} out of bounds"))?;
        if bary.iter().any(|b| !b.is_finite() || *b < -1e-9)
            || (bary[0] + bary[1] + bary[2] - 1.0).abs() > WEIGHT_NORM_TOLERANCE
        {
            return Err("invalid barycentric coordinates".into());
        }
        let mut p = DVec3::ZERO;
        for (&sv, &w) in tri.iter().zip(&bary) {
            p += DVec3::from_array(self.evaluate_source_vertex(sv as usize, pose)?) * w;
        }
        Ok(p.to_array())
    }
}
