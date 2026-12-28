//! Standalone, opt-in PatternLayer V1 contract. This is a synthetic normalized
//! design plane, not a relaxed stitch chart or a shader/material implementation.
//! The existing Recipe/PatternType, baker and GPU remain the legacy path.
use crate::{PatternType, TextileParams, product::AssetRef, wardrobe::Scope};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, MapAccess, Visitor, value::{MapAccessDeserializer, StringDeserializer}},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt,
    marker::PhantomData,
};

pub mod preview;

pub const PATTERN_LAYER_VERSION: u32 = 1;
const MAX_LAYERS: usize = 256;
const MAX_ASSETS: usize = 256;
const MAX_ID_BYTES: usize = 128;
const MAX_OFFSET: f64 = 1024.0;
const MIN_SCALE: f64 = 1.0 / 1024.0;
const MAX_SCALE: f64 = 1024.0;
const MAX_ROTATION_DEG: f64 = 360.0;

// Never pass a numeric or externally-tagged variant to a scalar enum reader.
// This also protects nested reads through serde's buffered/value entry points.
fn deserialize_named<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let tag = String::deserialize(input)?;
    T::deserialize(StringDeserializer::<D::Error>::new(tag))
}
struct Named<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Named<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        deserialize_named(input).map(Self)
    }
}

// Keep the standalone scalar wire vocabulary identical to its serialized
// snake_case form, including direct reads of the public enums.
macro_rules! named_enum {
    ($name:ident { $($tag:literal => $variant:ident),+ $(,)? }) => {
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
                let tag = String::deserialize(input)?;
                match tag.as_str() {
                    $($tag => Ok(Self::$variant),)+
                    _ => Err(D::Error::unknown_variant(&tag, &[$($tag),+])),
                }
            }
        }
    };
}

