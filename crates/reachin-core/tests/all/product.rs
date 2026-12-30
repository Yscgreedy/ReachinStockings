use reachin_core::{
    DebugViewMode, PRESETS, PresetCutDefaults, Recipe, StyleParams, TextileParams, create_design,
    product::*,
};
use serde_json::{Value, json};

const PLAIN: &str = include_str!("../../../../validation/product-v1/plain-cotton.json");
const TERRY: &str = include_str!("../../../../validation/product-v1/thick-terry.json");
const BLACK: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");

fn roundtrip(doc: ProductDocument) -> ProductDocument {
    let restored = ProductDocument::from_json(&doc.to_json_pretty().unwrap()).unwrap();
    assert_eq!(restored, doc);
    restored
}

#[test]
fn every_design_keeps_its_recipe_and_default_cut() {
    for preset in PRESETS {
        for cut in [PresetCutDefaults::BundledCc0, PresetCutDefaults::Nominal] {
            let recipe = create_design(Some(preset.id), cut).unwrap();
            let doc = ProductDocument::from_recipe(preset.id, recipe.clone()).unwrap();
            assert!(doc.validate().unwrap().legacy_recipe_roundtrip);
            assert_eq!(roundtrip(doc).into_recipe().unwrap(), recipe);
        }
    }
}

#[test]
fn checked_in_recipes_migrate_without_changing_solver_input() {
    for input in [
        BLACK,
        include_str!("../../../../validation/asset-v1/mist-tangent97.rsk.json"),
        include_str!("../../../../validation/asset-v1/charcoal-tangent97.rsk.json"),
        include_str!("../../../../validation/comparison-v1/light_matte_sheer.rsk.json"),
        include_str!("../../../../validation/comparison-v1/narrow_gloss_sheer.rsk.json"),
        include_str!("../../../reachin-cli/tests/fixtures/explicit-legacy-decoration.rsk.json"),
    ] {
        let expected = Recipe::from_json(input).unwrap();
        let doc = ProductDocument::migrate_json("fixture", input).unwrap();
        let metadata: Value = serde_json::from_str(input).unwrap();
        assert_eq!(doc.product.data.name.as_deref(), metadata["name"].as_str());
        assert_eq!(
            ProductDocument::migrate_json("fixture", &doc.to_recipe_json().unwrap()).unwrap(),
            doc
        );
        let restored = roundtrip(doc).into_recipe().unwrap();
        assert_eq!(expected, restored);
        assert_eq!(
            expected.to_json_pretty().unwrap(),
            restored.to_json_pretty().unwrap()
        );
    }
}

#[test]
fn old_alias_defaults_and_retired_switch_are_handled_explicitly() {
    let mut source: Value = serde_json::from_str(BLACK).unwrap();
    source["style"]["debug_view"] = json!("stretch_heatmap");
    source["style"]["macro_dof"] = json!(0);
    source["pose"]["use_cc0_mannequin"] = json!(false);
    source["industrial"]["filament_optics"] = json!(true);
    source["accessories"] = json!([]);
    let doc = roundtrip(ProductDocument::migrate_json("old", &source.to_string()).unwrap());
    assert!(matches!(
        doc.material.data,
        Material::Legacy {
            retired_filament_optics: Some(true),
            ..
        }
    ));
    assert!(!doc.body.data.use_cc0_mannequin);
    assert_eq!(
        ProductDocument::migrate_json("old", &doc.to_recipe_json().unwrap()).unwrap(),
        doc
    );
    assert_eq!(doc.scene.style.debug_view, DebugViewMode::HoopStretch);
    source.as_object_mut().unwrap().remove("industrial");
    let doc = ProductDocument::migrate_json("old", &source.to_string()).unwrap();
    assert_eq!(
        roundtrip(doc).into_recipe().unwrap(),
        Recipe::from_json(&source.to_string()).unwrap()
    );
}

