//! Optional bilateral descriptor for a single live wardrobe piece. It
//! resolves supplied resource references; it does not generate either leg.
use crate::{
    CutType, GarmentClass, PatternType, TextileParams, WeaveType,
    product::{AssetRef, Knit, Material, ProductDocument, RestPattern},
    wardrobe::{Piece, Scope, Wardrobe},
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error as _, MapAccess, SeqAccess, Visitor, value::{MapAccessDeserializer, StringDeserializer}},
};
use serde_json::Value;
use std::{fmt, marker::PhantomData};

pub const LEG_OVERRIDE_VERSION: u32 = 1;

// A nested derived enum visitor can accept numeric variant indices. Read
// scalar enum tags through the string visitor, including when nested in an
// internally tagged editing command.
fn string_enum<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let tag = String::deserialize(input)?;
    T::deserialize(StringDeserializer::<D::Error>::new(tag))
}

macro_rules! explicit_string_enum {
    ($name:ident { $($value:literal => $variant:ident),+ $(,)? }) => {
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
                let tag = String::deserialize(input)?;
                match tag.as_str() {
                    $($value => Ok(Self::$variant),)+
                    _ => Err(D::Error::custom(format!("invalid {} tag {tag:?}", stringify!($name)))),
                }
            }
        }
    };
}


/// The same anatomical side labels as Wardrobe's scope and the body's LegSide.
/// In core this has no dependency on body geometry, pose, or camera direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LegSide {
    Left,
    Right,
}
explicit_string_enum!(LegSide { "left" => Left, "right" => Right });

impl LegSide {
    const ALL: [Self; 2] = [Self::Left, Self::Right];

    fn in_scope(self, scope: Scope) -> bool {
        matches!((self, scope), (_, Scope::Both) | (Self::Left, Scope::Left) | (Self::Right, Scope::Right))
    }

    fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

// Accept named JSON records, not serde's positional struct representation.
// Forward the map so duplicate keys and unknown fields remain errors.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a named JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

fn deserialize_object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Object::<T>::deserialize(deserializer).map(|object| object.0)
}

fn deserialize_sides<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[SideEdits; 2], D::Error> {
    <[Object<SideEdits>; 2]>::deserialize(deserializer).map(|sides| sides.map(|side| side.0))
}

struct StrictJson(Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = StrictJson;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON with unique fields and finite numbers")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(M::Error::custom(format!("duplicate field {key}")));
                    }
                    fields.insert(key, map.next_value::<StrictJson>()?.0);
                }
                Ok(StrictJson(Value::Object(fields)))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(StrictJson(value)) = seq.next_element()? {
                    values.push(value);
                }
                Ok(StrictJson(Value::Array(values)))
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(StrictJson(Value::String(value.into())))
            }

            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(StrictJson(Value::Bool(value)))
            }

            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }

            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }

            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(value)
                    .map(|n| StrictJson(Value::Number(n)))
                    .ok_or_else(|| E::custom("non-finite override number"))
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(StrictJson(Value::Null))
            }
        }
        input.deserialize_any(Reader)
    }
}

fn tagged_record<'de, D, T>(input: D, tag: &str) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let StrictJson(value) = StrictJson::deserialize(input)?;
    if value.as_object().and_then(|fields| fields.get(tag)).and_then(Value::as_str).is_none() {
        return Err(D::Error::custom(format!("expected a named object with a string {tag} tag")));
    }
    serde_json::from_value(value).map_err(D::Error::custom)
}

/// Disabled never means inherit again. An active leg without a required
/// length/material/knit/toe field is unsupported, while a disabled pattern
/// is explicitly off. For a bare leg, disable its SideEdits instead.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Field<T> {
    Inherit {},
    Override { value: T },
    Disabled {},
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields, bound(deserialize = "T: Deserialize<'de>"))]
enum FieldWire<T> {
    Inherit {},
    Override {
        #[serde(deserialize_with = "deserialize_object")]
        value: T,
    },
    Disabled {},
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Field<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let field: FieldWire<T> = tagged_record(input, "mode")?;
        Ok(match field {
            FieldWire::Inherit {} => Self::Inherit {},
            FieldWire::Override { value } => Self::Override { value },
            FieldWire::Disabled {} => Self::Disabled {},
        })
    }
}