/// Descriptors only. No PNG, SVG or repeat-cell decoding in this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    PngMask,
    SvgMask,
    RepeatUnit,
    SyntheticMask,
}
named_enum!(AssetKind {
    "png_mask" => PngMask, "svg_mask" => SvgMask,
    "repeat_unit" => RepeatUnit, "synthetic_mask" => SyntheticMask,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskEncoding {
    LinearGray,
    LinearAlpha,
    /// Unassociated RGB with sRGB primaries and the sRGB transfer function.
    SrgbLuminanceV1,
    /// Unassociated RGB with sRGB primaries and linear samples.
    LinearRgbLuminanceV1,
    LinearCoverage,
}
named_enum!(MaskEncoding {
    "linear_gray" => LinearGray, "linear_alpha" => LinearAlpha,
    "srgb_luminance_v1" => SrgbLuminanceV1,
    "linear_rgb_luminance_v1" => LinearRgbLuminanceV1,
    "linear_coverage" => LinearCoverage,
});

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskAsset {
    #[serde(deserialize_with = "deserialize_object")]
    pub key: AssetRef,
    pub kind: AssetKind,
    pub encoding: MaskEncoding,
    /// Declared immutable content identity. Bytes are not loaded/hashed here.
    pub content_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PatternSource {
    /// The existing stable seven-way ID. Only None is intrinsically empty;
    /// all other masks require an explicit caller sample even for built-ins.
    Builtin { pattern: PatternType },
    Asset { key: AssetRef },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Region {
    Full {},
    /// Closed bounds in the synthetic design plane, before source transform.
    Rect { min: [f64; 2], max: [f64; 2] },
}

// Read the tagged enums directly as named maps. Reading each value through
// MapAccess preserves duplicate-field detection before any JSON Value
// construction; no positional enum or numeric tag fallback is accepted.
fn read_once<'de, M, T>(
    map: &mut M, dest: &mut Option<T>, field: &'static str,
) -> Result<(), M::Error>
where
    M: MapAccess<'de>,
    T: Deserialize<'de>,
{
    if dest.is_some() {
        return Err(M::Error::duplicate_field(field));
    }
    *dest = Some(map.next_value()?);
    Ok(())
}

impl<'de> Deserialize<'de> for PatternSource {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct SourceVisitor;
        impl<'de> Visitor<'de> for SourceVisitor {
            type Value = PatternSource;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a named pattern source object with a string kind")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut kind: Option<String> = None;
                let mut pattern: Option<Named<PatternType>> = None;
                let mut key: Option<Object<AssetRef>> = None;
                while let Some(field) = map.next_key::<String>()? {
                    match field.as_str() {
                        "kind" => read_once(&mut map, &mut kind, "kind")?,
                        "pattern" => read_once(&mut map, &mut pattern, "pattern")?,
                        "key" => read_once(&mut map, &mut key, "key")?,
                        other => return Err(M::Error::unknown_field(other, &["kind", "pattern", "key"])),
                    }
                }
                match kind.as_deref().ok_or_else(|| M::Error::missing_field("kind"))? {
                    "builtin" if key.is_some() => Err(M::Error::unknown_field("key", &["kind", "pattern"])),
                    "asset" if pattern.is_some() => Err(M::Error::unknown_field("pattern", &["kind", "key"])),
                    "builtin" => Ok(PatternSource::Builtin {
                        pattern: pattern.ok_or_else(|| M::Error::missing_field("pattern"))?.0,
                    }),
                    "asset" => Ok(PatternSource::Asset {
                        key: key.ok_or_else(|| M::Error::missing_field("key"))?.0,
                    }),
                    other => Err(M::Error::unknown_variant(other, &["builtin", "asset"])),
                }
            }
        }
        input.deserialize_map(SourceVisitor)
    }
}

impl<'de> Deserialize<'de> for Region {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct RegionVisitor;
        impl<'de> Visitor<'de> for RegionVisitor {
            type Value = Region;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a named region object with a string kind")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut kind: Option<String> = None;
                let mut min: Option<[f64; 2]> = None;
                let mut max: Option<[f64; 2]> = None;
                while let Some(field) = map.next_key::<String>()? {
                    match field.as_str() {
                        "kind" => read_once(&mut map, &mut kind, "kind")?,
                        "min" => read_once(&mut map, &mut min, "min")?,
                        "max" => read_once(&mut map, &mut max, "max")?,
                        other => return Err(M::Error::unknown_field(other, &["kind", "min", "max"])),
                    }
                }
                match kind.as_deref().ok_or_else(|| M::Error::missing_field("kind"))? {
                    "full" if min.is_some() || max.is_some() =>
                        Err(M::Error::custom("full region must not declare min or max")),
                    "full" => Ok(Region::Full {}),
                    "rect" => Ok(Region::Rect {
                        min: min.ok_or_else(|| M::Error::missing_field("min"))?,
                        max: max.ok_or_else(|| M::Error::missing_field("max"))?,
                    }),
                    other => Err(M::Error::unknown_variant(other, &["full", "rect"])),
                }
            }
        }
        input.deserialize_map(RegionVisitor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressMode {
    OutsideZero,
    Repeat,
}
named_enum!(AddressMode { "outside_zero" => OutsideZero, "repeat" => Repeat });

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform2d {
    /// Source image centre is positioned at [0.5, 0.5] + offset.
    pub offset: [f64; 2],
    /// Positive scale in design-plane units per normalized source unit.
    pub scale: [f64; 2],
    /// Counterclockwise authored rotation. Sampling applies its inverse.
    pub rotation_deg: f64,
    /// Mirrors source coordinates around the source centre, after inverse rotation/scale.
    pub mirror_u: bool,
    pub mirror_v: bool,
    pub address: [AddressMode; 2],
}

impl Default for Transform2d {
    fn default() -> Self {
        Self {
            offset: [0.0; 2],
            scale: [1.0; 2],
            rotation_deg: 0.0,
            mirror_u: false,
            mirror_v: false,
            address: [AddressMode::OutsideZero; 2],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dye {
    pub color_linear_rgb: [f64; 3],
    pub weight: f64,
}

/// Requested craft, not changes to the actual fabric. In particular, this
/// enumeration carries no hole, density, yarn hand, thickness or stiffness model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftIntent {
    Print,
    Jacquard,
    Plating,
    Eyelet,
}
named_enum!(CraftIntent {
    "print" => Print, "jacquard" => Jacquard, "plating" => Plating, "eyelet" => Eyelet,
});

impl CraftIntent {
    fn index(self) -> usize {
        match self {
            Self::Print => 0,
            Self::Jacquard => 1,
            Self::Plating => 2,
            Self::Eyelet => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlapRule {
    /// Source-over each independent support channel, using its own opacity.
    Over,
    /// Replace a channel only where that channel's new support is strictly
    /// positive. A zero mask, zero dye, or zero craft request never clears
    /// previous data. Channels not requested are untouched.
    ReplaceSupported,
}
named_enum!(OverlapRule { "over" => Over, "replace_supported" => ReplaceSupported });

/// Public draft fields; only a checked PatternLayers document may be sampled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternLayer {
    pub id: String,
    #[serde(deserialize_with = "deserialize_named")]
    pub scope: Scope,
    pub enabled: bool,
    pub source: PatternSource,
    pub region: Region,
    #[serde(deserialize_with = "deserialize_object")]
    pub transform: Transform2d,
    pub mask_gain: f64,
    #[serde(deserialize_with = "deserialize_optional_object")]
    pub dye: Option<Dye>,
    pub craft: CraftIntent,
    pub craft_intensity: f64,
    pub overlap: OverlapRule,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    piece_id: String,
    #[serde(deserialize_with = "deserialize_named")]
    piece_scope: Scope,
    #[serde(deserialize_with = "deserialize_objects")]
    assets: Vec<MaskAsset>,
    // Array order is explicit back-to-front composition. Layer IDs are
    // unique across both sides within the piece, independent of order.
    #[serde(deserialize_with = "deserialize_objects")]
    layers: Vec<PatternLayer>,
}

/// Checked document with no writable access to its validated interior.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct PatternLayers(Document);

// An object-only wire boundary, including nested record/list/option fields.
// Passing the map through preserves Serde's duplicate/unknown field checks.
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }
            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        input.deserialize_map(ObjectVisitor(PhantomData))
    }
}
fn deserialize_object<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Object::<T>::deserialize(input).map(|o| o.0)
}
fn deserialize_optional_object<'de, D, T>(input: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<Object<T>>::deserialize(input).map(|option| option.map(|o| o.0))
}
fn deserialize_objects<'de, D, T>(input: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Vec::<Object<T>>::deserialize(input).map(|v| v.into_iter().map(|o| o.0).collect())
}
impl<'de> Deserialize<'de> for PatternLayers {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        Self::checked(deserialize_object(input)?).map_err(D::Error::custom)
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn valid_sha256(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn unit(x: f64) -> bool {
    x.is_finite() && (0.0..=1.0).contains(&x)
}

fn scope_within(piece: Scope, layer: Scope) -> bool {
    piece == Scope::Both || piece == layer
}

impl PatternSource {
    fn intrinsically_empty(&self) -> bool {
        matches!(self, Self::Builtin { pattern: PatternType::None })
    }
}

impl Region {
    fn valid(self) -> bool {
        match self {
            Self::Full {} => true,
            Self::Rect { min, max } => {
                (0..2).all(|i| unit(min[i]) && unit(max[i]) && min[i] < max[i])
            }
        }
    }
    fn contains(self, uv: [f64; 2]) -> bool {
        match self {
            Self::Full {} => true,
            Self::Rect { min, max } => (0..2).all(|i| uv[i] >= min[i] && uv[i] <= max[i]),
        }
    }
}

impl Transform2d {
    fn valid(self) -> bool {
        self.offset.iter().all(|x| x.is_finite() && x.abs() <= MAX_OFFSET)
            && self.scale.iter().all(|x| x.is_finite() && (MIN_SCALE..=MAX_SCALE).contains(x))
            && self.rotation_deg.is_finite()
            && self.rotation_deg.abs() <= MAX_ROTATION_DEG
    }

    fn source_uv(self, uv: [f64; 2]) -> Option<[f64; 2]> {
        let [x, y] = [
            uv[0] - 0.5 - self.offset[0],
            uv[1] - 0.5 - self.offset[1],
        ];
        // Exactly represent authored quadrant turns to avoid introducing
        // a spurious outside-zero seam from trig roundoff at cardinal angles.
        let (sin, cos) = match self.rotation_deg.rem_euclid(360.0) {
            a if a == 0.0 => (0.0, 1.0),
            a if a == 90.0 => (1.0, 0.0),
            a if a == 180.0 => (0.0, -1.0),
            a if a == 270.0 => (-1.0, 0.0),
            _ => self.rotation_deg.to_radians().sin_cos(),
        };
        let mut q = [
            (cos * x + sin * y) / self.scale[0],
            (-sin * x + cos * y) / self.scale[1],
        ];
        if self.mirror_u {
            q[0] = -q[0];
        }
        if self.mirror_v {
            q[1] = -q[1];
        }
        for (i, value) in q.iter_mut().enumerate() {
            *value += 0.5;
            match self.address[i] {
                AddressMode::OutsideZero if !unit(*value) => return None,
                AddressMode::OutsideZero => {}
                AddressMode::Repeat => {
                    let wrapped = (*value).rem_euclid(1.0);
                    *value = if wrapped == 0.0 || wrapped == 1.0 { 0.0 } else { wrapped };
                }
            }
        }
        Some(q)
    }
}

/// One declared synthetic design-plane query. Scope must be concrete Left or
/// Right, anatomically as in Wardrobe; this crate does not depend on body::LegSide.
#[derive(Clone, Debug, PartialEq)]
pub struct SamplePoint<'a> {
    pub piece_id: &'a str,
    pub side: Scope,
    pub design_uv: [f64; 2],
}

/// An explicit source-coordinate request. Includes identity/revision/content
/// to prevent supplying a stale value for a different piece/side/layer/source
/// or source-local coordinate. Repeated design points may legitimately map
/// to the same source coordinate.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MaskRequest {
    pub piece_id: String,
    pub layer_id: String,
    pub side: Scope,
    pub source: PatternSource,
    pub asset: Option<MaskAsset>,
    pub source_uv: [f64; 2],
}

