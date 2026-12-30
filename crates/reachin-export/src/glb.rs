pub(crate) mod zone_bands;
use reachin_body::Skeleton;
use reachin_core::{OpenPbrSurface, Recipe, strain::Reference};
use reachin_geometry::GeneratedMesh;
use serde_json::json;

use crate::{
    display_scene::{
        CAMERA_NAME, DisplayScene, FAR_METERS, NEAR_METERS, POSE_ACTION, POSE_HOLD_SECONDS,
        VERTICAL_FOV,
    },
    glb_material, tangent_domains,
};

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

pub(crate) const THIGH_RELEASE_TARGET: &str = "BS_Stocking_ThighRelease";

type Vec3Deltas = Vec<[f32; 3]>;

pub(crate) struct ThighReleaseMorph {
    positions: Vec3Deltas,
    normals: Option<Vec3Deltas>,
    tangents: Option<Vec3Deltas>,
}

impl ThighReleaseMorph {
    fn position_only(mesh: &GeneratedMesh) -> Option<Self> {
        let deltas = &mesh.squish_morph_deltas;
        if deltas.len() != mesh.vertices.len()
            || !deltas.iter().flatten().all(|d| d.is_finite())
            || !deltas.iter().flatten().any(|&d| d != 0.0)
        {
            return None;
        }
        Some(Self {
            positions: deltas.iter().map(|delta| delta.map(|d| -d)).collect(),
            normals: None,
            tangents: None,
        })
    }

    pub(crate) fn from_endpoints(
        basis: &GeneratedMesh,
        released: &GeneratedMesh,
    ) -> Result<Option<Self>, String> {
        let pairs = || basis.vertices.iter().zip(&released.vertices);
        if basis.vertices.len() != released.vertices.len()
            || basis.indices != released.indices
            || !pairs().all(|(a, b)| {
                a.uv == b.uv
                    && a.joints == b.joints
                    && a.weights == b.weights
                    && a.tangent[3] == b.tangent[3]
            })
        {
            return Err(format!(
                "{}: thigh release requires matching topology, UVs, skin and tangent signs",
                basis.name
            ));
        }

        let delta = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| b[i] - a[i]);
        let positions: Vec3Deltas = pairs()
            .map(|(a, b)| delta(a.position, b.position))
            .collect();
        if !positions.iter().flatten().any(|&d| d != 0.0) {
            return Ok(None);
        }

        let normals: Vec3Deltas = pairs().map(|(a, b)| delta(a.normal, b.normal)).collect();
        let tangents: Vec3Deltas = pairs()
            .map(|(a, b)| std::array::from_fn(|i| b.tangent[i] - a.tangent[i]))
            .collect();
        if [&positions, &normals, &tangents]
            .into_iter()
            .flatten()
            .flatten()
            .any(|d| !d.is_finite())
        {
            return Err(format!("{}: non-finite thigh release delta", basis.name));
        }
        Ok(Some(Self {
            positions,
            normals: Some(normals),
            tangents: Some(tangents),
        }))
    }
}

/// Build a rigged glTF 2.0 binary with embedded PBR textures.
///
/// This legacy convenience API has no error channel. For otherwise valid input
/// whose tangent domains cannot be generated, TANGENT is omitted so the
/// importer may reconstruct it. This API is not a general mesh validator.
/// Use [try_build_glb] to require explicit valid tangents. The optional release
/// shape is position-only.
pub fn build_glb(
    mesh: &GeneratedMesh,
    skeleton: &Skeleton,
    pbr: &OpenPbrSurface,
    include_squish_morph: bool,
    base_color_png: &[u8],
    normal_png: &[u8],
    orm_png: &[u8],
) -> Vec<u8> {
    try_build_glb(
        mesh,
        skeleton,
        pbr,
        include_squish_morph,
        base_color_png,
        normal_png,
        orm_png,
    )
    .unwrap_or_else(|_| {
        let release = include_squish_morph
            .then(|| ThighReleaseMorph::position_only(mesh))
            .flatten();
        build_glb_document(
            mesh,
            skeleton,
            pbr,
            release.as_ref(),
            false,
            SheenMapping::LegacyTint,
            [base_color_png, normal_png, orm_png],
            &[],
        )
        .pack()
    })
}

