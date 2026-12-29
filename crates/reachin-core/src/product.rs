//! Single-product exchange. Use the checked JSON entry points on [ProductDocument].
//! This module leaves the Recipe solver and its defaults unchanged.
use crate::{
    AccessoryItem, BuiltinMannequin, ExportProfile, ExternalBodyInput, GarmentClass,
    MannequinFinish, PoseParams, PosePreset, Recipe, SCHEMA_VERSION, StockingSilhouette,
    StyleParams, TextileParams, industrial::IndustrialSpec, layer_optics::LayerOptics,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub const PRODUCT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetRef {
    pub id: String,
    pub revision: u32,
}

impl AssetRef {
    pub(crate) fn has_valid_identity(&self) -> bool {
        !self.id.is_empty()
            && !self.id.chars().any(|c| c.is_whitespace() || c.is_control())
            && self.revision != 0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset<T> {
    pub key: AssetRef,
    pub data: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductDef {
    /// Human label carried by historical QA snapshots. Never used as an ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub garment_class: GarmentClass,
    pub material: AssetRef,
    pub knit: AssetRef,
    pub craft: AssetRef,
    pub rest_pattern: AssetRef,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WearInstance {
    pub product: AssetRef,
    pub body: AssetRef,
    pub pose: AssetRef,
    pub wear_state: AssetRef,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Material {
    Fabric(crate::fabric::Fabric),
    Legacy {
        industrial: Box<IndustrialSpec>,
        layer_optics: Vec<LayerOptics>,
        /// Import-only switch retained as provenance. It has no effect on Recipe.
        retired_filament_optics: Option<bool>,
    },
    SpunCotton {
        yarn_tex: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Knit {
    Legacy(TextileParams),
    Plain {},
    Terry { pile_height_mm: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Craft {
    Legacy { accessories: Vec<AccessoryItem> },
    SeamedToe {},
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RestPattern {
    /// Legacy relaxed measurements stay in IndustrialSpec.
    Legacy(StockingSilhouette),
    Nominal {
        length_mm: f64,
        circumference_mm: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub mannequin: BuiltinMannequin,
    pub use_cc0_mannequin: bool,
    pub mesh_path: Option<String>,
    pub mesh_required: bool,
    pub input: Option<ExternalBodyInput>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub preset: PosePreset,
    pub knee_bend: f32,
    pub hip_shift: f32,
    pub heel_arch: f32,
    pub animate_walk: bool,
    pub transition_duration: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WearState {
    Legacy {},
    Positioned { height_mm: f64, twist_deg: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub style: StyleParams,
    pub mannequin_finish: MannequinFinish,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProductDocument {
    pub version: u32,
    pub product: Asset<ProductDef>,
    pub instance: Asset<WearInstance>,
    pub material: Asset<Material>,
    pub knit: Asset<Knit>,
    pub craft: Asset<Craft>,
    pub rest_pattern: Asset<RestPattern>,
    pub body: Asset<Body>,
    pub pose: Asset<Pose>,
    pub wear_state: Asset<WearState>,
    pub scene: Scene,
    pub export: ExportProfile,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ProductDocument", deny_unknown_fields)]
struct Wire {
    version: u32,
    product: Asset<ProductDef>,
    instance: Asset<WearInstance>,
    material: Asset<Material>,
    knit: Asset<Knit>,
    craft: Asset<Craft>,
    rest_pattern: Asset<RestPattern>,
    body: Asset<Body>,
    pose: Asset<Pose>,
    wear_state: Asset<WearState>,
    scene: Scene,
    export: ExportProfile,
}

/// Derived from validated input, never a claim of host or solver support.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub product_version: u32,
    pub legacy_recipe_roundtrip: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub typed_fabric: bool,
    pub nominal_plain_cotton: bool,
    pub nominal_terry: bool,
}

// Keep direct serde use as strict as the convenience JSON API. The remote
// derive supplies the wire representation without exposing an unchecked reader.
impl<'de> Deserialize<'de> for ProductDocument {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let UniqueJson(source) = UniqueJson::deserialize(input)?;
        let doc = Wire::deserialize(&source).map_err(D::Error::custom)?;
        // Serializing for the field check also validates the reference graph.
        check_fields(&source, &doc).map_err(D::Error::custom)?;
        Ok(doc)
    }
}

impl Serialize for ProductDocument {
    fn serialize<S: serde::Serializer>(&self, output: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(serde::ser::Error::custom)?;
        Wire::serialize(self, output)
    }
}

impl ProductDocument {
    pub fn validate(&self) -> Result<Capabilities, String> {
        if self.version != PRODUCT_VERSION {
            return Err(format!("unsupported product version {}", self.version));
        }
        let mut ids = HashSet::new();
        let product = &self.product.data;
        let instance = &self.instance.data;
        for (name, key, reference) in [
            ("instance", &self.instance.key, None),
            ("product", &self.product.key, Some(&instance.product)),
            ("material", &self.material.key, Some(&product.material)),
            ("knit", &self.knit.key, Some(&product.knit)),
            ("craft", &self.craft.key, Some(&product.craft)),
            (
                "rest_pattern",
                &self.rest_pattern.key,
                Some(&product.rest_pattern),
            ),
            ("body", &self.body.key, Some(&instance.body)),
            ("pose", &self.pose.key, Some(&instance.pose)),
            (
                "wear_state",
                &self.wear_state.key,
                Some(&instance.wear_state),
            ),
        ] {
            if !key.has_valid_identity() {
                return Err(format!("invalid {name} identity or revision"));
            }
            if !ids.insert(&key.id) {
                return Err(format!("duplicate asset id {}", key.id));
            }
            if reference.is_some_and(|r| r != key) {
                return Err(format!("unresolved {name} reference, expected {key:?}"));
            }
        }
        let pose = &self.pose.data;
        if ![
            pose.knee_bend,
            pose.hip_shift,
            pose.heel_arch,
            pose.transition_duration,
        ]
        .iter()
        .all(|v| v.is_finite())
            || pose.transition_duration < 0.0
        {
            return Err("invalid pose values".into());
        }
        let positive = |n: f64| n.is_finite() && n > 0.0;
        match (
            &self.material.data,
            &self.knit.data,
            &self.craft.data,
            &self.rest_pattern.data,
            &self.wear_state.data,
        ) {
            (
                Material::Legacy {
                    industrial,
                    layer_optics,
                    ..
                },
                Knit::Legacy(_),
                Craft::Legacy { .. },
                RestPattern::Legacy(_),
                WearState::Legacy {},
            ) => {
                industrial.validate()?;
                crate::layer_optics::validate(industrial, layer_optics)?;
            }
            (
                material @ (Material::SpunCotton { .. } | Material::Fabric(_)),
                Knit::Plain {} | Knit::Terry { .. },
                Craft::SeamedToe {},
                RestPattern::Nominal {
                    length_mm,
                    circumference_mm,
                },
                WearState::Positioned {
                    height_mm,
                    twist_deg,
                },
            ) if product.garment_class == GarmentClass::Stocking => {
                if let Material::Fabric(fabric) = material {
                    let pile = fabric
                        .uses()
                        .iter()
                        .any(|u| u.role == crate::fabric::Role::Pile);
                    if pile != matches!(self.knit.data, Knit::Terry { .. }) {
                        return Err("pile yarn requires terry knit and vice versa".into());
                    }
                }
                if matches!(material, Material::SpunCotton { yarn_tex } if !positive(*yarn_tex))
                    || !positive(*length_mm)
                    || !positive(*circumference_mm)
                    || !height_mm.is_finite()
                    || *height_mm < 0.0
                    || !twist_deg.is_finite()
                    || matches!(self.knit.data, Knit::Terry { pile_height_mm } if !positive(pile_height_mm))
                {
                    return Err("invalid nominal dimensions, yarn count or wear state".into());
                }
            }
            _ => return Err("incompatible product and wear resources".into()),
        }
        // Direct Rust construction must obey the same field rules as JSON.
        // Use the raw wire type to avoid recursing through ProductDocument serde.
        let wire = Wire::serialize(self, serde_json::value::Serializer)
            .map_err(|error| format!("invalid product wire data: {error}"))?;
        let restored = Wire::deserialize(&wire)
            .map_err(|error| format!("invalid product wire data: {error}"))?;
        if &restored != self {
            return Err("lossy product wire data".into());
        }
        Ok(Capabilities {
            product_version: PRODUCT_VERSION,
            legacy_recipe_roundtrip: matches!(self.knit.data, Knit::Legacy(_)),
            typed_fabric: matches!(self.material.data, Material::Fabric(_)),
            nominal_plain_cotton: matches!(self.material.data, Material::SpunCotton { .. })
                && matches!(self.knit.data, Knit::Plain {}),
            nominal_terry: matches!(self.knit.data, Knit::Terry { .. }),
        })
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if serde_json::from_str::<Self>(&json).map_err(|e| e.to_string())? != *self {
            return Err("lossy product serialization".into());
        }
        Ok(json)
    }

    /// Assign a caller-owned stable namespace, independent of paths and parameter values.
    pub fn migrate_json(namespace: &str, json: &str) -> Result<Self, String> {
        let recipe = Recipe::from_json(json).map_err(|e| format!("legacy Recipe: {e}"))?;
        let UniqueJson(source) = serde_json::from_str(json).map_err(|e| e.to_string())?;
        check_fields(&source, &recipe)?;
        let mut doc = Self::from_recipe(namespace, recipe)?;
        doc.product.data.name = source["name"].as_str().map(str::to_owned);
        if let Material::Legacy {
            retired_filament_optics,
            ..
        } = &mut doc.material.data
        {
            *retired_filament_optics = source["industrial"]["filament_optics"].as_bool();
        }
        Ok(doc)
    }

    pub fn from_recipe(namespace: &str, recipe: Recipe) -> Result<Self, String> {
        if namespace.is_empty() {
            return Err("empty migration namespace".into());
        }
        if recipe.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "unsupported Recipe version {}",
                recipe.schema_version
            ));
        }
        let key = |role: &str| AssetRef {
            id: format!("{namespace}/{role}"),
            revision: 1,
        };
        let pose = recipe.pose;
        let doc = Self {
            version: PRODUCT_VERSION,
            product: Asset {
                key: key("product"),
                data: ProductDef {
                    name: None,
                    garment_class: recipe.garment_class,
                    material: key("material"),
                    knit: key("knit"),
                    craft: key("craft"),
                    rest_pattern: key("rest_pattern"),
                },
            },
            instance: Asset {
                key: key("instance"),
                data: WearInstance {
                    product: key("product"),
                    body: key("body"),
                    pose: key("pose"),
                    wear_state: key("wear_state"),
                },
            },
            material: Asset {
                key: key("material"),
                data: Material::Legacy {
                    industrial: Box::new(recipe.industrial),
                    layer_optics: recipe.layer_optics,
                    retired_filament_optics: None,
                },
            },
            knit: Asset {
                key: key("knit"),
                data: Knit::Legacy(recipe.textile),
            },
            craft: Asset {
                key: key("craft"),
                data: Craft::Legacy {
                    accessories: recipe.accessories,
                },
            },
            rest_pattern: Asset {
                key: key("rest_pattern"),
                data: RestPattern::Legacy(recipe.silhouette),
            },
            body: Asset {
                key: key("body"),
                data: Body {
                    mannequin: pose.mannequin,
                    use_cc0_mannequin: pose.use_cc0_mannequin,
                    mesh_path: recipe.body_mesh_path,
                    mesh_required: recipe.body_mesh_required,
                    input: recipe.body_input,
                },
            },
            pose: Asset {
                key: key("pose"),
                data: Pose {
                    preset: pose.preset,
                    knee_bend: pose.knee_bend,
                    hip_shift: pose.hip_shift,
                    heel_arch: pose.heel_arch,
                    animate_walk: pose.animate_walk,
                    transition_duration: pose.transition_duration,
                },
            },
            wear_state: Asset {
                key: key("wear_state"),
                data: WearState::Legacy {},
            },
            scene: Scene {
                style: recipe.style,
                mannequin_finish: pose.mannequin_finish,
            },
            export: recipe.export,
        };
        doc.validate()?;
        Ok(doc)
    }

    /// Export a legacy snapshot including the QA label and import-only fields
    /// that the solver's Recipe serializer cannot carry.
    pub fn to_recipe_json(&self) -> Result<String, String> {
        let recipe = self.clone().into_recipe()?;
        let mut value: Value =
            serde_json::from_str(&recipe.to_json_pretty().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if let Some(name) = &self.product.data.name {
            value["name"] = name.as_str().into();
        }
        if let Material::Legacy {
            retired_filament_optics: Some(flag),
            ..
        } = self.material.data
        {
            value["industrial"]["filament_optics"] = flag.into();
        }
        value["pose"]["use_cc0_mannequin"] = self.body.data.use_cc0_mannequin.into();
        let json = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
        if Recipe::from_json(&json).map_err(|e| e.to_string())? != recipe {
            return Err("lossy legacy serialization".into());
        }
        Ok(json)
    }

    /// Return only the legacy solver input. For metadata use [Self::to_recipe_json].
    pub fn into_recipe(self) -> Result<Recipe, String> {
        self.validate()?;
        let (
            Material::Legacy {
                industrial,
                layer_optics,
                ..
            },
            Knit::Legacy(textile),
            Craft::Legacy { accessories },
            RestPattern::Legacy(silhouette),
        ) = (
            self.material.data,
            self.knit.data,
            self.craft.data,
            self.rest_pattern.data,
        )
        else {
            return Err("unsupported product for legacy Recipe".into());
        };
        let body = self.body.data;
        let pose = self.pose.data;
        Ok(Recipe {
            schema_version: SCHEMA_VERSION.into(),
            garment_class: self.product.data.garment_class,
            silhouette,
            textile,
            industrial: *industrial,
            layer_optics,
            style: self.scene.style,
            export: self.export,
            body_mesh_path: body.mesh_path,
            body_mesh_required: body.mesh_required,
            body_input: body.input,
            pose: PoseParams {
                preset: pose.preset,
                knee_bend: pose.knee_bend,
                hip_shift: pose.hip_shift,
                heel_arch: pose.heel_arch,
                animate_walk: pose.animate_walk,
                transition_duration: pose.transition_duration,
                mannequin_finish: self.scene.mannequin_finish,
                mannequin: body.mannequin,
                use_cc0_mannequin: body.use_cc0_mannequin,
            },
            accessories,
        })
    }
}

// Some nested Recipe types intentionally ignore extra keys. Compare their source
// keys to the serialized shape without making the existing Recipe reader stricter.
// Only known serde omissions and explicitly migrated metadata may disappear.
fn check_fields(source: &Value, parsed: &impl Serialize) -> Result<(), String> {
    let output = serde_json::to_value(parsed).map_err(|e| e.to_string())?;
    check_keys(source, &output, "")
}

fn check_keys(input: &Value, output: &Value, path: &str) -> Result<(), String> {
    match input {
        Value::Object(map) => {
            for (key, value) in map {
                let field = format!("{path}/{key}");
                if let Some(next) = output.get(key) {
                    check_keys(value, next, &field)?;
                } else if !known_omission(path, key, value) {
                    return Err(format!("unrecognized or lost field {field}"));
                }
            }
        }
        Value::Array(values) => {
            let Some(items) = output.as_array() else {
                return Err(format!("unexpected positional array at {path}"));
            };
            if values.len() != items.len() {
                return Err(format!("changed array length at {path}"));
            }
            for (i, (value, next)) in values.iter().zip(items).enumerate() {
                check_keys(value, next, &format!("{path}/{i}"))?;
            }
        }
        Value::Number(_) if output.is_null() => return Err(format!("non-finite number at {path}")),
        _ => {}
    }
    Ok(())
}

fn known_omission(path: &str, key: &str, value: &Value) -> bool {
    match (path, key) {
        ("", "name") => value.is_string(),
        ("", "body_mesh_required" | "body_input" | "layer_optics" | "accessories")
        | ("/pose", "use_cc0_mannequin")
        | ("/industrial", "filament_optics")
        | (
            "/style" | "/scene/style",
            "macro_dof" | "bloom_strength" | "flyaway_fuzz" | "env_hdri_rotation_deg",
        )
        | (
            "/export",
            "optics_v1"
            | "gltf_weighted_sheen"
            | "require_style_topology"
            | "display_scene"
            | "fit_basis"
            | "render_triangle_budget",
        )
        | (
            "/textile" | "/knit/data/legacy",
            "coat_weight_override"
            | "coat_roughness_override"
            | "anisotropy_override"
            | "axis_rotation_override"
            | "micro_normal_override"
            | "roughness_variation_override"
            | "specular_weight_override"
            | "specular_roughness_override",
        ) => true,
        ("/style" | "/scene/style", "env_hdri_exposure") => value.as_f64() == Some(1.0),
        // These structures already use deny_unknown_fields. Explicit nulls are
        // valid for their optional fields and are omitted when serialized.
        ("/industrial" | "/material/data/legacy/industrial", _) => value.is_null(),
        (_, _) if value.is_null() => {
            let (parent, index) = path.rsplit_once('/').unwrap_or_default();
            index.parse::<usize>().is_ok()
                && matches!(
                    (parent, key),
                    ("/layer_optics" | "/material/data/legacy/layer_optics", _)
                        | (
                            "/accessories" | "/craft/data/legacy/accessories",
                            "hardware_material"
                        )
                )
        }
        _ => false,
    }
}

// Recipe's pre-industrial and retired-switch migrations parse through Value,
// whose map normally keeps only the last duplicate. Inspect original JSON,
// including keys in arrays and keys spelled with Unicode escapes.
pub(crate) struct UniqueJson(pub(crate) Value);

impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, SeqAccess, Visitor};
        struct Reader;

        impl<'de> Visitor<'de> for Reader {
            type Value = UniqueJson;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON with unique object keys")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UniqueJson, A::Error> {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(A::Error::custom(format!("duplicate field {key}")));
                    }
                    fields.insert(key, map.next_value::<UniqueJson>()?.0);
                }
                Ok(UniqueJson(Value::Object(fields)))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UniqueJson, A::Error> {
                let mut items = Vec::new();
                while let Some(UniqueJson(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(UniqueJson(Value::Array(items)))
            }
            fn visit_bool<E>(self, v: bool) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_unit<E>(self) -> Result<UniqueJson, E> {
                Ok(UniqueJson(Value::Null))
            }
            fn visit_str<E>(self, v: &str) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_f64<E>(self, v: f64) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
        }
        deserializer.deserialize_any(Reader)
    }
}
