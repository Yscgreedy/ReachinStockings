//! Product V1 diagnostic adapter to the existing legacy stocking Recipe.
//! This layer resolves no body meshes, generates no assets and runs no host.
//! The optional CLI ProductDocument route can consume its checked input.
//! Existing Recipe entry points remain independent.
pub mod zones;

use crate::{
    BuiltinMannequin, GarmentClass, Recipe,
    product::{Capabilities, Craft, Knit, Material, ProductDocument, RestPattern, WearState},
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const COMPILER_VERSION: u32 = 1;
pub const FINGERPRINT_SCHEME: &str = "reachin.product-compiler.dependency.v1/sha256";

/// Availability of an input route, not a successful solver or host result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    LegacyInputAvailable,
    Unsupported,
    RequiresExternalBody,
    NotIntegrated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyBinding {
    Bundled {
        mannequin: BuiltinMannequin,
        manifest_id: &'static str,
    },
    ExternalUnresolved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCode {
    UnsupportedGarmentClass,
    UnsupportedMaterial,
    UnsupportedKnit,
    UnsupportedCraft,
    UnsupportedRestPattern,
    UnsupportedWearState,
    ExternalBodyRequired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    /// JSON Pointer into the ProductDocument, not an inference from its name.
    pub path: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HostCapabilities {
    pub cli_product_document: Capability,
    pub studio_product_document: Capability,
    pub blender_product_document: Capability,
    pub unreal_product_document: Capability,
}

/// Dependency identity diagnostics, not cache keys or evidence of rebuilt assets.
/// The material projection is the *unfitted* fabric input, not a baked texture,
/// geometry, material compile result or proof of material equivalence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DependencyFingerprints {
    pub scheme: &'static str,
    pub product_definition: String,
    pub material_structure: String,
    pub wear_binding: String,
    pub scene: String,
    pub export_options: String,
    pub complete_document: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CompilerReport {
    pub compiler_version: u32,
    pub document_capabilities: Capabilities,
    pub solver_input: Capability,
    pub geometry_input: Capability,
    pub material_input: Capability,
    pub body_binding: BodyBinding,
    pub hosts: HostCapabilities,
    pub dependencies: DependencyFingerprints,
    pub diagnostics: Vec<Diagnostic>,
}

/// A valid but unsupported product never contains a fallback Recipe.
#[derive(Clone, Debug, PartialEq)]
pub enum Compilation {
    Legacy {
        recipe: Box<Recipe>,
        report: CompilerReport,
    },
    Unsupported(CompilerReport),
}

impl Compilation {
    pub fn report(&self) -> &CompilerReport {
        match self {
            Self::Legacy { report, .. } | Self::Unsupported(report) => report,
        }
    }
}

/// Compile a checked ProductDocument into an unchanged legacy solver input.
/// Unsupported cases return a structured report; corrupt input returns an
/// error before fingerprints or solver capability are produced.
pub fn compile_product(document: &ProductDocument) -> Result<Compilation, String> {
    let document_capabilities = document
        .validate()
        .map_err(|error| format!("invalid ProductDocument: {error}"))?;

    let mut diagnostics = Vec::new();
    let mut require = |supported: bool, code, path| {
        if !supported {
            diagnostics.push(Diagnostic { code, path });
        }
    };
    require(
        document.product.data.garment_class == GarmentClass::Stocking,
        DiagnosticCode::UnsupportedGarmentClass,
        "/product/data/garment_class",
    );
    require(
        matches!(&document.material.data, Material::Legacy { .. }),
        DiagnosticCode::UnsupportedMaterial,
        "/material/data",
    );
    require(
        matches!(&document.knit.data, Knit::Legacy(_)),
        DiagnosticCode::UnsupportedKnit,
        "/knit/data",
    );
    require(
        matches!(&document.craft.data, Craft::Legacy { .. }),
        DiagnosticCode::UnsupportedCraft,
        "/craft/data",
    );
    require(
        matches!(&document.rest_pattern.data, RestPattern::Legacy(_)),
        DiagnosticCode::UnsupportedRestPattern,
        "/rest_pattern/data",
    );
    require(
        matches!(&document.wear_state.data, WearState::Legacy {}),
        DiagnosticCode::UnsupportedWearState,
        "/wear_state/data",
    );
    let design_supported = diagnostics.is_empty();
    let body = &document.body.data;
    // The legacy body selection resolves these external-input flags before any
    // bundled selection. The core-only adapter cannot resolve external meshes.
    let external = if body.mesh_path.is_some() {
        Some("/body/data/mesh_path")
    } else if body.mesh_required {
        Some("/body/data/mesh_required")
    } else if body.input.is_some() {
        Some("/body/data/input")
    } else {
        None
    };
    let body_binding = if let Some(path) = external {
        diagnostics.push(Diagnostic {
            code: DiagnosticCode::ExternalBodyRequired,
            path,
        });
        BodyBinding::ExternalUnresolved
    } else {
        BodyBinding::Bundled {
            mannequin: body.mannequin,
            manifest_id: body.mannequin.id(),
        }
    };
    let solver_input = if !design_supported {
        Capability::Unsupported
    } else if external.is_some() {
        Capability::RequiresExternalBody
    } else {
        Capability::LegacyInputAvailable
    };
    let report = CompilerReport {
        compiler_version: COMPILER_VERSION,
        document_capabilities,
        solver_input,
        geometry_input: solver_input,
        material_input: if design_supported {
            Capability::LegacyInputAvailable
        } else {
            Capability::Unsupported
        },
        body_binding,
        hosts: HostCapabilities {
            cli_product_document: solver_input,
            studio_product_document: Capability::NotIntegrated,
            blender_product_document: Capability::NotIntegrated,
            unreal_product_document: Capability::NotIntegrated,
        },
        dependencies: fingerprints(document)?,
        diagnostics,
    };

    if solver_input == Capability::LegacyInputAvailable {
        // Do not sanitize, clamp, recompile materials, replace style, or
        // invent cotton/terry knit support by mapping it to old nylon presets.
        let recipe = document.clone().into_recipe()?;
        Ok(Compilation::Legacy {
            recipe: Box::new(recipe),
            report,
        })
    } else {
        Ok(Compilation::Unsupported(report))
    }
}

fn fingerprints(document: &ProductDocument) -> Result<DependencyFingerprints, String> {
    let product_definition = fingerprint(
        "product_definition",
        &(
            &document.product,
            &document.material,
            &document.knit,
            &document.craft,
            &document.rest_pattern,
        ),
    )?;

    let mut material = serde_json::to_value(&document.material.data)
        .map_err(|error| format!("material fingerprint: {error}"))?;
    if matches!(&document.material.data, Material::Legacy { .. }) {
        // Legacy IndustrialSpec mixes material parameters with relaxed garment
        // dimensions. Separate only these two explicit global dimensions and
        // the retired import-only flag from the material-structure diagnostic.
        // Product and complete-document hashes still include them. In
        // particular, baked strain/optical assets cannot key on this projection.
        let legacy = material["legacy"]
            .as_object_mut()
            .ok_or("unexpected legacy material wire shape")?;
        let industrial = legacy
            .get_mut("industrial")
            .and_then(Value::as_object_mut)
            .ok_or("unexpected industrial wire shape")?;
        for field in ["relaxed_length_mm", "relaxed_circumference_mm"] {
            if industrial.remove(field).is_none() {
                return Err(format!("missing legacy material dimension {field}"));
            }
        }
        legacy.remove("retired_filament_optics");
    }

    Ok(DependencyFingerprints {
        scheme: FINGERPRINT_SCHEME,
        product_definition,
        // Content identity intentionally excludes the material/knit asset
        // IDs and revisions so two different products can share a structure.
        material_structure: fingerprint("material_structure", &(material, &document.knit.data))?,
        wear_binding: fingerprint(
            "wear_binding",
            &(
                &document.instance,
                &document.body,
                &document.pose,
                &document.wear_state,
            ),
        )?,
        scene: fingerprint("scene", &document.scene)?,
        export_options: fingerprint("export_options", &document.export)?,
        complete_document: fingerprint("complete_document", document)?,
    })
}

fn sort_object_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            // Sort even if a downstream serde_json feature preserves insertion order.
            let sorted = map
                .into_iter()
                .map(|(key, value)| (key, sort_object_keys(value)))
                .collect::<BTreeMap<_, _>>();
            Value::Object(sorted.into_iter().collect())
        }
        Value::Array(values) => Value::Array(values.into_iter().map(sort_object_keys).collect()),
        scalar => scalar,
    }
}

