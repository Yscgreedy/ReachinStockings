use glam::{DMat4, DQuat, DVec3, DVec4, Vec3};
use reachin_core::{BodyInputOrientation, ExternalBodyInput};
use serde_json::Value;

/// The axis, scale and shift actually applied to the imported positions.
#[derive(Debug, Clone, Copy)]
pub struct BodyNormalization {
    pub rotated_z_up: bool,
    pub explicit_input: Option<ExternalBodyInput>,
    pub meters_per_position_unit: f32,
    /// Subtracted after the rotation and scale, in canonical axes and meters.
    pub shift_meters: Vec3,
}

impl BodyNormalization {
    /// Maps a file position (OBJ) or POSITION accessor value (GLB) to canonical meters.
    pub fn canonical_from_positions(self) -> DMat4 {
        let s = f64::from(self.meters_per_position_unit);
        if let Some(input) = self.explicit_input {
            let axis = |v| explicit_to_canonical_axes(input.orientation, v).as_dvec3().extend(0.0);
            return DMat4::from_cols(
                s * axis(Vec3::X),
                s * axis(Vec3::Y),
                s * axis(Vec3::Z),
                (-self.shift_meters.as_dvec3()).extend(1.0),
            );
        }
        let (y, z) = if self.rotated_z_up {
            (-DVec4::Z, DVec4::Y)
        } else {
            (DVec4::Y, DVec4::Z)
        };
        DMat4::from_cols(
            s * DVec4::X,
            s * y,
            s * z,
            (-self.shift_meters.as_dvec3()).extend(1.0),
        )
    }
}

/// Rotations only: canonical +Y is up, +Z points forward and +X is the left side.
pub(crate) fn explicit_to_canonical_axes(orientation: BodyInputOrientation, p: Vec3) -> Vec3 {
    match orientation {
        BodyInputOrientation::YUpPositiveZ => p,
        BodyInputOrientation::YUpNegativeZ => Vec3::new(-p.x, p.y, -p.z),
        BodyInputOrientation::ZUpPositiveY => Vec3::new(-p.x, p.z, p.y),
        BodyInputOrientation::ZUpNegativeY => Vec3::new(p.x, p.z, -p.y),
    }
}

#[derive(Debug, Clone, Copy)]
pub enum BodyPositionSpace {
    RawPositions,
    ObjFile,
    GlbAccessor,
}

#[derive(Debug, Clone, Copy)]
pub enum BodyScenePlacement {
    /// The source file has position coordinates, not a scene hierarchy.
    NotApplicable,
    /// The one supported static mesh instance's scene transform, in glTF meters.
    GlbScene {
        scene_index: usize,
        mesh_node_index: usize,
        scene_from_positions: DMat4,
    },
    /// POSITION values were usable for sampling, but are not reliable scene coordinates.
    Unavailable { reason: &'static str },
}

#[derive(Debug, Clone, Copy)]
pub struct BodyAlignment {
    pub normalization: BodyNormalization,
    pub position_space: BodyPositionSpace,
    pub scene_placement: BodyScenePlacement,
}

/// Identify one static instance of the only mesh whose raw positions are loaded.
/// This describes placement; it does not turn the body loader into a scene evaluator.
pub(crate) fn glb_scene_placement(json: &Value, bin_len: usize) -> BodyScenePlacement {
    match single_static_scene_transform(json, bin_len) {
        Ok((scene_index, mesh_node_index, scene_from_positions)) => BodyScenePlacement::GlbScene {
            scene_index,
            mesh_node_index,
            scene_from_positions,
        },
        Err(reason) => BodyScenePlacement::Unavailable { reason },
    }
}

fn single_static_scene_transform(
    json: &Value,
    bin_len: usize,
) -> Result<(usize, usize, DMat4), &'static str> {
    let meshes = json["meshes"].as_array().ok_or("unsupported_mesh_layout")?;
    let [mesh] = meshes.as_slice() else {
        return Err("unsupported_mesh_layout");
    };
    let primitives = mesh["primitives"]
        .as_array()
        .ok_or("unsupported_mesh_layout")?;
    if primitives
        .iter()
        .any(|p| p["extensions"].get("KHR_draco_mesh_compression").is_some())
    {
        return Err("draco_geometry_not_evaluated");
    }
    if primitives.iter().any(|p| p.get("targets").is_some()) || mesh.get("weights").is_some() {
        return Err("morph_targets_not_evaluated");
    }
    if primitives
        .iter()
        .any(|p| p.get("mode").is_some_and(|m| m.as_u64() != Some(4)))
    {
        return Err("not_triangle_primitives");
    }
    if json
        .get("animations")
        .is_some_and(|a| a.as_array().is_none_or(|animations| !animations.is_empty()))
    {
        return Err("animations_not_evaluated");
    }