/// Values supplied by a caller, not a bundled built-in algorithm or decoder.
/// Each active request must be satisfied exactly once.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskValue {
    pub request: MaskRequest,
    pub coverage: f64,
}

/// Independent requests only. This is neither optical opacity nor material
/// properties. Premultiplied dye can be applied by a downstream policy;
/// craft_intent is not physical geometry or a change to any shared material.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PatternSample {
    pub mask_coverage: f64,
    pub dye_coverage: f64,
    pub dye_premul_linear_rgb: [f64; 3],
    /// Ordered Print, Jacquard, Plating, Eyelet; requested support only.
    pub craft_intent: [f64; 4],
}

impl PatternSample {
    fn apply(&mut self, layer: &PatternLayer, sampled_mask: f64) {
        let mask = sampled_mask * layer.mask_gain;
        if mask == 0.0 {
            return;
        }
        let combine = |old: f64, support: f64| match layer.overlap {
            OverlapRule::Over => support + old * (1.0 - support),
            OverlapRule::ReplaceSupported => support,
        };
        self.mask_coverage = combine(self.mask_coverage, mask);
        if let Some(dye) = layer.dye {
            let alpha = mask * dye.weight;
            if alpha > 0.0 {
                let remain = match layer.overlap {
                    OverlapRule::Over => 1.0 - alpha,
                    OverlapRule::ReplaceSupported => 0.0,
                };
                self.dye_coverage = combine(self.dye_coverage, alpha);
                for (channel, color) in self.dye_premul_linear_rgb.iter_mut().zip(dye.color_linear_rgb) {
                    *channel = color * alpha + *channel * remain;
                }
            }
        }
        let craft = mask * layer.craft_intensity;
        if craft > 0.0 {
            let remain = match layer.overlap {
                OverlapRule::Over => 1.0 - craft,
                OverlapRule::ReplaceSupported => 0.0,
            };
            for intent in &mut self.craft_intent {
                *intent *= remain;
            }
            self.craft_intent[layer.craft.index()] += craft;
        }
    }
}

impl PatternLayers {
    pub fn try_new(
        piece_id: String,
        piece_scope: Scope,
        assets: Vec<MaskAsset>,
        layers: Vec<PatternLayer>,
    ) -> Result<Self, String> {
        Self::checked(Document {
            version: PATTERN_LAYER_VERSION,
            piece_id,
            piece_scope,
            assets,
            layers,
        })
    }

    fn checked(doc: Document) -> Result<Self, String> {
        if doc.version != PATTERN_LAYER_VERSION {
            return Err(format!("unsupported PatternLayer version {}", doc.version));
        }
        if !valid_id(&doc.piece_id) {
            return Err("invalid piece id".into());
        }
        if doc.assets.len() > MAX_ASSETS || doc.layers.len() > MAX_LAYERS {
            return Err("too many pattern assets or layers".into());
        }
        let mut assets = HashMap::new();
        for asset in &doc.assets {
            let encoding_ok = match asset.kind {
                AssetKind::PngMask => matches!(
                    asset.encoding, MaskEncoding::LinearGray | MaskEncoding::LinearAlpha
                        | MaskEncoding::SrgbLuminanceV1 | MaskEncoding::LinearRgbLuminanceV1
                ),
                AssetKind::SvgMask | AssetKind::RepeatUnit | AssetKind::SyntheticMask =>
                    asset.encoding == MaskEncoding::LinearCoverage,
            };
            if !valid_id(&asset.key.id)
                || asset.key.revision == 0
                || !valid_sha256(&asset.content_sha256)
                || !encoding_ok
                || assets.insert(asset.key.id.as_str(), asset).is_some()
            {
                return Err(format!("invalid or duplicate mask asset {:?}", asset.key.id));
            }
        }
        let mut ids = HashSet::new();
        for layer in &doc.layers {
            if !valid_id(&layer.id) || !ids.insert(layer.id.as_str()) {
                return Err(format!("invalid or duplicate layer id {:?}", layer.id));
            }
            if !scope_within(doc.piece_scope, layer.scope)
                || !layer.region.valid()
                || !layer.transform.valid()
            {
                return Err(format!("layer {:?}: invalid scope, region or 2D transform", layer.id));
            }
            if !unit(layer.mask_gain)
                || !unit(layer.craft_intensity)
                || layer.dye.is_some_and(|d| !unit(d.weight) || !d.color_linear_rgb.iter().copied().all(unit))
            {
                return Err(format!("layer {:?}: invalid independent mask/dye/craft value", layer.id));
            }
            if let PatternSource::Asset { key } = &layer.source {
                if !assets.get(key.id.as_str()).is_some_and(|a| a.key == *key) {
                    return Err(format!("layer {:?}: unresolved exact asset reference {key:?}", layer.id));
                }
            }
        }
        Ok(Self(doc))
    }

    pub fn piece_id(&self) -> &str { &self.0.piece_id }
    pub fn piece_scope(&self) -> Scope { self.0.piece_scope }
    pub fn layers(&self) -> &[PatternLayer] { &self.0.layers }
    pub fn assets(&self) -> &[MaskAsset] { &self.0.assets }

    /// Atomic replacement of validated content for this piece. To update an
    /// asset revision, replace its exact references in the same transaction.
    pub fn replace_content(&mut self, assets: Vec<MaskAsset>, layers: Vec<PatternLayer>) -> Result<(), String> {
        let next = Self::try_new(self.0.piece_id.clone(), self.0.piece_scope, assets, layers)?;
        *self = next;
        Ok(())
    }

    /// Copy after the selected layer, with a new piece-local ID. The source asset
    /// is shared by reference; transform/dye/craft records are copied by value.
    pub fn copy_layer(&mut self, source_id: &str, new_id: String) -> Result<(), String> {
        let Some(index) = self.0.layers.iter().position(|layer| layer.id == source_id) else {
            return Err(format!("unknown source layer {source_id:?}"));
        };
        let mut layers = self.0.layers.clone();
        let mut copy = layers[index].clone();
        copy.id = new_id;
        layers.insert(index + 1, copy);
        self.replace_content(self.0.assets.clone(), layers)
    }

