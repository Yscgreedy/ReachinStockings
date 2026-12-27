//! Versioned multi-item cross-host manifest, ownership, and transactional edit
//! contract (v1, #221).
//!
//! This module does not modify legacy single-item `StaticAssets` or ABI 1.0
//! structs. It never claims to solve layered multi-item collision or shared
//! crotch multi-layer overlap.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{DMat4, DVec3};
use reachin_body::BodySource;
use reachin_core::leg_override::LegSide;
use reachin_core::{BodyInputUnits, CutType, Recipe};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::static_assets::{StaticAssets, StaticBody, compile_single_leg, generate_static_assets};

pub const MULTI_ITEM_CONTRACT_VERSION: u32 = 1;

pub const MULTI_ITEM_CAP_BUNDLED: u32 = 1 << 0;
pub const MULTI_ITEM_CAP_EXPLICIT_BODY: u32 = 1 << 1;
pub const MULTI_ITEM_CAP_SINGLE_LEG: u32 = 1 << 2;
pub const MULTI_ITEM_CAP_MANIFEST_V1: u32 = 1 << 3;
pub const MULTI_ITEM_CAP_TRANSACTIONAL_EDIT: u32 = 1 << 4;

pub const ALL_MULTI_ITEM_CAPABILITIES: u32 = MULTI_ITEM_CAP_BUNDLED
    | MULTI_ITEM_CAP_EXPLICIT_BODY
    | MULTI_ITEM_CAP_SINGLE_LEG
    | MULTI_ITEM_CAP_MANIFEST_V1
    | MULTI_ITEM_CAP_TRANSACTIONAL_EDIT;