/// Build a GLB with validated MikkTSpace corner tangent domains. The optional
/// release shape is position-only; package exports have full endpoint data.
pub fn try_build_glb(
    mesh: &GeneratedMesh,
    skeleton: &Skeleton,
    pbr: &OpenPbrSurface,
    include_squish_morph: bool,
    base_color_png: &[u8],
    normal_png: &[u8],
    orm_png: &[u8],
) -> Result<Vec<u8>, String> {
    let (mesh, _) = tangent_domains::split(mesh, None)?;
    let release = include_squish_morph
        .then(|| ThighReleaseMorph::position_only(&mesh))
        .flatten();
    Ok(
        build_glb_document(
            &mesh,
            skeleton,
            pbr,
            release.as_ref(),
            true,
            SheenMapping::LegacyTint,
            [base_color_png, normal_png, orm_png],
            &[],
        )
        .pack(),
    )
}

#[derive(Clone, Copy)]
pub(crate) enum SheenMapping {
    LegacyTint,
    WeightedFuzz,
}

impl SheenMapping {
    fn color_factor(self, pbr: &OpenPbrSurface) -> [f32; 3] {
        let color = pbr.fuzz_color.map(|c| c.clamp(0.0, 1.0));
        match self {
            Self::LegacyTint => color,
            Self::WeightedFuzz => color.map(|c| c * pbr.fuzz_weight.clamp(0.0, 1.0)),
        }
    }
}

pub(crate) struct PreparedGlb {
    mesh: GeneratedMesh,
    release: Option<ThighReleaseMorph>,
    tangent_omission: Option<tangent_domains::DegenerateUvBasis>,
}

/// A single skinned accessory sub-mesh paired with its compiled OpenPBR 1.0 surface.
pub struct AccessoryGlbPart<'a> {
    pub name: &'a str,
    pub mesh: &'a GeneratedMesh,
    pub pbr: &'a OpenPbrSurface,
    pub is_lace: bool,
}

impl PreparedGlb {
    pub(crate) fn mesh(&self) -> &GeneratedMesh {
        &self.mesh
    }

    pub(crate) fn new(
        basis: &GeneratedMesh,
        released: Option<&GeneratedMesh>,
        allow_external_uv_omission: bool,
    ) -> Result<Self, String> {
        let (mesh, released) = match tangent_domains::split_with_report(basis, released) {
            Ok(meshes) => meshes,
            Err(tangent_domains::SplitError::Invalid(reason)) => return Err(reason),
            Err(tangent_domains::SplitError::IncompleteDegenerateUv(report)) => {
                if !allow_external_uv_omission
                    || released.is_some()
                    || basis
                        .squish_morph_deltas
                        .iter()
                        .flatten()
                        .any(|&d| d != 0.0)
                {
                    return Err(report.error(&basis.name));
                }
                return Ok(Self {
                    mesh: basis.clone(),
                    release: None,
                    tangent_omission: Some(report),
                });
            }
        };
        let release = released
            .as_ref()
            .map(|released| ThighReleaseMorph::from_endpoints(&mesh, released))
            .transpose()?
            .flatten();
        Ok(Self {
            mesh,
            release,
            tangent_omission: None,
        })
    }

    pub(crate) fn tangent_omission(&self) -> Option<tangent_domains::DegenerateUvBasis> {
        self.tangent_omission
    }

    pub(crate) fn has_release(&self) -> bool {
        self.release.is_some()
    }