    let bin_buffer = json["buffers"].get(0).ok_or("unverified_embedded_bin")?;
    let declared_len = index(&bin_buffer["byteLength"])
        .filter(|&len| len > 0)
        .ok_or("unverified_embedded_bin")?;
    if bin_buffer.get("uri").is_some()
        || bin_len.checked_sub(declared_len).is_none_or(|pad| pad > 3)
    {
        return Err("unverified_embedded_bin");
    }
    if !primitives.iter().all(|primitive| {
        let position = &primitive["attributes"]["POSITION"];
        uses_plain_glb_accessor(json, position, "VEC3", &[5126], declared_len)
            && primitive.get("indices").is_none_or(|idx| {
                uses_plain_glb_accessor(json, idx, "SCALAR", &[5121, 5123, 5125], declared_len)
            })
    }) {
        return Err("unsupported_position_or_index_layout");
    }

    let scenes = json["scenes"].as_array().ok_or("no_unambiguous_scene")?;
    let scene_index = match json.get("scene") {
        Some(value) => index(value).ok_or("no_unambiguous_scene")?,
        None if scenes.len() == 1 => 0,
        None => return Err("no_unambiguous_scene"),
    };
    let scene = scenes.get(scene_index).ok_or("no_unambiguous_scene")?;
    let nodes = json["nodes"].as_array().ok_or("invalid_scene_hierarchy")?;
    let roots = scene["nodes"].as_array().ok_or("invalid_scene_hierarchy")?;
    let mut stack: Vec<(&Value, Option<usize>)> = roots.iter().map(|root| (root, None)).collect();
    let mut visited = vec![false; nodes.len()];
    let mut parents = vec![None; nodes.len()];
    let mut mesh_instance = None;
    while let Some((entry, parent)) = stack.pop() {
        let i = index(entry).ok_or("invalid_scene_hierarchy")?;
        let node = nodes.get(i).ok_or("invalid_scene_hierarchy")?;
        if !node.is_object() || std::mem::replace(&mut visited[i], true) {
            return Err("invalid_scene_hierarchy");
        }
        parents[i] = parent;

        if let Some(mesh_index) = node.get("mesh") {
            if node["extensions"].get("EXT_mesh_gpu_instancing").is_some() {
                return Err("gpu_instances_not_evaluated");
            }
            if index(mesh_index) != Some(0) {
                return Err("invalid_mesh_instance");
            }
            if node.get("skin").is_some() {
                return Err("source_skin_not_evaluated");
            }
            if node.get("weights").is_some() {
                return Err("morph_targets_not_evaluated");
            }
            if mesh_instance.replace(i).is_some() {
                return Err("multiple_mesh_instances");
            }
        }
        if let Some(children) = node.get("children") {
            let children = children.as_array().ok_or("invalid_scene_hierarchy")?;
            stack.extend(children.iter().map(|child| (child, Some(i))));
        }
    }

    let mesh_node_index = mesh_instance.ok_or("no_active_mesh_instance")?;
    let mut current = Some(mesh_node_index);
    let mut scene_from_positions = DMat4::IDENTITY;
    while let Some(i) = current {
        scene_from_positions =
            node_similarity(&nodes[i]).ok_or("unsupported_node_transform")? * scene_from_positions;
        current = parents[i];
    }
    if !positive_similarity(scene_from_positions) {
        return Err("unsupported_node_transform");
    }
    Ok((scene_index, mesh_node_index, scene_from_positions))
}