fn valid_id(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_bytes(&Sha256::digest(bytes))
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn crc32_u32_le(indices: &[u32]) -> String {
    let mut hasher = crc32fast::Hasher::new();
    for &idx in indices {
        hasher.update(&idx.to_le_bytes());
    }
    format!("{:08x}", hasher.finalize())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiItemErrorKind {
    UnsupportedVersion,
    InvalidItemId,
    InvalidLayerOrder,
    InvalidTransform,
    InvalidBodyBinding,
    InvalidSide,
    SharedCrotchAmbiguity,
    LayeredCollisionUnsolved,
    MissingRequiredTexture,
    InvalidRequest,
    GenerationFailed,
}

#[derive(Debug, Clone)]
pub struct MultiItemError {
    pub kind: MultiItemErrorKind,
    pub message: String,
}

impl MultiItemError {
    fn new(kind: MultiItemErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for MultiItemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for MultiItemError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemSide {
    Left,
    Right,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateAxisUp {
    YUp,
    ZUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateHandedness {
    RightHanded,
    LeftHanded,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceTransformContract {
    pub source_units: BodyInputUnits,
    pub source_up: CoordinateAxisUp,
    pub source_handedness: CoordinateHandedness,
    pub canonical_from_source: [f64; 16],
    pub host_units: BodyInputUnits,
    pub host_up: CoordinateAxisUp,
    pub host_handedness: CoordinateHandedness,
    pub host_from_canonical: [f64; 16],
}

impl SpaceTransformContract {
    pub fn canonical_identity() -> Self {
        let id = DMat4::IDENTITY.to_cols_array();
        Self {
            source_units: BodyInputUnits::M,
            source_up: CoordinateAxisUp::YUp,
            source_handedness: CoordinateHandedness::RightHanded,
            canonical_from_source: id,
            host_units: BodyInputUnits::M,
            host_up: CoordinateAxisUp::YUp,
            host_handedness: CoordinateHandedness::RightHanded,
            host_from_canonical: id,
        }
    }

    pub fn validate(&self) -> Result<(), MultiItemError> {
        const TOL: f64 = 1e-6;
        let axis = |up| match up {
            CoordinateAxisUp::YUp => DVec3::Y,
            CoordinateAxisUp::ZUp => DVec3::Z,
        };
        let check_mat = |m: &[f64; 16],
                         label: &str,
                         scale: f64,
                         from_up: CoordinateAxisUp,
                         to_up: CoordinateAxisUp,
                         reflects: bool|
         -> Result<(), MultiItemError> {
            let invalid = |reason: &str| {
                MultiItemError::new(
                    MultiItemErrorKind::InvalidTransform,
                    format!("{label}: {reason}"),
                )
            };
            if m.iter().any(|v| !v.is_finite()) {
                return Err(invalid("non-finite entries"));
            }
            if [m[3], m[7], m[11], m[15]] != [0.0, 0.0, 0.0, 1.0] {
                return Err(invalid("matrix must be affine (last row 0,0,0,1)"));
            }
            let transform = DMat4::from_cols_array(m);
            let x = transform.x_axis.truncate() / scale;
            let y = transform.y_axis.truncate() / scale;
            let z = transform.z_axis.truncate() / scale;
            if [x, y, z].iter().any(|v| !v.is_finite())
                || [x, y, z]
                    .iter()
                    .any(|v| (v.length_squared() - 1.0).abs() > TOL)
                || [x.dot(y), x.dot(z), y.dot(z)].iter().any(|d| d.abs() > TOL)
            {
                return Err(invalid(
                    "linear part must be orthogonal at the declared unit scale",
                ));
            }
            let det = x.dot(y.cross(z));
            if (det < 0.0) != reflects {
                return Err(invalid("orientation conflicts with declared handedness"));
            }
            let mapped_up = transform.transform_vector3(axis(from_up)) / scale;
            if (mapped_up - axis(to_up)).length() > TOL {
                return Err(invalid(
                    "positive up direction conflicts with declared axes",
                ));
            }
            Ok(())
        };
        check_mat(
            &self.canonical_from_source,
            "canonical_from_source",
            f64::from(self.source_units.meters_per_unit()),
            self.source_up,
            CoordinateAxisUp::YUp,
            self.source_handedness == CoordinateHandedness::LeftHanded,
        )?;
        check_mat(
            &self.host_from_canonical,
            "host_from_canonical",
            1.0 / f64::from(self.host_units.meters_per_unit()),
            CoordinateAxisUp::YUp,
            self.host_up,
            self.host_handedness == CoordinateHandedness::LeftHanded,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequiredTextureKind {
    BaseColor,
    Normal,
    Orm,
    DenierStretchAlpha,
    MicroDetailNormal,
    BodyOcclusionMask,
    OpticsV1,
    MicroKnitAxis,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnitCoordinateSpec {
    pub chart_id: String,
    pub periodic_u: bool,
    pub seam_phase: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MultiItemLayeringMode {
    #[default]
    DisjointOrSingle,
    /// Explicit caller acknowledgment that overlapping visible non-crotch leg
    /// items are emitted independently WITHOUT solving layered collision.
    IndependentUnresolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultiItemSpecV1 {
    pub item_id: String,
    pub design_id: String,
    pub side: ItemSide,
    pub visible: bool,
    pub recipe: Recipe,
    #[serde(default)]
    pub required_textures: Vec<RequiredTextureKind>,
    #[serde(default)]
    pub knit_coordinates: Option<KnitCoordinateSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultiItemRequestV1 {
    pub contract_version: u32,
    #[serde(default)]
    pub layering_mode: MultiItemLayeringMode,
    pub space_transform: SpaceTransformContract,
    pub items: Vec<MultiItemSpecV1>,
    pub inner_to_outer: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum MultiItemEditV1 {
    SetVisible {
        item_id: String,
        visible: bool,
    },
    Reorder {
        inner_to_outer: Vec<String>,
    },
    Remove {
        item_id: String,
    },
    Duplicate {
        source_item_id: String,
        new_item_id: String,
        #[serde(default)]
        side: Option<ItemSide>,
    },
    Add {
        item: MultiItemSpecV1,
    },
    RegenerateItem {
        item_id: String,
        item: MultiItemSpecV1,
    },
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
            fn visit_str<E: Error>(self, v: &str) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::String(v.into())))
            }
            fn visit_bool<E: Error>(self, v: bool) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Bool(v)))
            }
            fn visit_unit<E: Error>(self) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Null))
            }
            fn visit_u64<E: Error>(self, v: u64) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Number(v.into())))
            }
            fn visit_i64<E: Error>(self, v: i64) -> Result<StrictJson, E> {
                Ok(StrictJson(Value::Number(v.into())))
            }
            fn visit_f64<E: Error>(self, v: f64) -> Result<StrictJson, E> {
                let n = serde_json::Number::from_f64(v)
                    .ok_or_else(|| E::custom("non-finite number in JSON"))?;
                Ok(StrictJson(Value::Number(n)))
            }
        }
        input.deserialize_any(Reader)
    }
}

fn validate_item_wire_shape(value: &Value) -> Result<(), MultiItemError> {
    if !value.is_object()
        || !value.get("recipe").is_some_and(Value::is_object)
        || value
            .get("knit_coordinates")
            .is_some_and(|coordinates| !coordinates.is_null() && !coordinates.is_object())
    {
        return Err(MultiItemError::new(
            MultiItemErrorKind::InvalidRequest,
            "item, recipe and non-null knit_coordinates must be JSON objects",
        ));
    }
    Ok(())
}

pub fn parse_strict_request_json(json: &str) -> Result<MultiItemRequestV1, MultiItemError> {
    let StrictJson(val) = serde_json::from_str::<StrictJson>(json)
        .map_err(|e| MultiItemError::new(MultiItemErrorKind::InvalidRequest, e.to_string()))?;
    if !val.is_object() {
        return Err(MultiItemError::new(
            MultiItemErrorKind::InvalidRequest,
            "multi-item request must be a JSON object",
        ));
    }
    if !val.get("space_transform").is_some_and(Value::is_object) {
        return Err(MultiItemError::new(
            MultiItemErrorKind::InvalidRequest,
            "space_transform must be a JSON object",
        ));
    }
    if let Some(items) = val.get("items").and_then(Value::as_array) {
        for item in items {
            validate_item_wire_shape(item)?;
        }
    }
    let req: MultiItemRequestV1 = serde_json::from_value(val)
        .map_err(|e| MultiItemError::new(MultiItemErrorKind::InvalidRequest, e.to_string()))?;
    Ok(req)
}

pub fn parse_strict_edit_json(json: &str) -> Result<MultiItemEditV1, MultiItemError> {
    let StrictJson(val) = serde_json::from_str::<StrictJson>(json)
        .map_err(|e| MultiItemError::new(MultiItemErrorKind::InvalidRequest, e.to_string()))?;
    if !val.is_object() {
        return Err(MultiItemError::new(
            MultiItemErrorKind::InvalidRequest,
            "multi-item edit must be a JSON object",
        ));
    }
    if let Some(item) = val.get("item") {
        validate_item_wire_shape(item)?;
    }
    let edit: MultiItemEditV1 = serde_json::from_value(val)
        .map_err(|e| MultiItemError::new(MultiItemErrorKind::InvalidRequest, e.to_string()))?;
    Ok(edit)
}

pub fn cut_covers_shared_crotch(recipe: &Recipe) -> bool {
    recipe.silhouette.cut_type == CutType::Pantyhose
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiItemCapabilitiesV1 {
    pub supported: Vec<String>,
    pub unsupported: Vec<String>,
    pub degradations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialSlotDigestV1 {
    pub slot_id: String,
    pub base_color: [f32; 3],
    pub denier: f32,
    pub openpbr_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshLodDigestV1 {
    pub lod: u32,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub index_crc32: String,
    pub positions_sha256: String,
    pub indices_sha256: String,
    pub vertex_attributes_sha256: String,
    pub has_tangents: bool,
    pub topology_matches: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextureDigestV1 {
    pub kind: RequiredTextureKind,
    pub width: u32,
    pub height: u32,
    pub channels: u32,
    pub color_space: String,
    pub sha256: String,
}

/// Hashes the little-endian words returned by the ABI displacement accessor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplacementDigestV1 {
    pub width: u32,
    pub height: u32,
    pub sha256_u16_le: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnitCoordinateManifestV1 {
    pub status: String,
    pub chart_id: Option<String>,
    pub periodic_u: Option<bool>,
    pub seam_phase: Option<f64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiItemManifestEntryV1 {
    pub item_id: String,
    pub design_id: String,
    pub side: ItemSide,
    pub layer_order: usize,
    pub visible: bool,
    pub ownership_namespace: String,
    pub material_slot: MaterialSlotDigestV1,
    pub meshes: Vec<MeshLodDigestV1>,
    pub textures: Vec<TextureDigestV1>,
    pub displacement: DisplacementDigestV1,
    pub knit_coordinates: KnitCoordinateManifestV1,
    /// Digest of the published canonical mesh, image and material data. It
    /// excludes item identity, visibility and ordering, and is not a host
    /// scene or solver cache key.
    pub item_digest_sha256: String,
    pub degradations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiItemManifestV1 {
    pub contract_version: u32,
    pub capabilities: MultiItemCapabilitiesV1,
    pub space_transform: SpaceTransformContract,
    pub inner_to_outer: Vec<String>,
    pub items: Vec<MultiItemManifestEntryV1>,
}

pub struct OwnedMultiItem {
    pub spec: MultiItemSpecV1,
    pub assets: Arc<StaticAssets>,
    pub entry: MultiItemManifestEntryV1,
}

pub struct MultiItemBundle {
    pub request: MultiItemRequestV1,
    pub items: BTreeMap<String, OwnedMultiItem>,
    pub manifest: MultiItemManifestV1,
    body_binding: BodyBinding,
}

/// StaticBody::Bundled is a selector; each bundled item's recipe still names
/// its mannequin. For explicit meshes, pin the exact ordered caller data.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BodyBinding {
    Bundled,
    ExplicitMesh([u8; 32]),
}

impl BodyBinding {
    fn from_body(body: &StaticBody<'_>) -> Result<Self, MultiItemError> {
        match body {
            StaticBody::Bundled => Ok(Self::Bundled),
            StaticBody::Mesh { positions, indices } => {
                if positions.is_empty()
                    || indices.is_empty()
                    || !indices.len().is_multiple_of(3)
                    || positions.iter().flatten().any(|x| !x.is_finite())
                    || indices.iter().any(|&i| i as usize >= positions.len())
                {
                    return Err(MultiItemError::new(
                        MultiItemErrorKind::InvalidBodyBinding,
                        "explicit body requires finite positions and a valid non-empty triangle list",
                    ));
                }
                let mut hash = Sha256::new();
                hash.update(b"reachin:multi_item_body:v1\0");
                hash.update((positions.len() as u64).to_le_bytes());
                for &p in positions.iter().flatten() {
                    hash.update(p.to_le_bytes());
                }
                hash.update((indices.len() as u64).to_le_bytes());
                for &i in *indices {
                    hash.update(i.to_le_bytes());
                }
                Ok(Self::ExplicitMesh(hash.finalize().into()))
            }
        }
    }
}

impl MultiItemRequestV1 {
    pub fn validate(&self, body: &StaticBody<'_>) -> Result<Vec<String>, MultiItemError> {
        if self.contract_version != MULTI_ITEM_CONTRACT_VERSION {
            return Err(MultiItemError::new(
                MultiItemErrorKind::UnsupportedVersion,
                format!(
                    "unsupported multi-item contract_version {}; expected {MULTI_ITEM_CONTRACT_VERSION}",
                    self.contract_version
                ),
            ));
        }
        self.space_transform.validate()?;

        let mut seen_ids = BTreeSet::new();
        let mut by_id: BTreeMap<&str, &MultiItemSpecV1> = BTreeMap::new();
        for (i, item) in self.items.iter().enumerate() {
            if !valid_id(&item.item_id) {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::InvalidItemId,
                    format!("items[{i}]: invalid item_id {:?}", item.item_id),
                ));
            }
            if !valid_id(&item.design_id) {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::InvalidItemId,
                    format!("items[{i}]: invalid design_id {:?}", item.design_id),
                ));
            }
            if !seen_ids.insert(item.item_id.as_str()) {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::InvalidItemId,
                    format!("duplicate item_id {:?}", item.item_id),
                ));
            }
            if let Some(kc) = &item.knit_coordinates
                && (!valid_id(&kc.chart_id) || !kc.seam_phase.is_finite())
            {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::InvalidRequest,
                    format!("item {:?}: invalid knit_coordinates", item.item_id),
                ));
            }
            if item.required_textures.contains(&RequiredTextureKind::OpticsV1)
                && !item.recipe.export.optics_v1
            {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::MissingRequiredTexture,
                    format!(
                        "item {:?} requires optics_v1 texture but recipe.export.optics_v1 is false",
                        item.item_id
                    ),
                ));
            }
            if item.side != ItemSide::Both {
                if cut_covers_shared_crotch(&item.recipe) {
                    return Err(MultiItemError::new(
                        MultiItemErrorKind::SharedCrotchAmbiguity,
                        format!(
                            "item {:?} declares single-leg side {:?} on shared-crotch cut {:?}",
                            item.item_id, item.side, item.recipe.silhouette.cut_type
                        ),
                    ));
                }
                if matches!(body, StaticBody::Mesh { .. }) {
                    return Err(MultiItemError::new(
                        MultiItemErrorKind::InvalidSide,
                        format!(
                            "item {:?} single-leg side {:?} is not supported on unannotated external StaticBody::Mesh",
                            item.item_id, item.side
                        ),
                    ));
                }
                if BodySource::from_recipe(&item.recipe)
                    .map_or(true, |src| src.is_external())
                {
                    return Err(MultiItemError::new(
                        MultiItemErrorKind::InvalidSide,
                        format!(
                            "item {:?} single-leg side {:?} requires a bundled neutral reference mannequin",
                            item.item_id, item.side
                        ),
                    ));
                }
            }
            by_id.insert(item.item_id.as_str(), item);
        }

        // inner_to_outer must be an exact permutation of items[*].item_id.
        let mut order_seen = BTreeSet::new();
        for id in &self.inner_to_outer {
            if !seen_ids.contains(id.as_str()) {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::InvalidLayerOrder,
                    format!("inner_to_outer references unknown item_id {id:?}"),
                ));
            }
            if !order_seen.insert(id.as_str()) {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::InvalidLayerOrder,
                    format!("inner_to_outer duplicates item_id {id:?}"),
                ));
            }
        }
        if order_seen.len() != seen_ids.len() {
            return Err(MultiItemError::new(
                MultiItemErrorKind::InvalidLayerOrder,
                "inner_to_outer does not contain every declared item_id",
            ));
        }

        // Check visible overlap / shared-crotch ambiguity.
        let mut visible_both = Vec::new();
        let mut visible_left = Vec::new();
        let mut visible_right = Vec::new();
        let mut visible_crotch = Vec::new();
        for id in &self.inner_to_outer {
            let item = by_id[id.as_str()];
            if !item.visible {
                continue;
            }
            if cut_covers_shared_crotch(&item.recipe) {
                visible_crotch.push(id.as_str());
            }
            match item.side {
                ItemSide::Both => visible_both.push(id.as_str()),
                ItemSide::Left => visible_left.push(id.as_str()),
                ItemSide::Right => visible_right.push(id.as_str()),
            }
        }
        if visible_crotch.len() > 1 || (visible_both.len() > 1 && !visible_crotch.is_empty()) {
            return Err(MultiItemError::new(
                MultiItemErrorKind::SharedCrotchAmbiguity,
                format!(
                    "multiple visible items compete for shared crotch domain ({visible_crotch:?})"
                ),
            ));
        }
        let mut degradations = Vec::new();
        let left_overlap = visible_left.len() + visible_both.len();
        let right_overlap = visible_right.len() + visible_both.len();
        if left_overlap > 1 || right_overlap > 1 {
            if self.layering_mode != MultiItemLayeringMode::IndependentUnresolved {
                return Err(MultiItemError::new(
                    MultiItemErrorKind::LayeredCollisionUnsolved,
                    "multiple visible items share a leg without explicit independent_unresolved acknowledgment",
                ));
            }
            degradations.push(
                "unsolved_same_side_overlap: layered collision and interpenetration are not solved"
                    .to_owned(),
            );
        }

        Ok(degradations)
    }
}