impl<T> Default for Field<T> {
    fn default() -> Self { Self::Inherit {} }
}

impl<T> Field<T> {
    fn value(&self, inherited: T) -> Option<T> where T: Clone {
        match self {
            Self::Inherit {} => Some(inherited),
            Self::Override { value } => Some(value.clone()),
            Self::Disabled {} => None,
        }
    }

    fn validate(&self, validation: impl FnOnce(&T) -> Result<(), String>) -> Result<(), String> {
        if let Self::Override { value } = self {
            validation(value)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LengthSpec {
    #[serde(deserialize_with = "string_enum")]
    pub cut: CutType,
    /// Authored normalized leg chart coordinates, not current in-world height.
    pub s_start: f32,
    pub s_end: f32,
    /// Relaxed longitudinal material length, not world length after fitting.
    pub rest_length_mm: f64,
}

impl LengthSpec {
    fn validate(self) -> Result<(), String> {
        if !self.s_start.is_finite()
            || !self.s_end.is_finite()
            || !(0.0..=0.9).contains(&self.s_start)
            || !(0.0..=1.0).contains(&self.s_end)
            || self.s_end < (self.s_start + 0.08).min(1.0)
            || !self.rest_length_mm.is_finite()
            || self.rest_length_mm <= 0.0
        {
            return Err("invalid normalized coverage or relaxed leg length".into());
        }
        Ok(())
    }
}

/// Exact donor product ID and revision, resolved through the live Wardrobe
/// template catalog. The effective material and knit asset keys are reported
/// separately; the material donor also supplies the legacy base/top color.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Donor {
    #[serde(deserialize_with = "deserialize_object")]
    pub product: AssetRef,
}

impl Donor {
    fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.product.id) || self.product.revision == 0 {
            return Err("invalid donor product identity or revision".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToeSpec {
    pub open: bool,
    pub reinforced: bool,
}

/// An explicit circumferential material-chart U orientation; it is not yarn twist
/// or texture-space V, and does not reflect a 3D mesh or change leg identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternU {
    Native,
    ReflectU,
}
explicit_string_enum!(PatternU { "native" => Native, "reflect_u" => ReflectU });

impl PatternU {
    fn reflected(self) -> Self {
        match self { Self::Native => Self::ReflectU, Self::ReflectU => Self::Native }
    }

    pub fn map_u(self, u: f64) -> Result<f64, String> {
        if !(0.0..=1.0).contains(&u) {
            return Err("pattern U coordinate must be finite and within 0..=1".into());
        }
        Ok(match self { Self::Native => u, Self::ReflectU => 1.0 - u })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternSpec {
    #[serde(deserialize_with = "string_enum")]
    pub motif: PatternType,
    pub scale: f32,
    pub opacity: f32,
    pub color: Option<[f32; 3]>,
    pub u: PatternU,
}

fn valid_rgb(rgb: [f32; 3]) -> bool {
    rgb.into_iter().all(|v| (0.0..=1.0).contains(&v))
}

impl PatternSpec {
    fn validate(self) -> Result<(), String> {
        if !self.scale.is_finite()
            || self.scale <= 0.0
            || !(0.0..=1.0).contains(&self.opacity)
            || self.color.is_some_and(|rgb| !valid_rgb(rgb))
        {
            return Err("invalid motif scale, opacity or color".into());
        }
        Ok(())
    }

    fn inherited(textile: &TextileParams) -> Self {
        Self {
            motif: textile.pattern,
            scale: textile.pattern_scale,
            opacity: textile.pattern_opacity,
            color: textile.pattern_color,
            u: PatternU::Native,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SideState {
    Enabled,
    Disabled,
}
explicit_string_enum!(SideState { "enabled" => Enabled, "disabled" => Disabled });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SideEdits {
    pub side: LegSide,
    pub state: SideState,
    pub length: Field<LengthSpec>,
    pub material: Field<Donor>,
    pub knit: Field<Donor>,
    pub toe: Field<ToeSpec>,
    pub pattern: Field<PatternSpec>,
}

impl SideEdits {
    pub fn inherit(side: LegSide) -> Self {
        Self {
            side, state: SideState::Enabled, length: Field::Inherit {}, material: Field::Inherit {},
            knit: Field::Inherit {}, toe: Field::Inherit {}, pattern: Field::Inherit {},
        }
    }

    fn validate(&self) -> Result<(), String> {
        self.length.validate(|v| v.validate())?;
        self.material.validate(Donor::validate)?;
        self.knit.validate(Donor::validate)?;
        self.pattern.validate(|v| v.validate())
    }

    fn restore(&mut self, field: FieldName) {
        match field {
            FieldName::State => self.state = SideState::Enabled,
            FieldName::Length => self.length = Field::Inherit {},
            FieldName::Material => self.material = Field::Inherit {},
            FieldName::Knit => self.knit = Field::Inherit {},
            FieldName::Toe => self.toe = Field::Inherit {},
            FieldName::Pattern => self.pattern = Field::Inherit {},
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegOverrideInput {
    pub version: u32,
    pub piece_id: String,
    #[serde(deserialize_with = "deserialize_object")]
    pub product: AssetRef,
    #[serde(deserialize_with = "string_enum")]
    pub scope: Scope,
    #[serde(deserialize_with = "deserialize_sides")]
    pub sides: [SideEdits; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LegOverrides(LegOverrideInput);

fn valid_id(id: &str) -> bool {
    !id.is_empty() && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl TryFrom<LegOverrideInput> for LegOverrides {
    type Error = String;

    fn try_from(mut input: LegOverrideInput) -> Result<Self, String> {
        if input.version != LEG_OVERRIDE_VERSION
            || !valid_id(&input.piece_id)
            || !valid_id(&input.product.id)
            || input.product.revision == 0
        {
            return Err("invalid leg override version or piece/product identity".into());
        }
        input.sides.sort_by_key(|s| s.side);
        if input.sides.each_ref().map(|s| s.side) != LegSide::ALL {
            return Err("expected exactly one left and one right override record".into());
        }
        for side in &input.sides {
            if !side.side.in_scope(input.scope) && *side != SideEdits::inherit(side.side) {
                return Err("override targets a leg outside the piece scope".into());
            }
            side.validate()?;
        }
        Ok(Self(input))
    }
}

impl<'de> Deserialize<'de> for LegOverrides {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let input: LegOverrideInput = deserialize_object(input)?;
        Self::try_from(input).map_err(D::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldName { State, Length, Material, Knit, Toe, Pattern }
explicit_string_enum!(FieldName { "state" => State, "length" => Length, "material" => Material, "knit" => Knit, "toe" => Toe, "pattern" => Pattern });

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum FieldEdit {
    State { value: SideState },
    Length { value: Field<LengthSpec> },
    Material { value: Field<Donor> },
    Knit { value: Field<Donor> },
    Toe { value: Field<ToeSpec> },
    Pattern { value: Field<PatternSpec> },
}

#[derive(Deserialize)]
#[serde(tag = "field", rename_all = "snake_case", deny_unknown_fields)]
enum FieldEditWire {
    State { value: SideState },
    Length { value: Field<LengthSpec> },
    Material { value: Field<Donor> },
    Knit { value: Field<Donor> },
    Toe { value: Field<ToeSpec> },
    Pattern { value: Field<PatternSpec> },
}

impl<'de> Deserialize<'de> for FieldEdit {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let edit: FieldEditWire = tagged_record(input, "field")?;
        Ok(match edit {
            FieldEditWire::State { value } => Self::State { value },
            FieldEditWire::Length { value } => Self::Length { value },
            FieldEditWire::Material { value } => Self::Material { value },
            FieldEditWire::Knit { value } => Self::Knit { value },
            FieldEditWire::Toe { value } => Self::Toe { value },
            FieldEditWire::Pattern { value } => Self::Pattern { value },
        })
    }
}

impl FieldEdit {
    fn apply(&self, target: &mut SideEdits) {
        match self {
            Self::State { value } => target.state = *value,
            Self::Length { value } => target.length = value.clone(),
            Self::Material { value } => target.material = value.clone(),
            Self::Knit { value } => target.knit = value.clone(),
            Self::Toe { value } => target.toe = value.clone(),
            Self::Pattern { value } => target.pattern = value.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorConvention { ReflectMaterialU }
explicit_string_enum!(MirrorConvention { "reflect_material_u" => ReflectMaterialU });

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum EditCommand {
    Set { side: LegSide, edit: FieldEdit },
    Restore { side: LegSide, field: FieldName },
    RestoreSide { side: LegSide },
    Copy { from: LegSide, to: LegSide },
    Mirror { from: LegSide, to: LegSide, convention: MirrorConvention },
    Swap {},
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum EditCommandWire {
    Set { side: LegSide, edit: FieldEdit },
    Restore { side: LegSide, field: FieldName },
    RestoreSide { side: LegSide },
    Copy { from: LegSide, to: LegSide },
    Mirror { from: LegSide, to: LegSide, convention: MirrorConvention },
    Swap {},
}

impl<'de> Deserialize<'de> for EditCommand {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let command: EditCommandWire = tagged_record(input, "operation")?;
        Ok(match command {
            EditCommandWire::Set { side, edit } => Self::Set { side, edit },
            EditCommandWire::Restore { side, field } => Self::Restore { side, field },
            EditCommandWire::RestoreSide { side } => Self::RestoreSide { side },
            EditCommandWire::Copy { from, to } => Self::Copy { from, to },
            EditCommandWire::Mirror { from, to, convention } => Self::Mirror { from, to, convention },
            EditCommandWire::Swap {} => Self::Swap {},
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InactiveReason { OutsideScope, HiddenPiece, DisabledSide }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsupportedReason {
    NonLegacyStocking,
    SharedWaist,
    RequiredFieldDisabled,
    IncompatibleLegacyDonors,
    InvalidEffectiveCoverage,
    InvalidDonorAppearance,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResolvedResource {
    pub donor_product: AssetRef,
    pub asset: AssetRef,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ResolvedLeg {
    pub length: LengthSpec,
    /// Includes the old open-toe trim floor of 0.065 when applicable.
    pub effective_coverage: [f32; 2],
    pub material: ResolvedResource,
    pub material_appearance_source: AssetRef,
    pub base_color: [f32; 3],
    pub top_color: Option<[f32; 3]>,
    pub knit: ResolvedResource,
    pub weave: WeaveType,
    pub toe: ToeSpec,
    /// None explicitly disables motifs. An inherited PatternType::None is
    /// kept as a selected pattern spec with no motif.
    pub pattern: Option<PatternSpec>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum LegOutcome {
    Active { descriptor: ResolvedLeg },
    Inactive { reason: InactiveReason },
    Unsupported { reason: UnsupportedReason },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LegResolution {
    pub side: LegSide,
    pub outcome: LegOutcome,
}

fn legacy(doc: &ProductDocument) -> Option<(&Material, &TextileParams, LengthSpec, ToeSpec)> {
    if doc.product.data.garment_class != GarmentClass::Stocking {
        return None;
    }
    let (material @ Material::Legacy { industrial, .. }, Knit::Legacy(t), RestPattern::Legacy(s)) =
        (&doc.material.data, &doc.knit.data, &doc.rest_pattern.data)
    else {
        return None;
    };
    Some((
        material, t,
        LengthSpec { cut: s.cut_type, s_start: s.s_start, s_end: s.s_end, rest_length_mm: industrial.relaxed_length_mm },
        ToeSpec { open: s.open_toe, reinforced: t.reinforced_toe },
    ))
}

fn matching_legacy_material_projection(a: &Material, b: &Material) -> bool {
    match (a,b) {
        (
            Material::Legacy { industrial: ai, layer_optics: al, .. },
            Material::Legacy { industrial: bi, layer_optics: bl, .. },
        ) => ai == bi && al == bl,
        _ => false,
    }
}

fn matching_legacy_knit_projection(a: &TextileParams, b: &TextileParams) -> bool {
    // Legacy Knit contains physical/optical fields as well as colors and
    // patterns. Only compare after excluding the deliberately separate
    // dye/motif/toe fields; never reinterpret industrial or optical data.
    let mut a = a.clone();
    a.base_color = b.base_color;
    a.top_color = b.top_color;
    a.pattern_color = b.pattern_color;
    a.pattern = b.pattern;
    a.pattern_scale = b.pattern_scale;
    a.pattern_opacity = b.pattern_opacity;
    a.reinforced_toe = b.reinforced_toe;
    a == *b
}

impl LegOverrides {
    pub fn new(wardrobe: &Wardrobe, piece_id: &str) -> Result<Self, String> {
        let piece = wardrobe.piece(piece_id).ok_or("unknown wardrobe piece")?;
        let doc = LegOverrideInput {
            version: LEG_OVERRIDE_VERSION,
            piece_id: piece.id.clone(),
            product: piece.product.clone(),
            scope: piece.scope,
            sides: LegSide::ALL.map(SideEdits::inherit),
        };
        let checked = Self::try_from(doc)?;
        checked.resolve(wardrobe)?;
        Ok(checked)
    }

    pub fn input(&self) -> &LegOverrideInput {
        &self.0
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|err| err.to_string())
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        let json = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        if Self::from_json(&json)? != *self {
            return Err("lossy leg override serialization".into());
        }
        Ok(json)
    }

    fn bound_piece<'a>(&self, wardrobe: &'a Wardrobe) -> Result<(&'a Piece, &'a ProductDocument), String> {
        let piece = wardrobe.piece(&self.0.piece_id).ok_or("unknown wardrobe piece")?;
        if piece.product != self.0.product || piece.scope != self.0.scope {
            return Err("stale leg override product revision or piece scope".into());
        }
        let base = wardrobe.template(&piece.product).ok_or("unresolved base product")?;
        Ok((piece, base))
    }

    fn donor<'a>(
        field: &Field<Donor>, base: &'a ProductDocument, wardrobe: &'a Wardrobe,
    ) -> Result<Option<&'a ProductDocument>, String> {
        match field {
            Field::Inherit {} => Ok(Some(base)),
            Field::Disabled {} => Ok(None),
            Field::Override { value } => wardrobe.template(&value.product)
                .map(Some).ok_or_else(|| format!("unresolved donor product {:?}", value.product)),
        }
    }

    fn resolve_side(
        &self, side: LegSide, wardrobe: &Wardrobe, piece: &Piece, base: &ProductDocument,
    ) -> Result<LegOutcome, String> {
        let edits = &self.0.sides[side.index()];
        // Validate even latent/hidden references; they may be enabled later.
        let material = Self::donor(&edits.material, base, wardrobe)?;
        let knit = Self::donor(&edits.knit, base, wardrobe)?;
        let inactive = |reason| Ok(LegOutcome::Inactive { reason });
        let unsupported = |reason| Ok(LegOutcome::Unsupported { reason });
        if !side.in_scope(piece.scope) {
            return inactive(InactiveReason::OutsideScope);
        }
        if !piece.visible {
            return inactive(InactiveReason::HiddenPiece);
        }
        if edits.state == SideState::Disabled {
            return inactive(InactiveReason::DisabledSide);
        }
        let Some((_, base_textile, base_length, base_toe)) = legacy(base) else {
            return unsupported(UnsupportedReason::NonLegacyStocking);
        };
        // The base piece has shared waist topology even if a side length was
        // overridden. Do not reinterpret that as two independent stockings.
        if base_length.cut == CutType::Pantyhose {
            return unsupported(UnsupportedReason::SharedWaist);
        }
        let (Some(length), Some(toe), Some(material), Some(knit)) =
            (edits.length.value(base_length), edits.toe.value(base_toe), material, knit)
        else {
            return unsupported(UnsupportedReason::RequiredFieldDisabled);
        };
        if length.cut == CutType::Pantyhose {
            return unsupported(UnsupportedReason::SharedWaist);
        }
        if length.validate().is_err() {
            return unsupported(UnsupportedReason::InvalidEffectiveCoverage);
        }
        let effective_start = if toe.open { length.s_start.max(0.065) } else { length.s_start };
        if length.s_end <= effective_start {
            return unsupported(UnsupportedReason::InvalidEffectiveCoverage);
        }

        let (Some((m, mt, _, _)), Some((k, kt, _, _))) = (legacy(material), legacy(knit)) else {
            return unsupported(UnsupportedReason::NonLegacyStocking);
        };
        if !matching_legacy_material_projection(m, k) || !matching_legacy_knit_projection(mt, kt) {
            return unsupported(UnsupportedReason::IncompatibleLegacyDonors);
        }
        let pattern = edits.pattern.value(PatternSpec::inherited(base_textile));
        if !valid_rgb(mt.base_color)
            || mt.top_color.is_some_and(|v| !valid_rgb(v))
            || pattern.is_some_and(|v| v.validate().is_err())
        {
            return unsupported(UnsupportedReason::InvalidDonorAppearance);
        }
        Ok(LegOutcome::Active { descriptor: ResolvedLeg {
            length, effective_coverage: [effective_start, length.s_end],
            material: ResolvedResource { donor_product: material.product.key.clone(), asset: material.material.key.clone() },
            material_appearance_source: material.knit.key.clone(),
            base_color: mt.base_color, top_color: mt.top_color,
            knit: ResolvedResource { donor_product: knit.product.key.clone(), asset: knit.knit.key.clone() },
            weave: kt.weave_type, toe, pattern,
        }})
    }

    pub fn resolve(&self, wardrobe: &Wardrobe) -> Result<[LegResolution; 2], String> {
        let (piece, base) = self.bound_piece(wardrobe)?;
        Ok([
            LegResolution { side: LegSide::Left, outcome: self.resolve_side(LegSide::Left, wardrobe, piece, base)? },
            LegResolution { side: LegSide::Right, outcome: self.resolve_side(LegSide::Right, wardrobe, piece, base)? },
        ])
    }

    /// Apply one typed editing command atomically; the original is unchanged.
    /// An unsupported descriptor remains explicit so a subsequent edit can
    /// supply the missing fields rather than silently fill from defaults.
    pub fn apply(&self, wardrobe: &Wardrobe, command: &EditCommand) -> Result<Self, String> {
        let (_, base) = self.bound_piece(wardrobe)?;
        let mut next = self.0.clone();
        let check = |side: LegSide| {
            side.in_scope(self.0.scope).then_some(()).ok_or("side is outside the piece scope")
        };
        match command {
            EditCommand::Set { side, edit } => {
                check(*side)?;
                edit.apply(&mut next.sides[side.index()]);
            }
            EditCommand::Restore { side, field } => {
                check(*side)?;
                next.sides[side.index()].restore(*field);
            }
            EditCommand::RestoreSide { side } => {
                check(*side)?;
                next.sides[side.index()] = SideEdits::inherit(*side);
            }
            EditCommand::Copy { from, to } | EditCommand::Mirror { from, to, .. } => {
                check(*from)?;
                check(*to)?;
                if from == to {
                    return Err("source and destination must be distinct sides".into());
                }
                let mut copied = next.sides[from.index()].clone();
                copied.side = *to;
                if let EditCommand::Mirror { convention: MirrorConvention::ReflectMaterialU, .. } = command {
                    let selected = match &copied.pattern {
                        Field::Disabled {} => None,
                        Field::Override { value } => Some(*value),
                        Field::Inherit {} => Some(PatternSpec::inherited(
                            legacy(base).ok_or("cannot mirror an unsupported inherited pattern")?.1
                        )),
                    };
                    if let Some(mut value) = selected {
                        value.u = value.u.reflected();
                        copied.pattern = Field::Override { value };
                    }
                }
                next.sides[to.index()] = copied;
            }
            EditCommand::Swap {} => {
                check(LegSide::Left)?;
                check(LegSide::Right)?;
                next.sides.swap(0, 1);
                next.sides[0].side = LegSide::Left;
                next.sides[1].side = LegSide::Right;
            }
        }
        let checked = Self::try_from(next)?;
        checked.resolve(wardrobe)?;
        Ok(checked)
    }
}