#[test]
fn nominal_examples_keep_all_fields_and_never_fall_back_to_legacy() {
    for (input, terry) in [(PLAIN, false), (TERRY, true)] {
        let doc = roundtrip(ProductDocument::from_json(input).unwrap());
        assert_eq!(
            serde_json::from_str::<Value>(&doc.to_json_pretty().unwrap()).unwrap(),
            serde_json::from_str::<Value>(input).unwrap()
        );
        let caps = doc.validate().unwrap();
        assert_eq!(caps.nominal_terry, terry);
        assert_eq!(caps.nominal_plain_cotton, !terry);
        assert!(!caps.legacy_recipe_roundtrip);
        assert!(doc.into_recipe().unwrap_err().contains("unsupported"));
    }
}

#[test]
fn no_silent_migration_or_exchange_losses() {
    for (path, key, bad) in [
        ("", "schema_version", json!("0.2.0")),
        ("/industrial", "version", json!(2)),
        ("/textile", "extra", Value::Null),
        ("/pose", "extra", json!(false)),
        ("/style", "env_hdri_exposure", json!(1.0000005)),
    ] {
        let mut source: Value = serde_json::from_str(BLACK).unwrap();
        source.pointer_mut(path).unwrap()[key] = bad;
        assert!(
            ProductDocument::migrate_json("invalid", &source.to_string()).is_err(),
            "{path}/{key}"
        );
    }
    let legacy = ProductDocument::migrate_json("legacy", BLACK).unwrap();
    for (input, path, key, bad) in [
        (PLAIN, "", "version", json!(2)),
        (PLAIN, "/body/key", "id", json!("plain-cotton/pose")),
        (PLAIN, "/instance/data/body", "revision", json!(2)),
        (PLAIN, "/instance/data/pose", "id", json!("missing")),
        (
            PLAIN,
            "/product/data/knit",
            "id",
            json!("plain-cotton/craft"),
        ),
        (PLAIN, "/material/data/spun_cotton", "yarn_tex", json!(0)),
        (TERRY, "/knit/data/terry", "pile_height_mm", json!(-1)),
        (TERRY, "/scene/style", "unknown", Value::Null),
        (TERRY, "/export", "unknown", json!(false)),
        (TERRY, "/product/data", "unknown", json!(false)),
        (
            &legacy.to_json_pretty().unwrap(),
            "/knit/data/legacy",
            "future",
            json!({}),
        ),
    ] {
        let mut source: Value = serde_json::from_str(input).unwrap();
        source.pointer_mut(path).unwrap()[key] = bad;
        assert!(
            ProductDocument::from_json(&source.to_string()).is_err(),
            "{path}/{key}"
        );
    }
    assert!(
        ProductDocument::from_json(&PLAIN.replacen(
            "\"version\": 1",
            "\"version\": 2, \"version\": 1",
            1
        ))
        .is_err()
    );
}

#[test]
fn ownership_and_revision_pinning_survive_rebinding() {
    let mut doc = ProductDocument::from_json(PLAIN).unwrap();
    let original = doc.clone();
    doc.body.key.revision += 1;
    doc.body.data.mesh_path = Some("alternate.obj".into());
    assert!(doc.validate().is_err());
    doc.instance.data.body = doc.body.key.clone();
    doc.pose.data.knee_bend = 0.3;
    doc.scene.style.macro_dof = 0.8;
    doc.export.macro_resolution = 1024;
    let changed = roundtrip(doc);
    assert_eq!(changed.product, original.product);
    assert_eq!(changed.rest_pattern, original.rest_pattern);
    assert_eq!(changed.material, original.material);
}