fn compile_item(
    spec: &MultiItemSpecV1,
    body: &StaticBody<'_>,
    space: &SpaceTransformContract,
) -> Result<Arc<StaticAssets>, MultiItemError> {
    let assets = match spec.side {
        ItemSide::Both => {
            let body_ref = match body {
                StaticBody::Bundled => StaticBody::Bundled,
                StaticBody::Mesh { positions, indices } => StaticBody::Mesh { positions, indices },
            };
            generate_static_assets(&spec.recipe, body_ref)
                .map_err(|e| MultiItemError::new(MultiItemErrorKind::GenerationFailed, e))?
        }
        ItemSide::Left | ItemSide::Right => {
            let leg_side = if spec.side == ItemSide::Left {
                LegSide::Left
            } else {
                LegSide::Right
            };
            let (assets, _, _, _) = compile_single_leg(&spec.recipe, leg_side, None, false)
                .map_err(|e| MultiItemError::new(MultiItemErrorKind::GenerationFailed, e))?;
            assets
        }
    };

    if matches!(body, StaticBody::Mesh { .. }) {
        let alignment = assets.alignment.ok_or_else(|| {
            MultiItemError::new(
                MultiItemErrorKind::InvalidBodyBinding,
                "explicit body generation returned no source alignment",
            )
        })?;
        let applied = alignment
            .normalization
            .canonical_from_positions()
            .to_cols_array();
        // The normalization is evaluated in f32 by the original body importer;
        // this compares its receipt with the declared, f64 interchange map.
        let linear_tol = 1e-6 * f64::from(space.source_units.meters_per_unit());
        if applied
            .into_iter()
            .zip(space.canonical_from_source)
            .enumerate()
            .any(|(i, (a, b))| {
                let tol = if i < 12 { linear_tol } else { 1e-6 };
                !a.is_finite() || (a - b).abs() > tol
            })
        {
            return Err(MultiItemError::new(
                MultiItemErrorKind::InvalidTransform,
                format!(
                    "item {:?}: canonical_from_source differs from imported body alignment",
                    spec.item_id
                ),
            ));
        }
    }

    // Verify all declared required textures are present and non-empty.
    for req_tex in &spec.required_textures {
        let present = match req_tex {
            RequiredTextureKind::BaseColor => !assets.textures.base_color.pixels.is_empty(),
            RequiredTextureKind::Normal => !assets.textures.normal.pixels.is_empty(),
            RequiredTextureKind::Orm => !assets.textures.orm.pixels.is_empty(),
            RequiredTextureKind::DenierStretchAlpha => {
                !assets.textures.denier_stretch_alpha.pixels.is_empty()
            }
            RequiredTextureKind::MicroDetailNormal => {
                !assets.textures.micro_detail_normal.pixels.is_empty()
            }
            RequiredTextureKind::BodyOcclusionMask => {
                !assets.textures.body_occlusion_mask.pixels.is_empty()
            }
            RequiredTextureKind::OpticsV1 => assets
                .optical_footprint
                .as_ref()
                .is_some_and(|o| !o.pixels_rgb.is_empty()),
            RequiredTextureKind::MicroKnitAxis => assets
                .textures
                .micro_knit_axis
                .as_ref()
                .is_some_and(|m| !m.pixels.is_empty()),
        };
        if !present {
            return Err(MultiItemError::new(
                MultiItemErrorKind::MissingRequiredTexture,
                format!(
                    "item {:?} is missing required texture {req_tex:?}",
                    spec.item_id
                ),
            ));
        }
    }

    Ok(Arc::new(assets))
}