fn index(value: &Value) -> Option<usize> {
    usize::try_from(value.as_u64()?).ok()
}

fn uses_plain_glb_accessor(
    json: &Value,
    reference: &Value,
    shape: &str,
    components: &[u64],
    declared_len: usize,
) -> bool {
    let Some(accessor) = index(reference).and_then(|i| json["accessors"].get(i)) else {
        return false;
    };
    let Some(view) = index(&accessor["bufferView"]).and_then(|i| json["bufferViews"].get(i)) else {
        return false;
    };
    let offset = match view.get("byteOffset") {
        Some(value) => index(value),
        None => Some(0),
    };
    let valid_view = offset
        .zip(index(&view["byteLength"]))
        .and_then(|(offset, len)| offset.checked_add(len))
        .is_some_and(|end| end <= declared_len);
    valid_view
        && accessor["type"].as_str() == Some(shape)
        && accessor["componentType"]
            .as_u64()
            .is_some_and(|c| components.contains(&c))
        && accessor.get("sparse").is_none()
        && view["buffer"].as_u64() == Some(0)
        && view["extensions"].get("EXT_meshopt_compression").is_none()
        && (shape != "SCALAR" || view.get("byteStride").is_none())
}

fn tuple<const N: usize>(value: &Value) -> Option<[f64; N]> {
    let values = value.as_array()?;
    if values.len() != N {
        return None;
    }
    let mut result = [0.0; N];
    for (dst, value) in result.iter_mut().zip(values) {
        *dst = value.as_f64().filter(|x| x.is_finite())?;
    }
    Some(result)
}

fn tuple_or<const N: usize>(node: &Value, key: &str, default: [f64; N]) -> Option<[f64; N]> {
    match node.get(key) {
        Some(value) => tuple(value),
        None => Some(default),
    }
}

fn node_similarity(node: &Value) -> Option<DMat4> {
    let transform = if let Some(matrix) = node.get("matrix") {
        if ["translation", "rotation", "scale"]
            .iter()
            .any(|key| node.get(key).is_some())
        {
            return None;
        }
        DMat4::from_cols_array(&tuple(matrix)?)
    } else {
        let translation = DVec3::from_array(tuple_or(node, "translation", [0.0; 3])?);
        let rotation = DQuat::from_array(tuple_or(node, "rotation", [0.0, 0.0, 0.0, 1.0])?);
        let scale = DVec3::from_array(tuple_or(node, "scale", [1.0; 3])?);
        if (rotation.length_squared() - 1.0).abs() > 1e-6 || scale.min_element() <= 0.0 {
            return None;
        }
        DMat4::from_scale_rotation_translation(scale, rotation.normalize(), translation)
    };
    positive_similarity(transform).then_some(transform)
}