#[test]
fn legacy_fallback_does_not_swallow_duplicate_keys() {
    let mut source: Value = serde_json::from_str(BLACK).unwrap();
    source["industrial"]["filament_optics"] = json!(true);
    for remove in [false, true] {
        if remove {
            source.as_object_mut().unwrap().remove("industrial");
        }
        let bad = source
            .to_string()
            .replacen("\"denier\":", r#""d\u0065nier":42,"denier":"#, 1);
        assert!(
            ProductDocument::migrate_json("duplicate", &bad)
                .unwrap_err()
                .contains("duplicate field denier")
        );
    }
}

fn assert_rejects_invalid_legacy_edit(
    field: &str,
    edit: impl Fn(&mut TextileParams, &mut StyleParams),
) {
    let mut recipe = Recipe::default();
    let mut doc = ProductDocument::from_recipe("direct", recipe.clone()).unwrap();
    edit(&mut recipe.textile, &mut recipe.style);
    assert!(
        ProductDocument::from_recipe("direct", recipe).is_err(),
        "{field}"
    );

    let Knit::Legacy(textile) = &mut doc.knit.data else {
        panic!("expected a legacy textile");
    };
    edit(textile, &mut doc.scene.style);
    assert!(doc.validate().is_err(), "{field}");
    assert!(doc.clone().into_recipe().is_err(), "{field}");
    assert!(doc.to_recipe_json().is_err(), "{field}");
    assert!(serde_json::to_string(&doc).is_err(), "{field}");
    assert!(serde_json::to_value(&doc).is_err(), "{field}");
    assert!(doc.to_json_pretty().is_err(), "{field}");
}

#[test]
fn direct_legacy_edits_cannot_bypass_wire_validation() {
    assert_rejects_invalid_legacy_edit("denier NaN", |textile, _| {
        textile.denier = f32::NAN;
    });
    assert_rejects_invalid_legacy_edit("rim strength infinity", |_, style| {
        style.rim_strength = f32::INFINITY;
    });
    assert_rejects_invalid_legacy_edit("optional top color NaN", |textile, _| {
        textile.top_color = Some([0.1, f32::NAN, 0.3]);
    });
    assert_rejects_invalid_legacy_edit(
        "optional weight NaN would become None",
        |textile, _| {
            textile.specular_weight_override = Some(f32::NAN);
        },
    );
    assert_rejects_invalid_legacy_edit(
        "specular roughness outside the wire range",
        |textile, _| {
            textile.specular_roughness_override = Some(2.0);
        },
    );
    assert_rejects_invalid_legacy_edit(
        "specular weight outside the wire range",
        |textile, _| {
            textile.specular_weight_override = Some(2.0);
        },
    );
    assert_rejects_invalid_legacy_edit(
        "near-default exposure would be omitted",
        |_, style| {
            style.env_hdri_exposure = 1.0000005;
        },
    );
}

#[test]
fn json_wire_cannot_overflow_a_nested_f32() {
    let doc = ProductDocument::from_recipe("direct", Recipe::default()).unwrap();
    let mut wire = serde_json::to_value(doc).unwrap();
    wire["knit"]["data"]["legacy"]["denier"] = json!(1e40);
    assert!(ProductDocument::from_json(&wire.to_string()).is_err());
    assert!(serde_json::from_value::<ProductDocument>(wire).is_err());
}

#[test]
fn document_rejects_positional_arrays_in_place_of_nested_objects() {
    let mut wire: Value = serde_json::from_str(PLAIN).unwrap();
    let body_as_array = json!(["cc0_female_standard", true, null, false, null]);
    // Serde's struct derive can read a positional sequence; the versioned
    // document contract must require the JSON object shape instead.
    assert_eq!(
        serde_json::from_value::<Body>(body_as_array.clone()).unwrap(),
        serde_json::from_value::<Body>(wire["body"]["data"].clone()).unwrap()
    );
    wire["body"]["data"] = body_as_array;
    assert!(
        ProductDocument::from_json(&wire.to_string())
            .unwrap_err()
            .contains("unexpected positional array at /body/data")
    );
    assert!(serde_json::from_value::<ProductDocument>(wire).is_err());
}

#[test]
fn wire_validation_preserves_legacy_finite_values_and_override_bounds() {
    for overrides in [None, Some(0.0), Some(1.0)] {
        let mut recipe = Recipe::default();
        // The wire contract is not a slider clamp or a physical admissibility rule.
        recipe.textile.denier = f32::MAX;
        recipe.style.rim_strength = f32::from_bits(1);
        recipe.textile.specular_roughness_override = overrides;
        recipe.textile.specular_weight_override = overrides;
        recipe.textile.coat_roughness_override = overrides;
        recipe.textile.coat_weight_override = overrides;
        let doc = ProductDocument::from_recipe("direct", recipe.clone()).unwrap();
        assert!(doc.validate().unwrap().legacy_recipe_roundtrip);
        assert_eq!(
            serde_json::from_value::<ProductDocument>(serde_json::to_value(&doc).unwrap()).unwrap(),
            doc
        );
        assert_eq!(roundtrip(doc).into_recipe().unwrap(), recipe);
    }
}