    /// Exact permutation, no implicit creation/deletion or side reassignment.
    pub fn reorder(&mut self, ids: &[String]) -> Result<(), String> {
        let mut by_id: HashMap<&str, &PatternLayer> =
            self.0.layers.iter().map(|layer| (layer.id.as_str(), layer)).collect();
        let mut layers = Vec::with_capacity(self.0.layers.len());
        if ids.len() != self.0.layers.len() {
            return Err("reorder must contain each layer exactly once".into());
        }
        for id in ids {
            let Some(layer) = by_id.remove(id.as_str()) else {
                return Err(format!("reorder invalid or duplicate id {id:?}"));
            };
            layers.push((*layer).clone());
        }
        drop(by_id);
        self.replace_content(self.0.assets.clone(), layers)
    }

    fn asset(&self, source: &PatternSource) -> Option<&MaskAsset> {
        match source {
            PatternSource::Builtin { .. } => None,
            PatternSource::Asset { key } => self.0.assets.iter().find(|asset| asset.key == *key),
        }
    }

    fn plan(&self, point: &SamplePoint<'_>) -> Result<Vec<(usize, MaskRequest)>, String> {
        if point.piece_id != self.0.piece_id || point.side == Scope::Both
            || !point.design_uv.iter().copied().all(unit)
        {
            return Err("sample requires matching piece, concrete anatomical side, and unit design UV".into());
        }
        let mut requests = Vec::new();
        if !scope_within(self.0.piece_scope, point.side) {
            // Pattern non-applicability only; not a garment geometry claim.
            return Ok(requests);
        }
        for (i, layer) in self.0.layers.iter().enumerate() {
            if !layer.enabled || layer.mask_gain == 0.0 || layer.source.intrinsically_empty()
                || !scope_within(layer.scope, point.side)
                || !layer.region.contains(point.design_uv)
            {
                continue;
            }
            if let Some(source_uv) = layer.transform.source_uv(point.design_uv) {
                requests.push((i, MaskRequest {
                    piece_id: self.0.piece_id.clone(),
                    layer_id: layer.id.clone(),
                    side: point.side,
                    source: layer.source.clone(),
                    asset: self.asset(&layer.source).cloned(),
                    source_uv,
                }));
            }
        }
        Ok(requests)
    }

    pub fn mask_requests(&self, point: &SamplePoint<'_>) -> Result<Vec<MaskRequest>, String> {
        self.plan(point).map(|requests| requests.into_iter().map(|(_, request)| request).collect())
    }

    /// No request -> identity sample. Missing, duplicate, extra, stale or
    /// non-finite supplied values are rejected; never substitute white/black.
    /// Array order of supplied values is immaterial; layer order is authoritative.
    pub fn evaluate(&self, point: &SamplePoint<'_>, supplied: &[MaskValue]) -> Result<PatternSample, String> {
        let requests = self.plan(point)?;
        if supplied.len() != requests.len() {
            return Err("must supply exactly one mask for every active request".into());
        }
        let mut by_id = HashMap::new();
        for value in supplied {
            if !unit(value.coverage) || by_id.insert(value.request.layer_id.as_str(), value).is_some() {
                return Err("invalid or duplicate supplied mask".into());
            }
        }
        let mut result = PatternSample::default();
        for (i, request) in requests {
            let Some(value) = by_id.remove(request.layer_id.as_str()) else {
                return Err(format!("missing supplied mask for {:?}", request.layer_id));
            };
            if value.request != request {
                return Err(format!("stale or mismatched supplied mask for {:?}", request.layer_id));
            }
            result.apply(&self.0.layers[i], value.coverage);
        }
        Ok(result)
    }