fn positive_similarity(m: DMat4) -> bool {
    if !m.is_finite() || [m.x_axis.w, m.y_axis.w, m.z_axis.w, m.w_axis.w] != [0.0, 0.0, 0.0, 1.0] {
        return false;
    }
    let [x, y, z] = [
        m.x_axis.truncate(),
        m.y_axis.truncate(),
        m.z_axis.truncate(),
    ];
    let [sx, sy, sz] = [x.length(), y.length(), z.length()];
    if !sx.is_finite()
        || !sy.is_finite()
        || !sz.is_finite()
        || sx.min(sy).min(sz) <= 0.0
        || (sx - sy).abs() > 1e-6 * sx
        || (sx - sz).abs() > 1e-6 * sx
    {
        return false;
    }
    let [x, y, z] = [x / sx, y / sy, z / sz];
    x.dot(y).abs() <= 1e-6
        && y.dot(z).abs() <= 1e-6
        && z.dot(x).abs() <= 1e-6
        && x.cross(y).dot(z) > 0.0
        && m.inverse().is_finite()
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn single_instance() -> Value {
        let q = std::f64::consts::FRAC_1_SQRT_2;
        json!({
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }],
            "accessors": [
                { "bufferView": 0, "type": "VEC3", "componentType": 5126 },
                { "bufferView": 1, "type": "SCALAR", "componentType": 5123 },
            ],
            "buffers": [{ "byteLength": 720 }],
            "bufferViews": [{ "buffer": 0, "byteLength": 432 }, { "buffer": 0, "byteOffset": 432, "byteLength": 288 }],
            "scene": 0,
            "scenes": [{ "nodes": [0] }, { "nodes": [2] }],
            "nodes": [
                { "children": [1], "translation": [1.0, 3.0, 2.0],
                  "scale": [2.0, 2.0, 2.0], "rotation": [0.0, q, 0.0, q] },
                { "mesh": 0, "matrix": [
                    1.25, 0.0, 0.0, 0.0, 0.0, 1.25, 0.0, 0.0,
                    0.0, 0.0, 1.25, 0.0, 0.4, -0.1, 0.2, 1.0,
                ] },
                { "mesh": 0, "translation": [8.0, 0.0, 0.0] }
            ],
        })
    }

    #[test]
    fn maps_the_selected_static_instance_through_its_parent() {
        let BodyScenePlacement::GlbScene {
            scene_index,
            mesh_node_index,
            scene_from_positions,
        } = glb_scene_placement(&single_instance(), 720)
        else {
            panic!("expected the active scene's single static instance to be supported");
        };
        assert_eq!((scene_index, mesh_node_index), (0, 1));
        let point = DVec3::new(0.1, 0.5, -0.4);
        let scene_point = scene_from_positions.transform_point3(point);
        assert!(scene_point.abs_diff_eq(DVec3::new(0.4, 4.05, 0.95), 1e-12));
        assert!(
            scene_from_positions
                .inverse()
                .transform_point3(scene_point)
                .abs_diff_eq(point, 1e-12)
        );
    }

    #[test]
    fn never_marks_unresolved_scene_placement_as_available() {
        type Case = (&'static str, fn(&mut Value));
        let cases: [Case; 13] = [
            ("draco_geometry_not_evaluated", |j| {
                j["meshes"][0]["primitives"][0]["extensions"]["KHR_draco_mesh_compression"] =
                    json!({"bufferView": 2, "attributes": {"POSITION": 0}});
            }),
            ("unverified_embedded_bin", |j| {
                j["buffers"][0]["uri"] = json!("alternate.bin")
            }),
            ("unverified_embedded_bin", |j| {
                j["buffers"][0]["byteLength"] = json!(721)
            }),
            ("unsupported_position_or_index_layout", |j| {
                j["bufferViews"][1]["byteLength"] = json!(289)
            }),
            ("gpu_instances_not_evaluated", |j| {
                j["nodes"][1]["extensions"]["EXT_mesh_gpu_instancing"] =
                    json!({"attributes": {"TRANSLATION": 2}});
            }),
            ("multiple_mesh_instances", |j| {
                j["scenes"][0]["nodes"] = json!([0, 2])
            }),
            ("no_unambiguous_scene", |j| {
                j.as_object_mut().unwrap().remove("scene");
            }),
            ("source_skin_not_evaluated", |j| {
                j["nodes"][1]["skin"] = json!(0)
            }),
            ("morph_targets_not_evaluated", |j| {
                j["nodes"][1]["weights"] = json!([0.5])
            }),
            ("unsupported_node_transform", |j| {
                j["nodes"][0]["scale"] = json!([1, 2, 1])
            }),
            ("unsupported_node_transform", |j| {
                j["nodes"][0]["scale"] = json!([-1, 1, 1])
            }),
            ("invalid_scene_hierarchy", |j| {
                j["nodes"][1]["children"] = json!([0])
            }),
            ("unsupported_position_or_index_layout", |j| {
                j["accessors"][0]["sparse"] = json!({})
            }),
        ];
        for (expected, mutate) in cases {
            let mut fixture = single_instance();
            mutate(&mut fixture);
            match glb_scene_placement(&fixture, 720) {
                BodyScenePlacement::Unavailable { reason } => assert_eq!(reason, expected),
                other => panic!("expected {expected}, got {other:?}"),
            }
        }
    }
}
