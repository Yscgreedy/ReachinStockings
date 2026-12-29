use super::*;

#[test]
fn initial_cut_defaults_depend_on_selected_body_without_rewriting_authored_bounds() {
    let mut bundled = Recipe::default();
    let nominal = Recipe::with_nominal_default_cut();
    assert_eq!(bundled.silhouette.s_end, 0.66);
    assert_eq!(nominal.silhouette.s_end, 0.78);
    bundled.silhouette.s_end = nominal.silhouette.s_end;
    assert_eq!(bundled, nominal);

    for (cut, bundled_end, nominal_end) in [
        (CutType::Ankle, 0.24, 0.24),
        (CutType::KneeHigh, 0.48, 0.48),
        (CutType::OverKnee, 0.62, 0.62),
        (CutType::ThighHigh, 0.66, 0.78),
        (CutType::Pantyhose, 0.90, 1.0),
    ] {
        assert_eq!(bundled.default_s_end_for_cut(cut), bundled_end);
        for m in BuiltinMannequin::ALL {
            let mut variant = bundled.clone();
            variant.pose.mannequin = m;
            assert_eq!(variant.default_s_end_for_cut(cut), bundled_end);
        }
        let mut external = bundled.clone();
        external.body_mesh_path = Some("custom.obj".into());
        assert_eq!(external.default_s_end_for_cut(cut), nominal_end);
        let mut requires_external = bundled.clone();
        requires_external.body_mesh_required = true;
        assert_eq!(requires_external.default_s_end_for_cut(cut), nominal_end);
        let mut configured_missing = bundled.clone();
        configured_missing.body_input = Some(ExternalBodyInput {
            orientation: BodyInputOrientation::ZUpPositiveY,
            units: BodyInputUnits::Mm,
        });
        assert_eq!(configured_missing.default_s_end_for_cut(cut), nominal_end);
    }
    for (cut, end) in [(CutType::ThighHigh, 0.78), (CutType::Pantyhose, 1.0)] {
        bundled.silhouette.cut_type = cut;
        bundled.silhouette.s_end = end;
        let saved = bundled.to_json_pretty().unwrap();
        let mut loaded = Recipe::from_json(&saved).unwrap();
        loaded.sanitize();
        assert_eq!(loaded, bundled);
    }
}

#[test]
fn explicit_body_input_is_opt_in_and_a_complete_pair() {
    let mut recipe = Recipe::default();
    let old = serde_json::to_value(&recipe).unwrap();
    assert!(old.get("body_input").is_none());
    assert!(Recipe::from_json(&old.to_string()).unwrap().body_input.is_none());

    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::ZUpPositiveY,
        units: BodyInputUnits::Mm,
    });
    let saved = serde_json::to_value(&recipe).unwrap();
    assert_eq!(saved["body_input"], serde_json::json!({
        "orientation": "z_up_positive_y", "units": "mm"
    }));
    assert_eq!(Recipe::from_json(&saved.to_string()).unwrap(), recipe);
    for invalid in [
        serde_json::json!({"orientation": "z_up_positive_y"}),
        serde_json::json!({"orientation": "left_handed", "units": "mm"}),
        serde_json::json!({"orientation": "z_up_positive_y", "units": "inches"}),
        serde_json::json!({"orientation": "z_up_positive_y", "units": "mm", "mirror": true}),
    ] {
        let mut malformed = saved.clone();
        malformed["body_input"] = invalid;
        assert!(Recipe::from_json(&malformed.to_string()).is_err());
    }
}

#[test]
fn clearing_legacy_decoration_preserves_construction_and_dye() {
    let mut plain = Recipe::default();
    plain.textile.weave_type = WeaveType::Fishnet;
    plain.textile.top_color = Some([0.5, 0.2, 0.1]);
    plain.textile.pattern_scale = 1.25;
    plain.textile.pattern_opacity = 0.7;
    plain.textile.damage_seed = 17;

    let mut decorated = plain.clone();
    decorated.silhouette.lace_welt = true;
    decorated.silhouette.back_seam = true;
    decorated.textile.pattern = PatternType::TopStripes;
    decorated.textile.pattern_color = Some([0.8, 0.3, 0.1]);
    decorated.textile.damage_runs = 0.42;

    let saved = decorated.to_json_pretty().unwrap();
    let mut loaded = Recipe::from_json(&saved).unwrap();
    loaded.sanitize();
    assert_eq!(loaded, decorated);
    assert!(loaded.has_legacy_decoration());
    loaded.clear_legacy_decoration();
    assert_eq!(loaded, plain);
    assert!(!loaded.has_legacy_decoration());
}