fn build_manifest_entry(
    spec: &MultiItemSpecV1,
    assets: &StaticAssets,
    layer_order: usize,
) -> Result<MultiItemManifestEntryV1, MultiItemError> {
    let pbr_json = serde_json::to_vec(&assets.pbr)
        .map_err(|e| MultiItemError::new(MultiItemErrorKind::GenerationFailed, e.to_string()))?;
    let material_slot = MaterialSlotDigestV1 {
        slot_id: format!("mat::{}", spec.item_id),
        base_color: assets.pbr.base_color,
        denier: assets.pbr.stocking_ext.denier,
        openpbr_sha256: sha256_hex(&pbr_json),
    };

    let meshes: Vec<MeshLodDigestV1> = assets
        .lods
        .iter()
        .enumerate()
        .map(|(i, lod)| {
            let m = lod.mesh();
            let mut pos_hasher = Sha256::new();
            for v in &m.vertices {
                for &f in &v.position {
                    pos_hasher.update(f.to_le_bytes());
                }
            }
            let mut index_hasher = Sha256::new();
            for &idx in &m.indices {
                index_hasher.update(idx.to_le_bytes());
            }
            let mut attributes = Sha256::new();
            for v in &m.vertices {
                for f in v
                    .normal
                    .into_iter()
                    .chain(v.tangent)
                    .chain(v.uv)
                    .chain([v.stretch, v.s_param])
                {
                    attributes.update(f.to_le_bytes());
                }
                for joint in v.joints {
                    attributes.update(joint.to_le_bytes());
                }
                for weight in v.weights {
                    attributes.update(weight.to_le_bytes());
                }
            }
            MeshLodDigestV1 {
                lod: i as u32,
                vertex_count: m.vertices.len(),
                triangle_count: m.tri_count(),
                index_crc32: crc32_u32_le(&m.indices),
                positions_sha256: hex_bytes(&pos_hasher.finalize()),
                indices_sha256: hex_bytes(&index_hasher.finalize()),
                vertex_attributes_sha256: hex_bytes(&attributes.finalize()),
                has_tangents: lod.has_tangents(),
                topology_matches: lod.topology.matches_style(),
            }
        })
        .collect();

    let t = &assets.textures;
    let mut textures = vec![
        TextureDigestV1 {
            kind: RequiredTextureKind::BaseColor,
            width: t.base_color.width,
            height: t.base_color.height,
            channels: 4,
            color_space: "srgb_rgb_linear_a".into(),
            sha256: sha256_hex(&t.base_color.pixels),
        },
        TextureDigestV1 {
            kind: RequiredTextureKind::Normal,
            width: t.normal.width,
            height: t.normal.height,
            channels: 4,
            color_space: "linear".into(),
            sha256: sha256_hex(&t.normal.pixels),
        },
        TextureDigestV1 {
            kind: RequiredTextureKind::Orm,
            width: t.orm.width,
            height: t.orm.height,
            channels: 4,
            color_space: "linear".into(),
            sha256: sha256_hex(&t.orm.pixels),
        },
        TextureDigestV1 {
            kind: RequiredTextureKind::DenierStretchAlpha,
            width: t.denier_stretch_alpha.width,
            height: t.denier_stretch_alpha.height,
            channels: 4,
            color_space: "linear".into(),
            sha256: sha256_hex(&t.denier_stretch_alpha.pixels),
        },
        TextureDigestV1 {
            kind: RequiredTextureKind::MicroDetailNormal,
            width: t.micro_detail_normal.width,
            height: t.micro_detail_normal.height,
            channels: 4,
            color_space: "linear".into(),
            sha256: sha256_hex(&t.micro_detail_normal.pixels),
        },
        TextureDigestV1 {
            kind: RequiredTextureKind::BodyOcclusionMask,
            width: t.body_occlusion_mask.width,
            height: t.body_occlusion_mask.height,
            channels: 4,
            color_space: "linear".into(),
            sha256: sha256_hex(&t.body_occlusion_mask.pixels),
        },
    ];
    if let Some(axis) = &t.micro_knit_axis {
        textures.push(TextureDigestV1 {
            kind: RequiredTextureKind::MicroKnitAxis,
            width: axis.width,
            height: axis.height,
            channels: 4,
            color_space: "linear".into(),
            sha256: sha256_hex(&axis.pixels),
        });
    }
    if let Some(opt) = &assets.optical_footprint {
        textures.push(TextureDigestV1 {
            kind: RequiredTextureKind::OpticsV1,
            width: opt.width,
            height: opt.height,
            channels: 3,
            color_space: "linear".into(),
            sha256: sha256_hex(&opt.pixels_rgb),
        });
    }

    let mut displacement_hasher = Sha256::new();
    for &sample in &t.displacement_u16 {
        displacement_hasher.update(sample.to_le_bytes());
    }
    let displacement = DisplacementDigestV1 {
        width: t.displacement_width,
        height: t.displacement_height,
        sha256_u16_le: hex_bytes(&displacement_hasher.finalize()),
    };

    let knit_coordinates = match &spec.knit_coordinates {
        Some(kc) => KnitCoordinateManifestV1 {
            status: "declared".into(),
            chart_id: Some(kc.chart_id.clone()),
            periodic_u: Some(kc.periodic_u),
            seam_phase: Some(kc.seam_phase),
            reason: None,
        },
        None => KnitCoordinateManifestV1 {
            status: "unavailable".into(),
            chart_id: None,
            periodic_u: None,
            seam_phase: None,
            reason: Some("no knit coordinate chart declared for item".into()),
        },
    };

    let mut degradations = Vec::new();
    for lod in &assets.lods {
        if !lod.has_tangents() {
            degradations.push("tangent_basis_omitted_degenerate_uv".to_owned());
            break;
        }
    }
    if assets.optical_footprint.is_none() {
        degradations.push("optics_v1_not_enabled".to_owned());
    }

    let digest_payload = serde_json::json!({
        "side": spec.side,
        "material_slot": {
            "base_color": material_slot.base_color,
            "denier": material_slot.denier,
            "openpbr_sha256": material_slot.openpbr_sha256,
        },
        "meshes": meshes,
        "textures": textures,
        "displacement": displacement,
        "knit_coordinates": knit_coordinates,
    });
    let digest_bytes = serde_json::to_vec(&digest_payload)
        .map_err(|e| MultiItemError::new(MultiItemErrorKind::GenerationFailed, e.to_string()))?;

    Ok(MultiItemManifestEntryV1 {
        item_id: spec.item_id.clone(),
        design_id: spec.design_id.clone(),
        side: spec.side,
        layer_order,
        visible: spec.visible,
        ownership_namespace: format!("item::{}", spec.item_id),
        material_slot,
        meshes,
        textures,
        displacement,
        knit_coordinates,
        item_digest_sha256: sha256_hex(&digest_bytes),
        degradations,
    })
}