    #[allow(dead_code)]
    pub(crate) fn build(
        &self,
        skeleton: &Skeleton,
        pbr: &OpenPbrSurface,
        sheen_mapping: SheenMapping,
        base_color_png: &[u8],
        normal_png: &[u8],
        orm_png: &[u8],
    ) -> Vec<u8> {
        self.document_with_accessories(
            skeleton,
            pbr,
            sheen_mapping,
            base_color_png,
            normal_png,
            orm_png,
            &[],
        )
        .pack()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn document_with_accessories(
        &self,
        skeleton: &Skeleton,
        pbr: &OpenPbrSurface,
        sheen_mapping: SheenMapping,
        base_color_png: &[u8],
        normal_png: &[u8],
        orm_png: &[u8],
        accessories: &[AccessoryGlbPart<'_>],
    ) -> GlbDocument {
        build_glb_document(
            &self.mesh,
            skeleton,
            pbr,
            self.release.as_ref(),
            self.tangent_omission.is_none(),
            sheen_mapping,
            [base_color_png, normal_png, orm_png],
            accessories,
        )
    }
}

/// One independent material domain on a full LOD0 garment. The index stream
/// addresses the common, already tangent-split render vertex buffer; no UV
/// rescaling, primitive-boundary tangent rebuild or geometric tear is allowed.
pub(crate) struct ChartMaterial<'a> {
    pub name: &'a str,
    pub indices: &'a [u32],
    pub recipe: &'a Recipe,
    pub pbr: &'a OpenPbrSurface,
    pub base: &'a [u8],
    pub normal: &'a [u8],
    pub orm: &'a [u8],
    pub micro: &'a [u8],
    pub optics: &'a [u8],
}

pub(crate) fn build_charted_pair_glb(
    mesh: &GeneratedMesh,
    skeleton: &Skeleton,
    reference: &Reference,
    domains: &[ChartMaterial<'_>; 3],
    identity: serde_json::Value,
) -> Vec<u8> {
    let first = &domains[0];
    let sheen = if first.recipe.export.gltf_weighted_sheen {
        SheenMapping::WeightedFuzz
    } else {
        SheenMapping::LegacyTint
    };
    let mut first_mesh = mesh.clone();
    first_mesh.indices = first.indices.to_vec();
    let mut doc = build_glb_document(
        &first_mesh,
        skeleton,
        first.pbr,
        None,
        true,
        sheen,
        [first.base, first.normal, first.orm],
        &[],
    )
    .with_material_delivery(
        first.pbr,
        first.recipe,
        Some(reference),
        first.micro,
        Some(first.optics),
    );
    // All standard maps use the same explicit periodic U and legacy repeat V
    // sampling in this opt-in delivery. The OpticsV1 sampler remains clamp V.
    let samplers = doc.gltf["samplers"]
        .as_array_mut()
        .expect("generated samplers");
    let sampler = samplers.len();
    samplers.push(glb_material::sampler(10497));
    for texture in &mut doc.gltf["textures"]
        .as_array_mut()
        .expect("generated textures")[..3]
    {
        texture["sampler"] = json!(sampler);
    }
    doc.gltf["materials"][0]["name"] = json!(first.name);
    for (i, name) in [
        "BaseColor",
        "Normal",
        "ORM",
        "MicroDetail_Normal",
        "OpticsV1",
    ]
    .into_iter()
    .enumerate()
    {
        doc.gltf["images"][i]["name"] = json!(format!("{}_{}", first.name, name));
    }

    let first_primitive = doc.gltf["meshes"][0]["primitives"][0].clone();
    let first_material = doc.gltf["materials"][0].clone();
    for (domain_index, domain) in domains.iter().enumerate().skip(1) {
        let mut primitive = first_primitive.clone();
        let indices = domain.indices;
        let (offset, length) = push_bytes(&mut doc.bin, bytemuck::cast_slice(indices));
        let views = doc.gltf["bufferViews"]
            .as_array_mut()
            .expect("generated views");
        let view = views.len();
        views.push(
            json!({"buffer": 0, "byteOffset": offset, "byteLength": length, "target": 34963}),
        );
        let accessors = doc.gltf["accessors"]
            .as_array_mut()
            .expect("generated accessors");
        primitive["indices"] = json!(accessors.len());
        accessors.push(json!({
            "bufferView": view, "componentType": 5125, "count": indices.len(), "type": "SCALAR"
        }));
        primitive["material"] = json!(domain_index);

        let base =
            doc.push_delivery_image(&format!("{}_BaseColor", domain.name), domain.base, 10497);
        let normal =
            doc.push_delivery_image(&format!("{}_Normal", domain.name), domain.normal, 10497);
        let orm = doc.push_delivery_image(&format!("{}_ORM", domain.name), domain.orm, 10497);
        let micro = doc.push_delivery_image(
            &format!("{}_MicroDetail_Normal", domain.name),
            domain.micro,
            10497,
        );
        let optics =
            doc.push_delivery_image(&format!("{}_OpticsV1", domain.name), domain.optics, 33071);
        // Only the authored roughness override can differ between these
        // recipes, expressed by the existing ORM bake and OpenPBR metadata.
        // The remaining standard material factors are identical.
        let mut material = first_material.clone();
        material["name"] = json!(domain.name);
        material["pbrMetallicRoughness"]["baseColorTexture"]["index"] = json!(base);
        material["pbrMetallicRoughness"]["metallicRoughnessTexture"]["index"] = json!(orm);
        material["normalTexture"]["index"] = json!(normal);
        material["occlusionTexture"]["index"] = json!(orm);
        glb_material::stocking(
            &mut material,
            domain.pbr,
            domain.recipe,
            Some(reference),
            true,
            glb_material::StockingTextures {
                base,
                normal,
                orm,
                micro,
                optics: Some(optics),
            },
        );
        doc.gltf["materials"]
            .as_array_mut()
            .expect("generated materials")
            .push(material);
        doc.gltf["meshes"][0]["primitives"]
            .as_array_mut()
            .expect("generated primitives")
            .push(primitive);
    }
    doc.gltf["meshes"][0]["extras"]["reachin_charted_pair_v1"] = identity;
    doc.gltf["buffers"][0]["byteLength"] = json!(doc.bin.len());
    doc.pack()
}

/// Build a standalone modular GLB containing only skinned accessory parts sharing `skeleton`.
pub fn build_accessories_only_glb(
    skeleton: &Skeleton,
    accessories: &[AccessoryGlbPart<'_>],
) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let ibms: Vec<[[f32; 4]; 4]> = skeleton
        .joints
        .iter()
        .map(|j| j.inverse_bind_matrix.to_cols_array_2d())
        .collect();
    let (ibm_off, ibm_len) = push_bytes(&mut bin, bytemuck::cast_slice(&ibms));
    let mut buffer_views = vec![json!({"buffer": 0, "byteOffset": ibm_off, "byteLength": ibm_len})];
    let mut accessors = vec![json!({
        "bufferView": 0, "componentType": 5126, "count": skeleton.joint_count(), "type": "MAT4"
    })];

    let joint_count = skeleton.joint_count();
    let mut children_map: Vec<Vec<usize>> = vec![Vec::new(); joint_count];
    for (i, j) in skeleton.joints.iter().enumerate() {
        if let Some(p) = j.parent {
            children_map[p].push(i);
        }
    }
    let mut nodes: Vec<serde_json::Value> = Vec::with_capacity(joint_count + accessories.len());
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

    let mut meshes = Vec::with_capacity(accessories.len());
    let mut materials = Vec::with_capacity(accessories.len());
    let mut scene_nodes = vec![0usize];
    for part in accessories {
        append_accessory_part(
            part,
            SheenMapping::WeightedFuzz,
            &mut bin,
            &mut buffer_views,
            &mut accessors,
            &mut meshes,
            &mut materials,
            &mut nodes,
            &mut scene_nodes,
        );
    }

    let joint_indices: Vec<usize> = (0..joint_count).collect();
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
            "name": "ReachinAccessoriesScene",
            "nodes": scene_nodes
        }],
        "nodes": nodes,
        "skins": [{
            "name": "UE5_MetaHuman_LowerBody",
            "inverseBindMatrices": 0,
            "skeleton": 0,
            "joints": joint_indices
        }],
        "meshes": meshes,
        "materials": materials,
        "bufferViews": buffer_views,
        "accessors": accessors,
        "buffers": [{ "byteLength": bin.len() }]
    });

    pack_glb(gltf, bin)
}