#[test]
fn coverage_editing_keeps_edges_independent_and_open_toe_floor() {
    let mut s = StockingSilhouette::default();
    assert_eq!(s.coverage_bounds(), [0.0, 0.78]);
    s.set_coverage_start(1.0);
    assert!((s.s_start - 0.70).abs() < 1e-6);
    assert_eq!(s.s_end, 0.78);
    s.set_coverage_end(0.0);
    assert!((s.s_end - 0.78).abs() < 1e-6);
    assert!((s.s_start - 0.70).abs() < 1e-6);

    s.open_toe = true;
    s.set_coverage_start(0.0);
    assert_eq!(s.s_start, 0.0);
    assert_eq!(s.coverage_bounds()[0], 0.065);
    s.set_coverage_end(0.0);
    assert_eq!(s.coverage_bounds(), [0.065, 0.08]);
    assert_eq!(s.coverage_start_edit_bounds(), [0.065, 0.065]);
    s.set_coverage_start(0.85);
    assert_eq!(s.s_start, 0.0);
    assert_eq!(s.coverage_bounds(), [0.065, 0.08]);

    s.set_coverage_end(0.6);
    s.set_coverage_start(0.25);
    assert_eq!(s.coverage_bounds(), [0.25, 0.6]);
    assert_eq!(s.coverage_end_edit_bounds(), [0.25_f32 + 0.08, 1.0]);
    s.set_coverage_end(0.1);
    assert_eq!(s.coverage_bounds(), [0.25, 0.25_f32 + 0.08]);
}

#[test]
fn open_toe_floor_allows_shorter_upper_edge_without_moving_visible_lower() {
    for latent in [0.05_f32, 0.065] {
        let mut recipe = Recipe::default();
        recipe.silhouette.open_toe = true;
        recipe.silhouette.s_start = latent;
        recipe.silhouette.s_end = 0.4;
        recipe.sanitize();
        let sil = &mut recipe.silhouette;
        assert_eq!(sil.coverage_end_edit_bounds(), [0.08, 1.0]);
        sil.set_coverage_end(0.3);
        assert_eq!(sil.s_start, latent);
        sil.set_coverage_end(0.11);
        assert!(sil.s_start < latent);
        assert!(sil.s_start + 0.08 <= 0.11);
        recipe.sanitize();
        assert_eq!(recipe.silhouette.coverage_bounds(), [0.065, 0.11]);
        recipe.silhouette.set_coverage_end(0.08);
        recipe.sanitize();
        assert_eq!(recipe.silhouette.s_start, 0.0);
        assert_eq!(recipe.silhouette.coverage_bounds(), [0.065, 0.08]);
        recipe.silhouette.open_toe = false;
        recipe.sanitize();
        assert_eq!(recipe.silhouette.coverage_bounds(), [0.0, 0.08]);
    }
}

#[test]
fn legacy_textile_defaults_and_custom_dyes() {
    let mut json = serde_json::to_value(Recipe::default()).unwrap();
    for key in [
        "top_color",
        "pattern_color",
        "fiber_relief",
        "yarn_variation",
    ] {
        json["textile"].as_object_mut().unwrap().remove(key);
    }
    let mut r: Recipe = serde_json::from_value(json).unwrap();
    assert_eq!(r, Recipe::default());
    r.textile.top_color = Some([-0.2, 0.4, 1.2]);
    r.textile.pattern_color = Some([0.5, 0.8, 0.1]);
    r.textile.fiber_relief = 3.0;
    r.textile.yarn_variation = -1.0;
    r.sanitize();
    assert_eq!(r.textile.top_color, Some([0.0, 0.4, 1.0]));
    assert_eq!(r.textile.fiber_relief, 2.0);
    assert_eq!(r.textile.yarn_variation, 0.0);
    assert_eq!(Recipe::from_json(&r.to_json_pretty().unwrap()).unwrap(), r);
}