fn assemble_manifest(
    request: &MultiItemRequestV1,
    items: &BTreeMap<String, OwnedMultiItem>,
    global_degradations: Vec<String>,
) -> MultiItemManifestV1 {
    let entries: Vec<MultiItemManifestEntryV1> = request
        .inner_to_outer
        .iter()
        .enumerate()
        .map(|(order, id)| {
            let mut e = items[id].entry.clone();
            e.layer_order = order;
            e.visible = items[id].spec.visible;
            e
        })
        .collect();
    MultiItemManifestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        capabilities: MultiItemCapabilitiesV1 {
            supported: vec![
                "bundled_body".into(),
                "explicit_body_bilateral".into(),
                "single_leg_bundled".into(),
                "manifest_v1".into(),
                "transactional_edit".into(),
                "independent_item_ownership".into(),
            ],
            unsupported: vec![
                "multi_item_layered_collision_solver".into(),
                "shared_crotch_multi_layer_resolution".into(),
                "host_visual_parity".into(),
            ],
            degradations: global_degradations,
        },
        space_transform: request.space_transform,
        inner_to_outer: request.inner_to_outer.clone(),
        items: entries,
    }
}

impl MultiItemBundle {
    pub fn generate(
        request: MultiItemRequestV1,
        body: StaticBody<'_>,
    ) -> Result<Self, MultiItemError> {
        let degradations = request.validate(&body)?;
        let body_binding = BodyBinding::from_body(&body)?;
        let mut items = BTreeMap::new();
        let order_map: BTreeMap<&str, usize> = request
            .inner_to_outer
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        for spec in &request.items {
            let assets = compile_item(spec, &body, &request.space_transform)?;
            let entry = build_manifest_entry(spec, &assets, order_map[spec.item_id.as_str()])?;
            items.insert(
                spec.item_id.clone(),
                OwnedMultiItem {
                    spec: spec.clone(),
                    assets,
                    entry,
                },
            );
        }
        let manifest = assemble_manifest(&request, &items, degradations);
        Ok(Self {
            request,
            items,
            manifest,
            body_binding,
        })
    }

