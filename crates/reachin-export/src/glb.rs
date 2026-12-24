use reachin_body::Skeleton;
use reachin_core::OpenPbrSurface;
use reachin_geometry::GeneratedMesh;
use serde_json::json;

fn pad4(buf: &mut Vec<u8>, fill: u8) {
    while !buf.len().is_multiple_of(4) {
        buf.push(fill);
    }
}

fn push_bytes(bin: &mut Vec<u8>, data: &[u8]) -> (usize, usize) {
    pad4(bin, 0);
    let offset = bin.len();
    bin.extend_from_slice(data);
    let len = data.len();
    pad4(bin, 0);
    (offset, len)
}

fn min_max_vec3(iter: impl Iterator<Item = [f32; 3]>) -> ([f32; 3], [f32; 3]) {
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    for p in iter {
        for i in 0..3 {
            mn[i] = mn[i].min(p[i]);
            mx[i] = mx[i].max(p[i]);
        }
    }
    if !mn[0].is_finite() {
        return ([0.0; 3], [0.0; 3]);
    }
    (mn, mx)
}

/// Build a valid glTF 2.0 binary (`.glb`) containing:
/// - mesh attributes (`POSITION`, `NORMAL`, `TANGENT`, `TEXCOORD_0`, `JOINTS_0`, `WEIGHTS_0`)
/// - UE5/MetaHuman-compatible skeleton hierarchy & `inverseBindMatrices`
/// - optional `BS_Stocking_ThighSquish` morph target
/// - embedded `BaseColor`, `Normal`, and `ORM` PNG textures
/// - OpenPBR 1.0 material mapping via `KHR_materials_sheen`, `KHR_materials_clearcoat`,
///   and `KHR_materials_anisotropy`
pub fn build_glb(
    mesh: &GeneratedMesh,
    skeleton: &Skeleton,
    pbr: &OpenPbrSurface,
    include_squish_morph: bool,
    base_color_png: &[u8],
    normal_png: &[u8],
    orm_png: &[u8],
) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let vcount = mesh.vertices.len();

    let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    let normals: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.normal).collect();
    let tangents: Vec<[f32; 4]> = mesh.vertices.iter().map(|v| v.tangent).collect();
    // Baked row zero is the welt end. glTF samples from the top left.
    let uvs: Vec<[f32; 2]> = mesh
        .vertices
        .iter()
        .map(|v| [v.uv[0], 1.0 - v.uv[1]])
        .collect();
    let joints: Vec<[u16; 4]> = mesh.vertices.iter().map(|v| v.joints).collect();
    let weights: Vec<[f32; 4]> = mesh.vertices.iter().map(|v| v.weights).collect();
    let ibms: Vec<[[f32; 4]; 4]> = skeleton
        .joints
        .iter()
        .map(|j| j.inverse_bind_matrix.to_cols_array_2d())
        .collect();

    let (pos_min, pos_max) = min_max_vec3(positions.iter().copied());
    let (morph_min, morph_max) = min_max_vec3(mesh.squish_morph_deltas.iter().copied());

    let (pos_off, pos_len) = push_bytes(&mut bin, bytemuck::cast_slice(&positions));
    let (nrm_off, nrm_len) = push_bytes(&mut bin, bytemuck::cast_slice(&normals));
    let (tan_off, tan_len) = push_bytes(&mut bin, bytemuck::cast_slice(&tangents));
    let (uv_off, uv_len) = push_bytes(&mut bin, bytemuck::cast_slice(&uvs));
    let (jnt_off, jnt_len) = push_bytes(&mut bin, bytemuck::cast_slice(&joints));
    let (wgt_off, wgt_len) = push_bytes(&mut bin, bytemuck::cast_slice(&weights));
    let (idx_off, idx_len) = push_bytes(&mut bin, bytemuck::cast_slice(&mesh.indices));
    let (ibm_off, ibm_len) = push_bytes(&mut bin, bytemuck::cast_slice(&ibms));
    let (bc_off, bc_len) = push_bytes(&mut bin, base_color_png);
    let (nm_off, nm_len) = push_bytes(&mut bin, normal_png);
    let (orm_off, orm_len) = push_bytes(&mut bin, orm_png);

    let mut buffer_views = vec![
        json!({"buffer": 0, "byteOffset": pos_off, "byteLength": pos_len, "target": 34962}), // 0 POS
        json!({"buffer": 0, "byteOffset": nrm_off, "byteLength": nrm_len, "target": 34962}), // 1 NRM
        json!({"buffer": 0, "byteOffset": tan_off, "byteLength": tan_len, "target": 34962}), // 2 TAN
        json!({"buffer": 0, "byteOffset": uv_off,  "byteLength": uv_len,  "target": 34962}), // 3 UV0
        json!({"buffer": 0, "byteOffset": jnt_off, "byteLength": jnt_len, "target": 34962}), // 4 JNT
        json!({"buffer": 0, "byteOffset": wgt_off, "byteLength": wgt_len, "target": 34962}), // 5 WGT
        json!({"buffer": 0, "byteOffset": idx_off, "byteLength": idx_len, "target": 34963}), // 6 IDX
        json!({"buffer": 0, "byteOffset": ibm_off, "byteLength": ibm_len}),                  // 7 IBM
        json!({"buffer": 0, "byteOffset": bc_off,  "byteLength": bc_len}),                   // 8 BC
        json!({"buffer": 0, "byteOffset": nm_off,  "byteLength": nm_len}),                   // 9 NRM PNG
        json!({"buffer": 0, "byteOffset": orm_off, "byteLength": orm_len}),                  // 10 ORM PNG
    ];

    let mut accessors = vec![
        json!({"bufferView": 0, "componentType": 5126, "count": vcount, "type": "VEC3", "min": pos_min, "max": pos_max}),
        json!({"bufferView": 1, "componentType": 5126, "count": vcount, "type": "VEC3"}),
        json!({"bufferView": 2, "componentType": 5126, "count": vcount, "type": "VEC4"}),
        json!({"bufferView": 3, "componentType": 5126, "count": vcount, "type": "VEC2"}),
        json!({"bufferView": 4, "componentType": 5123, "count": vcount, "type": "VEC4"}), // UNSIGNED_SHORT
        json!({"bufferView": 5, "componentType": 5126, "count": vcount, "type": "VEC4"}),
        json!({"bufferView": 6, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR"}), // UNSIGNED_INT
        json!({"bufferView": 7, "componentType": 5126, "count": skeleton.joint_count(), "type": "MAT4"}),
    ];

    let mut primitive = json!({
        "attributes": {
            "POSITION": 0,
            "NORMAL": 1,
            "TANGENT": 2,
            "TEXCOORD_0": 3,
            "JOINTS_0": 4,
            "WEIGHTS_0": 5
        },
        "indices": 6,
        "material": 0
    });

    let mut extras = json!({});
    if include_squish_morph && mesh.squish_morph_deltas.len() == vcount {
        let (m_off, m_len) = push_bytes(&mut bin, bytemuck::cast_slice(&mesh.squish_morph_deltas));
        let bv_idx = buffer_views.len();
        buffer_views.push(json!({"buffer": 0, "byteOffset": m_off, "byteLength": m_len, "target": 34962}));
        let acc_idx = accessors.len();
        accessors.push(json!({
            "bufferView": bv_idx,
            "componentType": 5126,
            "count": vcount,
            "type": "VEC3",
            "min": morph_min,
            "max": morph_max
        }));
        primitive["targets"] = json!([{"POSITION": acc_idx}]);
        extras = json!({"targetNames": ["BS_Stocking_ThighSquish"]});
    }

    // Build glTF nodes: 0..joint_count are skeleton bones, last node is skinned garment mesh.
    let joint_count = skeleton.joint_count();
    let mut children_map: Vec<Vec<usize>> = vec![Vec::new(); joint_count];
    for (i, j) in skeleton.joints.iter().enumerate() {
        if let Some(p) = j.parent {
            children_map[p].push(i);
        }
    }

    let mut nodes: Vec<serde_json::Value> = Vec::with_capacity(joint_count + 1);
    for (i, j) in skeleton.joints.iter().enumerate() {
        let mut node = json!({
            "name": j.name,
            "translation": j.local_translation.to_array(),
        });
        if !children_map[i].is_empty() {
            node["children"] = json!(children_map[i]);
        }
        nodes.push(node);
    }

    let mesh_node_idx = joint_count;
    nodes.push(json!({
        "name": mesh.name,
        "mesh": 0,
        "skin": 0
    }));

    let joint_indices: Vec<usize> = (0..joint_count).collect();

    let mut mesh_obj = json!({
        "name": mesh.name,
        "primitives": [primitive]
    });
    if include_squish_morph && mesh.squish_morph_deltas.len() == vcount {
        mesh_obj["extras"] = extras;
        mesh_obj["weights"] = json!([0.0]);
    }

    let gltf = json!({
        "asset": {
            "version": "2.0",
            "generator": "ReachinStockings 0.1.0"
        },
        "extensionsUsed": [
            "KHR_materials_sheen",
            "KHR_materials_clearcoat",
            "KHR_materials_anisotropy"
        ],
        "scene": 0,
        "scenes": [{
            "name": "ReachinStockingsScene",
            "nodes": [0, mesh_node_idx]
        }],
        "nodes": nodes,
        "skins": [{
            "name": "UE5_MetaHuman_LowerBody",
            "inverseBindMatrices": 7,
            "skeleton": 0,
            "joints": joint_indices
        }],
        "meshes": [mesh_obj],
        "materials": [{
            "name": "MI_Stocking_Procedural",
            "alphaMode": "BLEND",
            "doubleSided": true,
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicRoughnessTexture": { "index": 2 },
                "metallicFactor": pbr.base_metalness.clamp(0.0, 1.0),
                "roughnessFactor": 1.0
            },
            "normalTexture": { "index": 1, "scale": 1.0 },
            "occlusionTexture": { "index": 2, "strength": 1.0 },
            "extensions": {
                "KHR_materials_sheen": {
                    "sheenColorFactor": [
                        pbr.fuzz_color[0].clamp(0.0, 1.0),
                        pbr.fuzz_color[1].clamp(0.0, 1.0),
                        pbr.fuzz_color[2].clamp(0.0, 1.0)
                    ],
                    "sheenRoughnessFactor": pbr.fuzz_roughness.clamp(0.0, 1.0)
                },
                "KHR_materials_clearcoat": {
                    "clearcoatFactor": pbr.coat_weight.clamp(0.0, 1.0),
                    "clearcoatRoughnessFactor": pbr.coat_roughness.clamp(0.0, 1.0)
                },
                "KHR_materials_anisotropy": {
                    "anisotropyStrength": pbr.specular_roughness_anisotropy.clamp(0.0, 1.0),
                    "anisotropyRotation": std::f32::consts::FRAC_PI_2
                }
            }
        }],
        "textures": [
            { "source": 0 },
            { "source": 1 },
            { "source": 2 }
        ],
        "images": [
            { "bufferView": 8, "mimeType": "image/png", "name": "BaseColor" },
            { "bufferView": 9, "mimeType": "image/png", "name": "Normal" },
            { "bufferView": 10, "mimeType": "image/png", "name": "ORM" }
        ],
        "bufferViews": buffer_views,
        "accessors": accessors,
        "buffers": [{ "byteLength": bin.len() }]
    });

    let mut json_bytes = serde_json::to_vec(&gltf).expect("valid glTF JSON");
    pad4(&mut json_bytes, b' ');
    pad4(&mut bin, 0);

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    // GLB Header
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    // JSON Chunk
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes()); // "JSON"
    out.extend_from_slice(&json_bytes);
    // BIN Chunk
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes()); // "BIN\0"
    out.extend_from_slice(&bin);
    out
}