#[test]
fn coat_override_absent_and_null_follow_auto_and_explicit_weights_roundtrip() {
    let recipe = Recipe::default();
    let legacy = recipe.to_json_pretty().unwrap();
    assert!(!legacy.contains("coat_weight_override"));
    let with_weight = |value: &str| {
        legacy.replace(
            "\"textile\": {",
            &format!("\"textile\": {{\n    \"coat_weight_override\": {value},"),
        )
    };
    let auto = Recipe::from_json(&with_weight("null")).unwrap();
    assert_eq!(auto, recipe);
    assert_eq!(auto.to_json_pretty().unwrap(), legacy);
    for weight in [0.0_f32, 0.25, 0.5, 1.0, 0.123_456_79] {
        let explicit = Recipe::from_json(&with_weight(&weight.to_string())).unwrap();
        assert_eq!(explicit.textile.coat_weight_override, Some(weight));
        assert_eq!(
            Recipe::from_json(&explicit.to_json_pretty().unwrap()).unwrap(),
            explicit
        );
    }
    for invalid in ["-0.01", "1.01", "1e999", "\"auto\"", "false", "[]"] {
        assert!(Recipe::from_json(&with_weight(invalid)).is_err(), "{invalid}");
    }

    let mut programmatic = recipe;
    for (weight, expected) in [
        (-0.25, Some(0.0)),
        (1.25, Some(1.0)),
        (f32::NAN, None),
        (f32::INFINITY, None),
        (f32::NEG_INFINITY, None),
    ] {
        programmatic.textile.coat_weight_override = Some(weight);
        programmatic.sanitize();
        assert_eq!(programmatic.textile.coat_weight_override, expected);
    }
}

#[test]
fn specular_roughness_override_preserves_auto_and_explicit_zero() {
    let recipe = Recipe::default();
    let legacy = recipe.to_json_pretty().unwrap();
    assert!(!legacy.contains("specular_roughness_override"));
    let with_roughness = |value: &str| {
        legacy.replace(
            "\"textile\": {",
            &format!("\"textile\": {{\n    \"specular_roughness_override\": {value},"),
        )
    };
    let auto = Recipe::from_json(&with_roughness("null")).unwrap();
    assert_eq!(auto, recipe);
    assert_eq!(auto.to_json_pretty().unwrap(), legacy);

    for value in [0.0_f32, 0.2, 0.5, 0.8, 1.0] {
        let edited = Recipe::from_json(&with_roughness(&value.to_string())).unwrap();
        let mut expected = recipe.clone();
        expected.textile.specular_roughness_override = Some(value);
        assert_eq!(edited, expected);
        assert_eq!(
            Recipe::from_json(&edited.to_json_pretty().unwrap()).unwrap(),
            edited,
        );
    }
    for value in ["-0.000000001", "1.000000001", "1e999", "\"0.5\"", "true", "[]"] {
        assert!(Recipe::from_json(&with_roughness(value)).is_err(), "{value}");
    }

    let mut edited = recipe;
    for (raw, expected) in [
        (-0.25, Some(0.0)),
        (1.25, Some(1.0)),
        (f32::NAN, None),
        (f32::INFINITY, None),
        (f32::NEG_INFINITY, None),
    ] {
        edited.textile.specular_roughness_override = Some(raw);
        edited.sanitize();
        assert_eq!(edited.textile.specular_roughness_override, expected);
    }
}