#[allow(clippy::too_many_arguments)]
fn append_accessory_part(
    part: &AccessoryGlbPart<'_>,
    sheen_mapping: SheenMapping,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<serde_json::Value>,
    accessors: &mut Vec<serde_json::Value>,
    meshes: &mut Vec<serde_json::Value>,
    materials: &mut Vec<serde_json::Value>,
    nodes: &mut Vec<serde_json::Value>,
    scene_nodes: &mut Vec<usize>,
) {
    let mesh = part.mesh;
    if mesh.indices.is_empty() || mesh.vertices.is_empty() {
        return;
    }
    let vcount = mesh.vertices.len();
    let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    let normals: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.normal).collect();
    let uvs: Vec<[f32; 2]> = mesh.vertices.iter().map(|v| [v.uv[0], 1.0 - v.uv[1]]).collect();
    let tangents: Vec<[f32; 4]> = mesh.vertices.iter().map(|v| v.tangent).collect();
    let joints: Vec<[u16; 4]> = mesh.vertices.iter().map(|v| v.joints).collect();
    let weights: Vec<[f32; 4]> = mesh.vertices.iter().map(|v| v.weights).collect();
    let (pos_min, pos_max) = min_max_vec3(positions.iter().copied());

    let push_attr = |bin: &mut Vec<u8>, bvs: &mut Vec<serde_json::Value>, data: &[u8], target: u32| {
        let (off, len) = push_bytes(bin, data);
        let idx = bvs.len();
        bvs.push(json!({"buffer": 0, "byteOffset": off, "byteLength": len, "target": target}));
        idx
    };

    let bv_pos = push_attr(bin, buffer_views, bytemuck::cast_slice(&positions), 34962);
    let bv_nrm = push_attr(bin, buffer_views, bytemuck::cast_slice(&normals), 34962);
    let bv_uv = push_attr(bin, buffer_views, bytemuck::cast_slice(&uvs), 34962);
    let bv_tan = push_attr(bin, buffer_views, bytemuck::cast_slice(&tangents), 34962);
    let bv_jnt = push_attr(bin, buffer_views, bytemuck::cast_slice(&joints), 34962);
    let bv_wgt = push_attr(bin, buffer_views, bytemuck::cast_slice(&weights), 34962);
    let bv_idx = push_attr(bin, buffer_views, bytemuck::cast_slice(&mesh.indices), 34963);

    let base_acc = accessors.len();
    accessors.push(json!({"bufferView": bv_pos, "componentType": 5126, "count": vcount, "type": "VEC3", "min": pos_min, "max": pos_max}));
    accessors.push(json!({"bufferView": bv_nrm, "componentType": 5126, "count": vcount, "type": "VEC3"}));
    accessors.push(json!({"bufferView": bv_uv,  "componentType": 5126, "count": vcount, "type": "VEC2"}));
    accessors.push(json!({"bufferView": bv_tan, "componentType": 5126, "count": vcount, "type": "VEC4"}));
    accessors.push(json!({"bufferView": bv_jnt, "componentType": 5123, "count": vcount, "type": "VEC4"}));
    accessors.push(json!({"bufferView": bv_wgt, "componentType": 5126, "count": vcount, "type": "VEC4"}));
    accessors.push(json!({"bufferView": bv_idx, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR"}));

    let pbr = part.pbr;
    let mat_idx = materials.len();
    let alpha_mode = if part.is_lace {
        "MASK"
    } else if pbr.geometry_opacity < 0.99 {
        "BLEND"
    } else {
        "OPAQUE"
    };
    materials.push(json!({
        "name": format!("MI_{}", part.name.replace(' ', "_")),
        "alphaMode": alpha_mode,
        "doubleSided": true,
        "pbrMetallicRoughness": {
            "baseColorFactor": [
                pbr.base_color[0].clamp(0.0, 1.0),
                pbr.base_color[1].clamp(0.0, 1.0),
                pbr.base_color[2].clamp(0.0, 1.0),
                pbr.geometry_opacity.clamp(0.0, 1.0)
            ],
            "metallicFactor": pbr.base_metalness.clamp(0.0, 1.0),
            "roughnessFactor": pbr.specular_roughness.clamp(0.04, 1.0)
        },
        "extensions": {
            "KHR_materials_sheen": {
                "sheenColorFactor": sheen_mapping.color_factor(pbr),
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
    }));

    glb_material::accessory(&mut materials[mat_idx], pbr);

    let mesh_idx = meshes.len();
    meshes.push(json!({
        "name": mesh.name,
        "primitives": [{
            "attributes": {
                "POSITION": base_acc,
                "NORMAL": base_acc + 1,
                "TEXCOORD_0": base_acc + 2,
                "TANGENT": base_acc + 3,
                "JOINTS_0": base_acc + 4,
                "WEIGHTS_0": base_acc + 5
            },
            "indices": base_acc + 6,
            "material": mat_idx
        }]
    }));

    let node_idx = nodes.len();
    nodes.push(json!({
        "name": part.name,
        "mesh": mesh_idx,
        "skin": 0
    }));
    scene_nodes.push(node_idx);
}

pub(crate) fn pack_glb(gltf: serde_json::Value, mut bin: Vec<u8>) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(&gltf).expect("valid glTF JSON");
    pad4(&mut json_bytes, b' ');
    pad4(&mut bin, 0);

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes()); // "JSON"
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes()); // "BIN\0"
    out.extend_from_slice(&bin);
    out
}

#[allow(clippy::too_many_arguments)]
fn build_glb_document(
    mesh: &GeneratedMesh,
    skeleton: &Skeleton,
    pbr: &OpenPbrSurface,
    release: Option<&ThighReleaseMorph>,
    with_tangents: bool,
    sheen_mapping: SheenMapping,
    [base_color_png, normal_png, orm_png]: [&[u8]; 3],
    accessories: &[AccessoryGlbPart<'_>],
) -> GlbDocument {
    let mut bin: Vec<u8> = Vec::new();
    let vcount = mesh.vertices.len();

    let positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    let normals: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.normal).collect();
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

    let (pos_off, pos_len) = push_bytes(&mut bin, bytemuck::cast_slice(&positions));
    let (nrm_off, nrm_len) = push_bytes(&mut bin, bytemuck::cast_slice(&normals));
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
        json!({"buffer": 0, "byteOffset": uv_off,  "byteLength": uv_len,  "target": 34962}), // 2 UV0
        json!({"buffer": 0, "byteOffset": jnt_off, "byteLength": jnt_len, "target": 34962}), // 3 JNT
        json!({"buffer": 0, "byteOffset": wgt_off, "byteLength": wgt_len, "target": 34962}), // 4 WGT
        json!({"buffer": 0, "byteOffset": idx_off, "byteLength": idx_len, "target": 34963}), // 5 IDX
        json!({"buffer": 0, "byteOffset": ibm_off, "byteLength": ibm_len}), // 6 IBM
        json!({"buffer": 0, "byteOffset": bc_off,  "byteLength": bc_len}),  // 7 BC
        json!({"buffer": 0, "byteOffset": nm_off,  "byteLength": nm_len}),  // 8 NRM PNG
        json!({"buffer": 0, "byteOffset": orm_off, "byteLength": orm_len}), // 9 ORM PNG
    ];

    let mut accessors = vec![
        json!({"bufferView": 0, "componentType": 5126, "count": vcount, "type": "VEC3", "min": pos_min, "max": pos_max}),
        json!({"bufferView": 1, "componentType": 5126, "count": vcount, "type": "VEC3"}),
        json!({"bufferView": 2, "componentType": 5126, "count": vcount, "type": "VEC2"}),
        json!({"bufferView": 3, "componentType": 5123, "count": vcount, "type": "VEC4"}), // UNSIGNED_SHORT
        json!({"bufferView": 4, "componentType": 5126, "count": vcount, "type": "VEC4"}),
        json!({"bufferView": 5, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR"}), // UNSIGNED_INT
        json!({"bufferView": 6, "componentType": 5126, "count": skeleton.joint_count(), "type": "MAT4"}),
    ];

    let mut primitive = json!({
        "attributes": {
            "POSITION": 0,
            "NORMAL": 1,
            "TEXCOORD_0": 2,
            "JOINTS_0": 3,
            "WEIGHTS_0": 4
        },
        "indices": 5,
        "material": 0
    });

    if with_tangents {
        let tangents: Vec<[f32; 4]> = mesh.vertices.iter().map(|v| v.tangent).collect();
        let (offset, length) = push_bytes(&mut bin, bytemuck::cast_slice(&tangents));
        let view = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0, "byteOffset": offset, "byteLength": length, "target": 34962
        }));
        primitive["attributes"]["TANGENT"] = json!(accessors.len());
        accessors.push(json!({
            "bufferView": view, "componentType": 5126, "count": vcount, "type": "VEC4"
        }));
    }

    if let Some(release) = release {
        let mut target = serde_json::Map::new();
        for (name, deltas) in [
            ("POSITION", Some(release.positions.as_slice())),
            ("NORMAL", release.normals.as_deref()),
            (
                "TANGENT",
                if with_tangents {
                    release.tangents.as_deref()
                } else {
                    None
                },
            ),
        ] {
            let Some(deltas) = deltas else { continue };
            let (offset, length) = push_bytes(&mut bin, bytemuck::cast_slice(deltas));
            let view = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": length,
                "target": 34962
            }));
            let (min, max) = min_max_vec3(deltas.iter().copied());
            let accessor = accessors.len();
            accessors.push(json!({
                "bufferView": view,
                "componentType": 5126,
                "count": vcount,
                "type": "VEC3",
                "min": min,
                "max": max
            }));
            target.insert(name.into(), json!(accessor));
        }
        primitive["targets"] = json!([target]);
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
    if release.is_some() {
        mesh_obj["extras"] = json!({"targetNames": [THIGH_RELEASE_TARGET]});
        mesh_obj["weights"] = json!([0.0]);
    }

    let mut meshes = vec![mesh_obj];
    let mut materials = vec![json!({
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
                "sheenColorFactor": sheen_mapping.color_factor(pbr),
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
    })];
    let weighted_specular = pbr.specular_weight != 1.0;
    if weighted_specular {
        // A standard glTF reader can express the authored reflection weight
        // relative to its existing dielectric IOR; the complete IOR stays in the IR.
        materials[0]["extensions"]["KHR_materials_specular"] =
            json!({"specularFactor": pbr.specular_weight.clamp(0.0, 1.0)});
    }
    let mut scene_nodes = vec![0usize, mesh_node_idx];

    for part in accessories {
        append_accessory_part(
            part,
            sheen_mapping,
            &mut bin,
            &mut buffer_views,
            &mut accessors,
            &mut meshes,
            &mut materials,
            &mut nodes,
            &mut scene_nodes,
        );
    }

    let mut gltf = json!({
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
            "nodes": scene_nodes
        }],
        "nodes": nodes,
        "skins": [{
            "name": "UE5_MetaHuman_LowerBody",
            "inverseBindMatrices": 6,
            "skeleton": 0,
            "joints": joint_indices
        }],
        "meshes": meshes,
        "materials": materials,
        "textures": [
            { "source": 0 },
            { "source": 1 },
            { "source": 2 }
        ],
        "images": [
            { "bufferView": 7, "mimeType": "image/png", "name": "BaseColor" },
            { "bufferView": 8, "mimeType": "image/png", "name": "Normal" },
            { "bufferView": 9, "mimeType": "image/png", "name": "ORM" }
        ],
        "bufferViews": buffer_views,
        "accessors": accessors,
        "buffers": [{ "byteLength": bin.len() }]
    });

    if weighted_specular {
        gltf["extensionsUsed"].as_array_mut().unwrap().push(json!("KHR_materials_specular"));
    }

    GlbDocument { gltf, bin }
}