pub(crate) fn fingerprint(domain: &str, value: &impl Serialize) -> Result<String, String> {
    let value = serde_json::to_value(value)
        .map_err(|error| format!("{domain} dependency serialization: {error}"))?;
    let bytes = serde_json::to_vec(&sort_object_keys(value))
        .map_err(|error| format!("{domain} dependency encoding: {error}"))?;
    let mut hash = Sha256::new();
    hash.update(FINGERPRINT_SCHEME.as_bytes());
    hash.update([0u8]);
    hash.update(domain.as_bytes());
    hash.update([0u8]);
    hash.update(bytes);
    let digest = hash.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fingerprint_orders_keys_but_preserves_array_order_and_domains() {
        let a = json!({"b": true, "a": [1, 2]});
        let b: Value = serde_json::from_str(r#"{"a":[1,2],"b":true}"#).unwrap();
        let digest = fingerprint("test", &a).unwrap();
        assert_eq!(digest, fingerprint("test", &b).unwrap());
        assert_ne!(digest, fingerprint("other", &a).unwrap());
        assert_ne!(digest, fingerprint("test", &json!({"a":[2,1],"b":true})).unwrap());
        assert_eq!(digest, "a9381e143e0f003f4fab5a2dd6268ad96b971d8747a28963f6923aa587ceccbd");
    }
}