#[test]
fn specular_weight_override_preserves_auto_and_explicit_zero() {
    let recipe = Recipe::default();
    let legacy = recipe.to_json_pretty().unwrap();
    assert!(!legacy.contains("specular_weight_override"));
    let with_weight = |value: &str| {
        legacy.replace(
            "\"textile\": {",
            &format!("\"textile\": {{\n    \"specular_weight_override\": {value},"),
        )
    };
    let auto = Recipe::from_json(&with_weight("null")).unwrap();
    assert_eq!(auto, recipe);
    assert_eq!(auto.to_json_pretty().unwrap(), legacy);

    for value in [0.0_f32, 0.25, 0.5, 1.0] {
        let edited = Recipe::from_json(&with_weight(&value.to_string())).unwrap();
        let mut expected = recipe.clone();
        expected.textile.specular_weight_override = Some(value);
        assert_eq!(edited, expected);
        assert_eq!(Recipe::from_json(&edited.to_json_pretty().unwrap()).unwrap(), edited);
    }
    for invalid in ["-0.000000001", "1.000000001", "1e999", "\"0.5\"", "true", "[]"] {
        assert!(Recipe::from_json(&with_weight(invalid)).is_err(), "{invalid}");
    }
    let mut edited = recipe;
    for (raw, expected) in [
        (-0.25, Some(0.0)),
        (1.25, Some(1.0)),
        (f32::NAN, None),
        (f32::INFINITY, None),
        (f32::NEG_INFINITY, None),
    ] {
        edited.textile.specular_weight_override = Some(raw);
        edited.sanitize();
        assert_eq!(edited.textile.specular_weight_override, expected);
    }
}