pub(crate) struct GlbDocument {
    gltf: serde_json::Value,
    bin: Vec<u8>,
}

impl GlbDocument {
    pub(crate) fn with_single_leg_identity(mut self, identity: serde_json::Value) -> Self {
        self.gltf["meshes"][0]["extras"]["reachin_single_leg_v1"] = identity;
        self
    }

    pub(crate) fn with_material_delivery(
        mut self,
        pbr: &OpenPbrSurface,
        recipe: &Recipe,
        reference: Option<&Reference>,
        micro_png: &[u8],
        optics_png: Option<&[u8]>,
    ) -> Self {
        let micro = self.push_delivery_image("MicroDetail_Normal", micro_png, 10497);
        let optics = optics_png.map(|bytes| self.push_delivery_image("OpticsV1", bytes, 33071));
        let explicit_tangents = self.gltf["meshes"][0]["primitives"][0]["attributes"]
            .get("TANGENT")
            .is_some();
        let material = &mut self.gltf["materials"][0];
        let texture_index = |value: &serde_json::Value| {
            value["index"].as_u64().expect("existing PBR texture") as usize
        };
        let textures = glb_material::StockingTextures {
            base: texture_index(&material["pbrMetallicRoughness"]["baseColorTexture"]),
            normal: texture_index(&material["normalTexture"]),
            orm: texture_index(&material["occlusionTexture"]),
            micro,
            optics,
        };
        glb_material::stocking(material, pbr, recipe, reference, explicit_tangents, textures);
        self.gltf["buffers"][0]["byteLength"] = json!(self.bin.len());
        self
    }