    /// Transactional edit: validates the full resulting state BEFORE compiling
    /// any new item. Reuses `Arc<StaticAssets>` for untouched items and leaves
    /// `&self` untouched on any error.
    pub fn apply_edit(
        &self,
        edit: &MultiItemEditV1,
        body: StaticBody<'_>,
    ) -> Result<Self, MultiItemError> {
        let body_binding = BodyBinding::from_body(&body)?;
        if body_binding != self.body_binding {
            return Err(MultiItemError::new(
                MultiItemErrorKind::InvalidBodyBinding,
                "edit body differs from the original bundle; generate a new bundle to change bodies",
            ));
        }
        let mut next_req = self.request.clone();
        let mut recompile_ids = BTreeSet::new();
        let mut dup_source: Option<(String, String)> = None;

        match edit {
            MultiItemEditV1::SetVisible { item_id, visible } => {
                let item = next_req
                    .items
                    .iter_mut()
                    .find(|i| i.item_id == *item_id)
                    .ok_or_else(|| {
                        MultiItemError::new(
                            MultiItemErrorKind::InvalidItemId,
                            format!("unknown item_id {item_id:?}"),
                        )
                    })?;
                item.visible = *visible;
            }
            MultiItemEditV1::Reorder { inner_to_outer } => {
                next_req.inner_to_outer = inner_to_outer.clone();
            }
            MultiItemEditV1::Remove { item_id } => {
                let before = next_req.items.len();
                next_req.items.retain(|i| i.item_id != *item_id);
                if next_req.items.len() == before {
                    return Err(MultiItemError::new(
                        MultiItemErrorKind::InvalidItemId,
                        format!("unknown item_id {item_id:?}"),
                    ));
                }
                next_req.inner_to_outer.retain(|id| id != item_id);
            }
            MultiItemEditV1::Duplicate {
                source_item_id,
                new_item_id,
                side,
            } => {
                let src = next_req
                    .items
                    .iter()
                    .find(|i| i.item_id == *source_item_id)
                    .cloned()
                    .ok_or_else(|| {
                        MultiItemError::new(
                            MultiItemErrorKind::InvalidItemId,
                            format!("unknown source_item_id {source_item_id:?}"),
                        )
                    })?;
                let mut cloned = src.clone();
                cloned.item_id = new_item_id.clone();
                if let Some(new_side) = side {
                    cloned.side = *new_side;
                }
                if cloned.side != src.side {
                    recompile_ids.insert(new_item_id.clone());
                } else {
                    dup_source = Some((source_item_id.clone(), new_item_id.clone()));
                }
                next_req.items.push(cloned);
                next_req.inner_to_outer.push(new_item_id.clone());
            }
            MultiItemEditV1::Add { item } => {
                recompile_ids.insert(item.item_id.clone());
                next_req.inner_to_outer.push(item.item_id.clone());
                next_req.items.push(item.clone());
            }
            MultiItemEditV1::RegenerateItem { item_id, item } => {
                if item.item_id != *item_id {
                    return Err(MultiItemError::new(
                        MultiItemErrorKind::InvalidItemId,
                        "RegenerateItem item.item_id must match target item_id",
                    ));
                }
                let slot = next_req
                    .items
                    .iter_mut()
                    .find(|i| i.item_id == *item_id)
                    .ok_or_else(|| {
                        MultiItemError::new(
                            MultiItemErrorKind::InvalidItemId,
                            format!("unknown item_id {item_id:?}"),
                        )
                    })?;
                *slot = item.clone();
                recompile_ids.insert(item_id.clone());
            }
        }

        let degradations = next_req.validate(&body)?;
        let order_map: BTreeMap<&str, usize> = next_req
            .inner_to_outer
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        let mut next_items = BTreeMap::new();
        for spec in &next_req.items {
            let layer_order = order_map[spec.item_id.as_str()];
            let (assets, mut entry) = if recompile_ids.contains(&spec.item_id) {
                let assets = compile_item(spec, &body, &next_req.space_transform)?;
                let entry = build_manifest_entry(spec, &assets, layer_order)?;
                (assets, entry)
            } else if let Some((src_id, new_id)) = &dup_source
                && spec.item_id == *new_id
            {
                let source = &self.items[src_id];
                let mut entry = source.entry.clone();
                entry.item_id.clone_from(&spec.item_id);
                entry.ownership_namespace = format!("item::{}", spec.item_id);
                entry.material_slot.slot_id = format!("mat::{}", spec.item_id);
                (Arc::clone(&source.assets), entry)
            } else {
                let source = &self.items[&spec.item_id];
                (Arc::clone(&source.assets), source.entry.clone())
            };
            entry.layer_order = layer_order;
            entry.visible = spec.visible;
            next_items.insert(
                spec.item_id.clone(),
                OwnedMultiItem {
                    spec: spec.clone(),
                    assets,
                    entry,
                },
            );
        }
        let manifest = assemble_manifest(&next_req, &next_items, degradations);
        Ok(Self {
            request: next_req,
            items: next_items,
            manifest,
            body_binding,
        })
    }

    pub fn manifest_json_pretty(&self) -> Result<String, MultiItemError> {
        serde_json::to_string_pretty(&self.manifest)
            .map_err(|e| MultiItemError::new(MultiItemErrorKind::GenerationFailed, e.to_string()))
    }
}