#[test]
fn highlight_overrides_preserve_auto_zero_and_range() {
    let legacy = Recipe::default().to_json_pretty().unwrap();
    for key in [
        "anisotropy_override",
        "axis_rotation_override",
        "micro_normal_override",
        "roughness_variation_override",
    ] {
        assert!(!legacy.contains(key));
        let parse = |v: &str| {
            Recipe::from_json(&legacy.replace(
                r#""textile": {"#,
                &format!(r#""textile": {{ "{key}": {v},"#),
            ))
        };
        assert_eq!(parse("null").unwrap().to_json_pretty().unwrap(), legacy);
        for v in ["0", "0.25", "1"] {
            let r = parse(v).unwrap();
            let saved = r.to_json_pretty().unwrap();
            assert!(saved.contains(key));
            assert_eq!(Recipe::from_json(&saved).unwrap(), r);
        }
        for v in ["-0.01", "1.000000001", "true", "1e999", r#""0""#] {
            assert!(parse(v).is_err(), "{key} accepted {v}");
        }
    }
}

#[test]
fn coat_roughness_override_preserves_auto_and_explicit_zero() {
    let recipe = Recipe::default();
    let legacy = recipe.to_json_pretty().unwrap();
    assert!(!legacy.contains("coat_roughness_override"));
    let with_roughness = |value: &str| {
        legacy.replace(
            "\"textile\": {",
            &format!("\"textile\": {{\n    \"coat_roughness_override\": {value},"),
        )
    };
    let auto = Recipe::from_json(&with_roughness("null")).unwrap();
    assert_eq!(auto, recipe);
    assert_eq!(auto.to_json_pretty().unwrap(), legacy);
    for value in [0.0_f32, 0.2, 0.5, 0.8, 1.0] {
        let edited = Recipe::from_json(&with_roughness(&value.to_string())).unwrap();
        let mut expected = recipe.clone();
        expected.textile.coat_roughness_override = Some(value);
        assert_eq!(edited, expected);
        assert_eq!(Recipe::from_json(&edited.to_json_pretty().unwrap()).unwrap(), edited);
    }
    for invalid in ["-0.000000001", "1.000000001", "1e999", "\"0.5\"", "true", "[]"] {
        assert!(Recipe::from_json(&with_roughness(invalid)).is_err(), "{invalid}");
    }
    let mut edited = recipe;
    for (raw, expected) in [
        (-0.25, Some(0.0)),
        (1.25, Some(1.0)),
        (f32::NAN, None),
        (f32::INFINITY, None),
        (f32::NEG_INFINITY, None),
    ] {
        edited.textile.coat_roughness_override = Some(raw);
        edited.sanitize();
        assert_eq!(edited.textile.coat_roughness_override, expected);
    }
}

#[test]
fn stretch_controls_clamp_and_roundtrip_independently() {
    let mut r = Recipe::default();
    assert!(r.industrial.tension.as_ref().unwrap().contact);
    for (power, expected) in [(4.0, 3.0), (0.0, 0.2), (1.65, 1.65)] {
        r.textile.stretch_power = power;
        r.sanitize();
        assert_eq!(r.textile.stretch_power, expected);
        assert_eq!(Recipe::from_json(&r.to_json_pretty().unwrap()).unwrap(), r);
    }
}

#[test]
fn export_fit_basis_preserves_legacy_recipe_and_roundtrips_opt_in() {
    let mut recipe = Recipe::default();
    recipe.silhouette.thigh_squish = 0.38;
    let json = recipe.to_json_pretty().unwrap();
    assert!(!json.contains("fit_basis"));
    let legacy = Recipe::from_json(&json).unwrap();
    assert_eq!(legacy.export.fit_basis, ExportFitBasis::PreviewShape);
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    let json = recipe.to_json_pretty().unwrap();
    assert!(json.contains("target_neutral"));
    let decoded = Recipe::from_json(&json).unwrap();
    assert_eq!(decoded.export.fit_basis, ExportFitBasis::TargetNeutral);
    assert_eq!(decoded.silhouette.thigh_squish, 0.38);
}

#[test]
fn recipe_json_roundtrip() {
    let recipe = Recipe::default();
    let json = recipe.to_json_pretty().expect("serialize recipe");
    let decoded = Recipe::from_json(&json).expect("deserialize recipe");
    assert_eq!(recipe, decoded);
}

#[test]
fn old_recipes_import_into_the_unified_model() {
    use crate::industrial::IndustrialSpec;
    let mut v = serde_json::to_value(crate::find_preset("fishnet_thigh_high").unwrap()).unwrap();
    v["industrial"]["filament_optics"] = true.into();
    v["style"]["debug_view"] = "stretch_heatmap".into();
    let imported = Recipe::from_json(&v.to_string()).unwrap();
    assert!(!imported.to_json_pretty().unwrap().contains("filament_optics"));
    assert_eq!(IndustrialSpec::parse(&v["industrial"].to_string()).unwrap(), imported.industrial);
    v["industrial"]["unexpected"] = true.into();
    assert!(Recipe::from_json(&v.to_string()).is_err());
    v.as_object_mut().unwrap().remove("industrial");
    let imported = Recipe::from_json(&v.to_string()).unwrap();
    assert_eq!(imported.industrial, IndustrialSpec::for_weave_default(WeaveType::Fishnet));
}

#[test]
fn sync_denier_from_industrial_tracks_yarn_spec() {
    for id in [
        "sheer_20d_black",
        "anime_jk_overknee",
        "velvet_120d_matte",
        "fishnet_thigh_high",
        "ripped_fishnet_punk",
    ] {
        let mut r = crate::find_preset(id).unwrap();
        let expected = r.industrial.estimated_denier().unwrap();
        r.textile.denier = 5.0;
        r.sync_denier_from_industrial();
        assert!((r.textile.denier - expected).abs() < 1e-4, "{id}");
    }
}

#[test]
fn env_hdri_fields_default_omitted_and_sanitize_cleanly() {
    let mut r = crate::find_preset("sheer_20d_black").unwrap();
    let json = r.to_json_pretty().unwrap();
    assert!(!json.contains("env_hdri_path"));
    assert!(!json.contains("env_hdri_rotation_deg"));
    assert!(!json.contains("env_hdri_exposure"));

    r.style.env_hdri_rotation_deg = -45.0;
    r.style.env_hdri_exposure = 42.0;
    r.sanitize();
    assert!((r.style.env_hdri_rotation_deg - 315.0).abs() < 1e-4);
    assert!((r.style.env_hdri_exposure - 8.0).abs() < 1e-4);

    r.style.env_hdri_rotation_deg = 90.0;
    r.style.env_hdri_exposure = 1.5;
    let mut legacy_json: serde_json::Value =
        serde_json::from_str(&r.to_json_pretty().unwrap()).unwrap();
    // Older drafts may contain an environment path: ignore it rather than
    // retaining or opening a local file supplied by a recipe.
    legacy_json["style"]["env_hdri_path"] = serde_json::json!("studio/softbox.hdr");
    let roundtrip = Recipe::from_json(&legacy_json.to_string()).unwrap();
    assert!(!roundtrip.to_json_pretty().unwrap().contains("env_hdri_path"));
    assert!((roundtrip.style.env_hdri_rotation_deg - 90.0).abs() < 1e-4);
    assert!((roundtrip.style.env_hdri_exposure - 1.5).abs() < 1e-4);
}