    fn push_delivery_image(&mut self, name: &str, png: &[u8], wrap_t: u32) -> usize {
        let (offset, length) = push_bytes(&mut self.bin, png);
        let views = self.gltf["bufferViews"].as_array_mut().expect("generated views");
        let view = views.len();
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": length}));
        let images = self.gltf["images"].as_array_mut().expect("generated images");
        let image = images.len();
        images.push(json!({"bufferView": view, "mimeType": "image/png", "name": name}));
        if self.gltf.get("samplers").is_none() {
            self.gltf["samplers"] = json!([]);
        }
        let samplers = self.gltf["samplers"].as_array_mut().expect("generated samplers");
        let sampler = samplers.len();
        samplers.push(glb_material::sampler(wrap_t));
        let textures = self.gltf["textures"].as_array_mut().expect("generated textures");
        let texture = textures.len();
        textures.push(json!({"source": image, "sampler": sampler}));
        texture
    }

    pub(crate) fn pack(self) -> Vec<u8> {
        pack_glb(self.gltf, self.bin)
    }

    pub(crate) fn pack_display(&self, scene: &DisplayScene) -> Vec<u8> {
        let mut gltf = self.gltf.clone();
        let mut bin = self.bin.clone();
        let nodes = gltf["nodes"].as_array_mut().expect("generated nodes");
        let camera_index = nodes.len();
        nodes.push(json!({
            "name": CAMERA_NAME,
            "camera": 0,
            "translation": scene.camera.eye_m,
            "rotation": scene.camera_rotation_xyzw,
        }));
        gltf["scenes"][0]["nodes"]
            .as_array_mut()
            .expect("generated scene")
            .push(json!(camera_index));
        gltf["cameras"] = json!([{
            "name": CAMERA_NAME,
            "type": "perspective",
            "perspective": {
                "yfov": VERTICAL_FOV,
                "znear": NEAR_METERS,
                "zfar": FAR_METERS,
            },
        }]);
        gltf["scenes"][0]["name"] = json!("ReachinStaticDisplayScene");

        let time = push_display_accessor(&mut gltf, &mut bin, &[0.0, POSE_HOLD_SECONDS], "SCALAR");
        gltf["accessors"][time]["min"] = json!([0.0]);
        gltf["accessors"][time]["max"] = json!([POSE_HOLD_SECONDS]);
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for (node, joint) in scene.joints.iter().enumerate() {
            let translation = joint.translation_m.repeat(2);
            let rotation = joint.rotation_xyzw.repeat(2);
            for (path, values, kind) in [
                ("translation", translation, "VEC3"),
                ("rotation", rotation, "VEC4"),
            ] {
                let output = push_display_accessor(&mut gltf, &mut bin, &values, kind);
                channels.push(json!({
                    "sampler": samplers.len(),
                    "target": {"node": node, "path": path},
                }));
                samplers.push(json!({"input": time, "output": output, "interpolation": "STEP"}));
            }
        }
        gltf["animations"] = json!([{
            "name": POSE_ACTION,
            "samplers": samplers,
            "channels": channels,
        }]);
        gltf["buffers"][0]["byteLength"] = json!(bin.len());
        pack_glb(gltf, bin)
    }
}

fn push_display_accessor(
    gltf: &mut serde_json::Value,
    bin: &mut Vec<u8>,
    values: &[f32],
    kind: &str,
) -> usize {
    let data: Vec<u8> = values.iter().flat_map(|value| value.to_le_bytes()).collect();
    let (offset, byte_length) = push_bytes(bin, &data);
    let views = gltf["bufferViews"]
        .as_array_mut()
        .expect("generated buffer views");
    let view = views.len();
    views.push(json!({
        "buffer": 0,
        "byteOffset": offset,
        "byteLength": byte_length,
    }));
    let accessors = gltf["accessors"].as_array_mut().expect("generated accessors");
    let accessor = accessors.len();
    accessors.push(json!({
        "bufferView": view,
        "componentType": 5126,
        "count": 2,
        "type": kind,
    }));
    accessor
}