    /// Diagnostic dependency separation only. A real cache must also include
    /// query coordinate/side and its external mask evaluator version/data.
    pub fn dependencies(&self) -> PatternDependencies {
        let mut sampling: Vec<_> = self.0.layers.iter().map(|layer| MaskDependency {
            layer_id: layer.id.clone(),
            piece_id: self.0.piece_id.clone(),
            piece_scope: self.0.piece_scope,
            layer_scope: layer.scope,
            requests_enabled: layer.enabled && layer.mask_gain > 0.0 && !layer.source.intrinsically_empty(),
            source: layer.source.clone(),
            asset: self.asset(&layer.source).cloned(),
            region: layer.region,
            transform: layer.transform,
        }).collect();
        sampling.sort_by(|a, b| a.layer_id.cmp(&b.layer_id));
        let composition = self.0.layers.iter().map(|layer| CompositionDependency {
            layer_id: layer.id.clone(),
            mask_gain: layer.mask_gain,
            dye: layer.dye,
            craft: layer.craft,
            craft_intensity: layer.craft_intensity,
            overlap: layer.overlap,
        }).collect();
        PatternDependencies {
            piece_id: self.0.piece_id.clone(),
            piece_scope: self.0.piece_scope,
            sampling,
            composition,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MaskDependency {
    pub layer_id: String,
    pub piece_id: String,
    pub piece_scope: Scope,
    pub layer_scope: Scope,
    pub requests_enabled: bool,
    pub source: PatternSource,
    pub asset: Option<MaskAsset>,
    pub region: Region,
    pub transform: Transform2d,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CompositionDependency {
    pub layer_id: String,
    pub mask_gain: f64,
    pub dye: Option<Dye>,
    pub craft: CraftIntent,
    pub craft_intensity: f64,
    pub overlap: OverlapRule,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PatternDependencies {
    pub piece_id: String,
    pub piece_scope: Scope,
    /// Sorted by ID, so reordering alone does not change raw-sampling dependencies.
    pub sampling: Vec<MaskDependency>,
    /// Ordered composition, including requested channels; no material mutation.
    pub composition: Vec<CompositionDependency>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CacheImpact {
    /// Conservative diagnostic: added/removed or changed sampling dependency IDs.
    pub resample_layer_ids: Vec<String>,
    pub recomposite: bool,
}
impl PatternDependencies {
    pub fn impact_from(&self, previous: &Self) -> CacheImpact {
        let old: BTreeMap<_, _> = previous.sampling.iter().map(|d| (d.layer_id.as_str(), d)).collect();
        let new: BTreeMap<_, _> = self.sampling.iter().map(|d| (d.layer_id.as_str(), d)).collect();
        let keys: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
        let resample_layer_ids: Vec<_> = keys.into_iter()
            .filter(|id| old.get(*id) != new.get(*id)).map(str::to_owned).collect();
        let recomposite = !resample_layer_ids.is_empty()
            || self.piece_id != previous.piece_id
            || self.piece_scope != previous.piece_scope
            || self.composition != previous.composition;
        CacheImpact { resample_layer_ids, recomposite }
    }
}

/// Untouched historical field readback. Never silently convert the old shader
/// or baker semantics, which can differ by pattern/host, to standalone layers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LegacyPatternReadback {
    pub pattern: PatternType,
    pub pattern_id: u32,
    pub pattern_scale: f32,
    pub pattern_opacity: f32,
    pub pattern_color: Option<[f32; 3]>,
    pub route: &'static str,
}

pub fn read_legacy_pattern(textile: &TextileParams) -> LegacyPatternReadback {
    LegacyPatternReadback {
        pattern: textile.pattern,
        pattern_id: textile.pattern.as_u32(),
        pattern_scale: textile.pattern_scale,
        pattern_opacity: textile.pattern_opacity,
        pattern_color: textile.pattern_color,
        route: "legacy_recipe_only_no_automatic_layer_conversion",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Recipe;
    use serde_json::Value;

    #[derive(Deserialize)]
    struct Fixture {
        schema: String,
        document: PatternLayers,
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        id: String,
        variant: String,
        side: Scope,
        design_uv: [f64; 2],
        samples: Vec<FixtureMask>,
        expected: ExpectedSample,
    }
    #[derive(Deserialize)]
    struct FixtureMask {
        id: String,
        source_uv: [f64; 2],
        coverage: f64,
    }
    #[derive(Deserialize)]
    struct ExpectedSample {
        mask_coverage: f64,
        dye_coverage: f64,
        dye_premul_linear_rgb: [f64; 3],
        craft_intent: [f64; 4],
    }
    fn fixture() -> Fixture {
        serde_json::from_str(include_str!("../../../validation/pattern-layer-v1/fixture.json")).unwrap()
    }
    fn base() -> PatternLayers { fixture().document }
    fn point(uv: [f64; 2], side: Scope) -> SamplePoint<'static> {
        SamplePoint { piece_id: "piece:fixture", design_uv: uv, side }
    }
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-12, "{a} differs from {b}");
    }
    fn sample_values(doc: &PatternLayers, point: &SamplePoint<'_>, coverage: f64) -> Vec<MaskValue> {
        doc.mask_requests(point).unwrap().into_iter()
            .map(|request| MaskValue { request, coverage }).collect()
    }

    #[test]
    fn frozen_explicit_masks_and_order() {
        let Fixture { schema, document, cases } = fixture();
        assert_eq!(schema, "reachin.pattern-layer-fixture.v1");
        assert_eq!(cases.len(), 10);
        for case in cases {
            let mut doc = document.clone();
            let mut layers = doc.layers().to_vec();
            match case.variant.as_str() {
                "base" => {}
                "reorder" => doc.reorder(&["over".into(), "under".into(), "disabled".into()]).unwrap(),
                "replace" | "replace_mask_only" => {
                    layers[1].overlap = OverlapRule::ReplaceSupported;
                    if case.variant == "replace_mask_only" {
                        layers[1].dye = None;
                        layers[1].craft_intensity = 0.0;
                    }
                    let assets = doc.assets().to_vec();
                    doc.replace_content(assets, layers).unwrap();
                }
                "pure_dye" => {
                    layers[0].dye = Some(Dye { color_linear_rgb:[1.0,0.0,0.0], weight:1.0 });
                    layers[0].craft_intensity = 0.0;
                    let assets = doc.assets().to_vec();
                    doc.replace_content(assets, layers).unwrap();
                }
                "off" => {
                    for layer in &mut layers { layer.enabled = false; }
                    let assets = doc.assets().to_vec();
                    doc.replace_content(assets, layers).unwrap();
                }
                "empty" => {
                    let assets = doc.assets().to_vec();
                    doc.replace_content(assets, Vec::new()).unwrap();
                }
                _ => panic!("unknown fixture variant {}", case.variant),
            }
            let p = point(case.design_uv, case.side);
            let requests = doc.mask_requests(&p).unwrap();
            assert_eq!(requests.len(), case.samples.len(), "{}", case.id);
            let supplied: Vec<_> = case.samples.iter().map(|s| {
                let request = requests.iter().find(|r| r.layer_id == s.id).unwrap();
                close(request.source_uv[0], s.source_uv[0]);
                close(request.source_uv[1], s.source_uv[1]);
                MaskValue { request: request.clone(), coverage: s.coverage }
            }).collect();
            let got = doc.evaluate(&p, &supplied).unwrap();
            close(got.mask_coverage, case.expected.mask_coverage);
            close(got.dye_coverage, case.expected.dye_coverage);
            for (a,b) in got.dye_premul_linear_rgb.iter().zip(case.expected.dye_premul_linear_rgb) {
                close(*a,b);
            }
            for (a,b) in got.craft_intent.iter().zip(case.expected.craft_intent) {
                close(*a,b);
            }
            let mut reversed = supplied.clone();
            reversed.reverse();
            assert_eq!(doc.evaluate(&p,&reversed).unwrap(), got, "{}",case.id);
            assert!(got.dye_premul_linear_rgb.iter().all(|v| *v <= got.dye_coverage + 1e-12));
            assert!(got.craft_intent.iter().sum::<f64>() <= 1.0 + 1e-12);
        }
    }

    #[test]
    fn transform_quadrants_mirror_and_address_bounds() {
        let mut transform = Transform2d::default();
        transform.rotation_deg = 90.0;
        assert_eq!(transform.source_uv([1.0,0.5]),Some([0.5,0.0]));
        transform.mirror_v = true;
        assert_eq!(transform.source_uv([1.0,0.5]),Some([0.5,1.0]));
        transform.address[1] = AddressMode::Repeat;
        assert_eq!(transform.source_uv([1.0,0.5]),Some([0.5,0.0]));
        transform = Transform2d { offset: [1.0,0.0], ..Transform2d::default() };
        assert_eq!(transform.source_uv([0.25,0.5]),None);
        transform.address[0] = AddressMode::Repeat;
        assert_eq!(transform.source_uv([0.25,0.5]),Some([0.25,0.5]));
    }

    #[test]
    fn explicit_request_identity_and_nonapplicability() {
        let mut doc = base();
        let p = point([0.25,0.75],Scope::Left);
        let inputs = sample_values(&doc,&p,0.4);
        assert!(doc.evaluate(&p,&inputs[..1]).is_err());
        let mut extra = inputs.clone(); extra.push(inputs[0].clone());
        assert!(doc.evaluate(&p,&extra).is_err());
        let mut bad = inputs.clone(); bad[1] = bad[0].clone();
        assert!(doc.evaluate(&p,&bad).is_err());
        let mut bad = inputs.clone(); bad[0].coverage = f64::NAN;
        assert!(doc.evaluate(&p,&bad).is_err());
        let mut bad = inputs.clone(); bad[0].request.layer_id = "another".into();
        assert!(doc.evaluate(&p,&bad).is_err());
        let mut bad = inputs.clone(); bad[0].request.source_uv[0] += 0.01;
        assert!(doc.evaluate(&p,&bad).is_err());
        let mut bad = inputs.clone(); bad[0].request.side = Scope::Right;
        assert!(doc.evaluate(&p,&bad).is_err());
        assert!(doc.mask_requests(&SamplePoint { piece_id:"wrong", ..p.clone() }).is_err());
        assert!(doc.mask_requests(&point([0.2,0.4],Scope::Both)).is_err());
        assert!(doc.mask_requests(&point([f64::INFINITY,0.4],Scope::Right)).is_err());
        let mut assets = doc.assets().to_vec();
        let mut layers = doc.layers().to_vec();
        assets[0].key.revision = 2;
        layers[0].source = PatternSource::Asset { key:assets[0].key.clone() };
        doc.replace_content(assets,layers).unwrap();
        assert!(doc.evaluate(&p,&inputs).is_err(), "stale source revision rejected");
        let mut layers = doc.layers().to_vec();
        layers.retain(|l| l.id=="under");
        layers[0].scope = Scope::Left;
        let one = PatternLayers::try_new(doc.piece_id().into(),Scope::Left,doc.assets().to_vec(),layers).unwrap();
        assert!(one.mask_requests(&point([0.25,0.75],Scope::Right)).unwrap().is_empty());
        assert_eq!(one.evaluate(&point([0.25,0.75],Scope::Right),&[]).unwrap(),PatternSample::default());
        let mut none = one.layers().to_vec();
        none[0].source = PatternSource::Builtin { pattern:PatternType::None };
        let empty = PatternLayers::try_new(one.piece_id().into(),Scope::Left,Vec::new(),none).unwrap();
        assert!(empty.mask_requests(&p).unwrap().is_empty());
    }

    #[test]
    fn copy_reorder_and_cache_impact_are_transactional() {
        let mut doc = base();
        let before = doc.clone();
        assert!(doc.copy_layer("under","over".into()).is_err());
        assert!(doc.reorder(&["under".into(),"under".into(),"disabled".into()]).is_err());
        assert_eq!(doc,before);
        let initial = doc.dependencies();
        doc.reorder(&["over".into(),"under".into(),"disabled".into()]).unwrap();
        let impact = doc.dependencies().impact_from(&initial);
        assert!(impact.recomposite);
        assert!(impact.resample_layer_ids.is_empty());
        let before = doc.dependencies();
        let mut layers = doc.layers().to_vec();
        layers[0].craft_intensity = 0.1;
        layers[0].dye = None;
        let assets = doc.assets().to_vec();
        doc.replace_content(assets,layers).unwrap();
        let impact = doc.dependencies().impact_from(&before);
        assert!(impact.recomposite);
        assert!(impact.resample_layer_ids.is_empty());
        let before = doc.dependencies();
        let mut layers = doc.layers().to_vec();
        layers[0].transform.offset[1] = 0.05;
        let assets = doc.assets().to_vec();
        doc.replace_content(assets,layers).unwrap();
        assert_eq!(doc.dependencies().impact_from(&before).resample_layer_ids, vec!["over".to_owned()]);
        let before = doc.dependencies();
        let mut assets = doc.assets().to_vec();
        assets[0].content_sha256 = "a".repeat(64);
        let layers = doc.layers().to_vec();
        doc.replace_content(assets,layers).unwrap();
        assert_eq!(doc.dependencies().impact_from(&before).resample_layer_ids, vec!["under".to_owned()]);
        let before = doc.dependencies();
        doc.copy_layer("under","under-copy".into()).unwrap();
        assert_eq!(doc.dependencies().impact_from(&before).resample_layer_ids, vec!["under-copy".to_owned()]);
        assert_eq!(doc.layers().iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),vec!["over","under","under-copy","disabled"]);
        let json = serde_json::to_string(&doc).unwrap();
        let reopened: PatternLayers = serde_json::from_str(&json).unwrap();
        assert_eq!(reopened, doc);
        let p = point([0.25,0.75],Scope::Left);
        let supplied = sample_values(&doc,&p,0.5);
        assert_eq!(doc.evaluate(&p,&supplied).unwrap(),reopened.evaluate(&p,&supplied).unwrap());
    }

    #[test]
    fn invalid_direct_values_and_reference_reject_without_edit() {
        let mut doc = base();
        let before = doc.clone();
        for invalid in [f64::NAN, f64::INFINITY, -0.1, 1.1] {
            let mut layers = doc.layers().to_vec(); layers[0].mask_gain = invalid;
            assert!(doc.replace_content(doc.assets().to_vec(),layers).is_err());
        }
        let mut layers = doc.layers().to_vec(); layers[0].transform.scale[0] = 0.0;
        assert!(doc.replace_content(doc.assets().to_vec(),layers).is_err());
        let mut layers = doc.layers().to_vec(); layers[0].source = PatternSource::Asset {
            key:AssetRef {id:"mask:synthetic".into(),revision:0}
        };
        assert!(doc.replace_content(doc.assets().to_vec(),layers).is_err());
        let mut assets = doc.assets().to_vec(); assets[0].encoding = MaskEncoding::LinearGray;
        assert!(doc.replace_content(assets,doc.layers().to_vec()).is_err());
        let mut assets = doc.assets().to_vec(); assets[0].content_sha256 = "not_sha".into();
        assert!(doc.replace_content(assets,doc.layers().to_vec()).is_err());
        let mut layers = doc.layers().to_vec(); layers[0].region = Region::Rect {min:[0.5,0.0],max:[0.4,1.0]};
        assert!(doc.replace_content(doc.assets().to_vec(),layers).is_err());
        assert!(PatternLayers::try_new("piece".into(),Scope::Left,doc.assets().to_vec(),doc.layers().to_vec()).is_err());
        assert_eq!(doc,before);
    }

    #[test]
    fn serde_wire_rejects_extra_missing_array_duplicate_and_bad_reference() {
        let valid = serde_json::to_value(base()).unwrap();
        let mut cases = Vec::<Value>::new();
        let mut doc=valid.clone();doc["version"]=2.into();cases.push(doc);
        let mut doc=valid.clone();doc["extra"]=true.into();cases.push(doc);
        let mut doc=valid.clone();doc["layers"][0]["extra"]=true.into();cases.push(doc);
        let mut doc=valid.clone();doc["layers"][0].as_object_mut().unwrap().remove("dye");cases.push(doc);
        let mut doc=valid.clone();doc["layers"][0]["transform"]=serde_json::json!([[0,0],[1,1],0,false,false,["outside_zero","outside_zero"]]);cases.push(doc);
        let mut doc=valid.clone();doc["assets"][0]["key"]=serde_json::json!(["mask:synthetic",1]);cases.push(doc);
        let mut doc=valid.clone();doc["layers"][0]["source"]["key"]["revision"]=2.into();cases.push(doc);
        let mut doc=valid.clone();doc["layers"][0]["id"]=doc["layers"][1]["id"].clone();cases.push(doc);
        let mut doc=valid.clone();doc["layers"][0]["craft_intensity"]=serde_json::json!(1.1);cases.push(doc);
        let mut doc=valid.clone();doc["layers"][0]["dye"]["color_linear_rgb"][0]=serde_json::json!(-0.1);cases.push(doc);
        cases.push(serde_json::json!([1,"piece", "both",[],[]]));
        for doc in cases { assert!(serde_json::from_value::<PatternLayers>(doc).is_err()); }
        let text=serde_json::to_string(&valid).unwrap();
        let duplicate=format!("{{\"version\":1,{}",&text[1..]);
        assert!(serde_json::from_str::<PatternLayers>(&duplicate).is_err());
        let duplicate = text.replacen("\"id\":\"under\"", "\"id\":\"under\",\"id\":\"under\"", 1);
        assert_ne!(duplicate, text);
        assert!(serde_json::from_str::<PatternLayers>(&duplicate).is_err());
    }


    fn reject_both<T: serde::de::DeserializeOwned>(raw: &str) {
        assert!(serde_json::from_str::<T>(raw).is_err(), "accepted direct: {raw}");
        let value: Value = serde_json::from_str(raw).unwrap();
        assert!(serde_json::from_value::<T>(value).is_err(), "accepted Value: {raw}");
    }

    fn reject_nested_field(field: &str, raw: &str) {
        let mut doc=serde_json::to_value(base()).unwrap();
        doc["layers"][0][field]=serde_json::from_str(raw).unwrap();
        reject_both::<PatternLayers>(&doc.to_string());
        reject_both::<PatternLayer>(&doc["layers"][0].to_string());
    }

    #[test]
    fn tagged_source_and_region_require_named_objects_and_string_variants() {
        let asset=r#"{"key":{"id":"mask:synthetic","revision":1},"kind":"asset"}"#;
        let builtin=r#"{"pattern":"argyle","kind":"builtin"}"#;
        let full=r#"{"kind":"full"}"#;
        let rect=r#"{"max":[1,1],"kind":"rect","min":[0,0]}"#;
        for raw in [asset,builtin] {
            let got: PatternSource=serde_json::from_str(raw).unwrap();
            let from_value: PatternSource=serde_json::from_value(serde_json::from_str(raw).unwrap()).unwrap();
            assert_eq!(got,from_value);
            assert_eq!(serde_json::from_str::<PatternSource>(&serde_json::to_string(&got).unwrap()).unwrap(),got);
            let mut doc=serde_json::to_value(base()).unwrap();
            doc["layers"][0]["source"]=serde_json::from_str(raw).unwrap();
            assert!(serde_json::from_str::<PatternLayers>(&doc.to_string()).is_ok());
            assert!(serde_json::from_value::<PatternLayers>(doc).is_ok());
        }
        for raw in [full,rect] {
            let got: Region=serde_json::from_str(raw).unwrap();
            let from_value: Region=serde_json::from_value(serde_json::from_str(raw).unwrap()).unwrap();
            assert_eq!(got,from_value);
            assert_eq!(serde_json::from_str::<Region>(&serde_json::to_string(&got).unwrap()).unwrap(),got);
            let mut doc=serde_json::to_value(base()).unwrap();
            doc["layers"][0]["region"]=serde_json::from_str(raw).unwrap();
            assert!(serde_json::from_str::<PatternLayers>(&doc.to_string()).is_ok());
            assert!(serde_json::from_value::<PatternLayers>(doc).is_ok());
        }
        // All malformed forms are rejected directly and in the validated
        // document, even when the input is already a serde_json::Value.
        for raw in [
            r#"["asset",{"key":{"id":"mask:synthetic","revision":1}}]"#,
            r#"["builtin","argyle"]"#,
            r#"["builtin",{"pattern":"argyle"}]"#,
            r#"{"asset":{"key":{"id":"mask:synthetic","revision":1}}}"#,
            r#"{"builtin":{"pattern":"argyle"}}"#,
            r#"{"kind":0,"pattern":"argyle"}"#,
            r#"{"kind":1,"key":{"id":"mask:synthetic","revision":1}}"#,
            r#"{"kind":"builtin","pattern":3}"#,
            r#"{"kind":"builtin","pattern":["argyle"]}"#,
            r#"{"kind":"builtin","pattern":{"argyle":null}}"#,
            r#"{"kind":"builtin","pattern":"argyle","key":{"id":"mask:synthetic","revision":1}}"#,
            r#"{"kind":"asset","key":{"id":"mask:synthetic","revision":1},"pattern":"argyle"}"#,
            r#"{"kind":"builtin","pattern":"argyle","extra":true}"#,
            r#"{"kind":"asset","key":{"id":"mask:synthetic","revision":1},"extra":true}"#,
            r#"{"kind":"asset","key":["mask:synthetic",1]}"#,
            r#"{"kind":"asset","key":null}"#,
            r#"{"kind":"asset","key":{"id":"mask:synthetic","revision":1,"extra":true}}"#,
            r#"{"kind":"asset"}"#,
            r#"{"kind":"builtin"}"#,
            r#"{"pattern":"argyle"}"#,
            r#"{"kind":"unknown","pattern":"argyle"}"#,
            r#""asset""#,
            r#"null"#,
        ] {
            reject_both::<PatternSource>(raw);
            reject_nested_field("source",raw);
        }
        for raw in [
            r#"["full"]"#, r#"["full",{}]"#,
            r#"["rect",{"min":[0,0],"max":[1,1]}]"#,
            r#"["rect",[0,0],[1,1]]"#,
            r#"{"full":{}}"#, r#"{"rect":{"min":[0,0],"max":[1,1]}}"#,
            r#"{"kind":0}"#, r#"{"kind":1,"min":[0,0],"max":[1,1]}"#,
            r#"{"kind":"full","min":[0,0]}"#,
            r#"{"kind":"full","max":null}"#,
            r#"{"kind":"full","extra":true}"#,
            r#"{"kind":"rect","min":[0,0],"max":[1,1],"extra":true}"#,
            r#"{"kind":"rect","min":[0,0]}"#,
            r#"{"kind":"rect","max":[1,1]}"#,
            r#"{"kind":"rect","min":null,"max":[1,1]}"#,
            r#"{"kind":"rect","min":[0],"max":[1,1]}"#,
            r#"{"kind":"rect","min":[0,0],"max":[1,1,1]}"#,
            r#"{"min":[0,0],"max":[1,1]}"#,
            r#"{"kind":"unknown"}"#, r#""full""#, r#"null"#,
        ] {
            reject_both::<Region>(raw);
            reject_nested_field("region",raw);
        }
    }

    #[test]
    fn tagged_duplicates_and_scalar_enum_tags_reject_without_coercion() {
        let base=base();
        let doc_text=serde_json::to_string(&base).unwrap();
        let layer_text=serde_json::to_string(&base.layers()[0]).unwrap();
        let source_prefix=format!("\"source\":{}",serde_json::to_string(&base.layers()[0].source).unwrap());
        let region_prefix=format!("\"region\":{}",serde_json::to_string(&base.layers()[0].region).unwrap());
        // serde_json::Value has already erased duplicate keys, so duplicate
        // controls must use the original text, direct and nested.
        for raw in [
            r#"{"kind":"asset","kind":"asset","key":{"id":"mask:synthetic","revision":1}}"#,
            r#"{"kind":"asset","key":{"id":"mask:synthetic","revision":1},"key":{"id":"mask:synthetic","revision":1}}"#,
            r#"{"kind":"asset","key":{"id":"mask:synthetic","id":"mask:synthetic","revision":1}}"#,
            r#"{"kind":"builtin","kind":"builtin","pattern":"argyle"}"#,
            r#"{"kind":"builtin","pattern":"argyle","pattern":"argyle"}"#,
        ] {
            assert!(serde_json::from_str::<PatternSource>(raw).is_err());
            let replacement=format!("\"source\":{raw}");
            let wire=doc_text.replacen(&source_prefix,&replacement,1);
            assert_ne!(wire,doc_text);
            assert!(serde_json::from_str::<PatternLayers>(&wire).is_err());
            let wire=layer_text.replacen(&source_prefix,&replacement,1);
            assert_ne!(wire,layer_text);
            assert!(serde_json::from_str::<PatternLayer>(&wire).is_err());
        }
        for raw in [
            r#"{"kind":"full","kind":"full"}"#,
            r#"{"kind":"rect","kind":"rect","min":[0,0],"max":[1,1]}"#,
            r#"{"kind":"rect","min":[0,0],"min":[0,0],"max":[1,1]}"#,
            r#"{"kind":"rect","min":[0,0],"max":[1,1],"max":[1,1]}"#,
        ] {
            assert!(serde_json::from_str::<Region>(raw).is_err());
            let replacement=format!("\"region\":{raw}");
            let wire=doc_text.replacen(&region_prefix,&replacement,1);
            assert_ne!(wire,doc_text);
            assert!(serde_json::from_str::<PatternLayers>(&wire).is_err());
            let wire=layer_text.replacen(&region_prefix,&replacement,1);
            assert_ne!(wire,layer_text);
            assert!(serde_json::from_str::<PatternLayer>(&wire).is_err());
        }
        for raw in ["0","1","2","3","null",r#"["repeat"]"#,r#"{"repeat":null}"#,r#""bogus""#] {
            reject_both::<AssetKind>(raw);
            reject_both::<MaskEncoding>(raw);
            reject_both::<AddressMode>(raw);
            reject_both::<CraftIntent>(raw);
            reject_both::<OverlapRule>(raw);
        }
        let valid=serde_json::to_value(base).unwrap();
        for path in [
            "/piece_scope", "/assets/0/kind", "/assets/0/encoding",
            "/layers/0/scope", "/layers/0/craft", "/layers/0/overlap",
            "/layers/0/transform/address/0", "/layers/1/source/pattern",
        ] {
            for bad in [serde_json::json!(0),serde_json::json!(1),serde_json::json!(null)] {
                let mut doc=valid.clone();
                *doc.pointer_mut(path).unwrap()=bad;
                reject_both::<PatternLayers>(&doc.to_string());
            }
        }
        assert_eq!(serde_json::from_value::<PatternLayers>(valid.clone()).unwrap(),
            serde_json::from_str::<PatternLayers>(&valid.to_string()).unwrap());
        for kind in [AssetKind::PngMask,AssetKind::SvgMask,AssetKind::RepeatUnit,AssetKind::SyntheticMask] {
            assert_eq!(serde_json::from_value::<AssetKind>(serde_json::to_value(kind).unwrap()).unwrap(),kind);
        }
        for mode in [MaskEncoding::LinearGray,MaskEncoding::LinearAlpha,
            MaskEncoding::SrgbLuminanceV1,MaskEncoding::LinearRgbLuminanceV1,MaskEncoding::LinearCoverage] {
            assert_eq!(serde_json::from_value::<MaskEncoding>(serde_json::to_value(mode).unwrap()).unwrap(),mode);
        }
        for mode in [AddressMode::OutsideZero,AddressMode::Repeat] {
            assert_eq!(serde_json::from_value::<AddressMode>(serde_json::to_value(mode).unwrap()).unwrap(),mode);
        }
        for craft in [CraftIntent::Print,CraftIntent::Jacquard,CraftIntent::Plating,CraftIntent::Eyelet] {
            assert_eq!(serde_json::from_value::<CraftIntent>(serde_json::to_value(craft).unwrap()).unwrap(),craft);
        }
        for overlap in [OverlapRule::Over,OverlapRule::ReplaceSupported] {
            assert_eq!(serde_json::from_value::<OverlapRule>(serde_json::to_value(overlap).unwrap()).unwrap(),overlap);
        }
    }

    #[test]
    fn legacy_seven_ids_and_recipe_readback_untouched() {
        let names=["none","top_stripes","polka_dot","argyle","heart_motif","diamond_jacquard","eyelet_lace"];
        for (id, pattern) in PatternType::ALL.into_iter().enumerate() {
            let mut recipe=Recipe::default();
            recipe.textile.pattern=pattern;
            recipe.textile.pattern_scale=1.25;
            recipe.textile.pattern_opacity=0.7;
            recipe.textile.pattern_color=if id%2==0 {Some([0.2,0.4,0.6])} else {None};
            let before=recipe.to_json_pretty().unwrap();
            let readback=read_legacy_pattern(&recipe.textile);
            assert_eq!(readback.pattern_id,id as u32);
            assert_eq!(serde_json::to_value(readback.pattern).unwrap().as_str(),Some(names[id]));
            assert_eq!(readback.pattern_scale,1.25);
            assert_eq!(readback.pattern_opacity,0.7);
            assert_eq!(readback.pattern_color,recipe.textile.pattern_color);
            assert_eq!(recipe.to_json_pretty().unwrap(),before);
            assert_eq!(Recipe::from_json(&before).unwrap().to_json_pretty().unwrap(),before);
        }
    }
}
