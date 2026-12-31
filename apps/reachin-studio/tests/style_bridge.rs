use reachin_core::{CutType, LightingPreset, PRESETS, PosePreset};
use reachin_studio::bridge::StudioBridge;
use serde_json::{Value, json};

fn serialized<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn style_bridge_commands_refusals_and_ui_meta_preserve_unrelated_state() {
    let key = "style-bridge-regression".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());

    bridge.set_camera_viewpoint(2);
    bridge.wear_dispatch(json!({"op": "select", "index": 1})).unwrap();
    let baseline = bridge.snapshot().unwrap();
    let camera_rev = bridge.camera_revision();
    let session = bridge.session_id();

    let expected_presets: Vec<Value> = PRESETS.iter().map(|p| json!(p.id)).collect();
    assert_eq!(baseline["style_ui"]["presets"].as_array().unwrap(), &expected_presets);
    assert_eq!(baseline["style_ui"]["has_welt"], json!(true));
    assert_eq!(baseline["style_ui"]["has_legacy_decoration"], json!(false));

    let invariant = |state: &Value, expected_industrial: &Value| {
        assert_eq!(state["wear"], baseline["wear"]);
        assert_eq!(state["active_camera"], baseline["active_camera"]);
        assert_eq!(state["recipe"]["industrial"], *expected_industrial);
        assert_eq!(bridge.camera_revision(), camera_rev);
        assert_eq!(bridge.session_id(), session);
    };

    let refuse = |command: Value| {
        let before = bridge.snapshot().unwrap();
        let rev = bridge.recipe_revision();
        assert!(
            bridge.style_dispatch(command.clone()).is_err(),
            "expected refusal for {command}"
        );
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), rev);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    for bad in [
        json!({"op": "apply_preset", "id": "unknown_preset"}),
        json!({"op": "apply_preset", "id": "sheer_20d_black", "extra": true}),
        json!({"op": "set_keep_accessories_on_preset", "keep": "yes"}),
        json!({"op": "clear_legacy_decoration", "force": true}),
        json!({"op": "set_cut", "cut": "not_a_cut"}),
        json!({"op": "set_coverage_start_fraction", "fraction": -0.01}),
        json!({"op": "set_coverage_start_fraction", "fraction": 1.01}),
        json!({"op": "set_coverage_start_fraction", "fraction": null}),
        json!({"op": "set_coverage_end_fraction", "fraction": -0.5}),
        json!({"op": "set_coverage_end_fraction", "fraction": 1.5}),
        json!({"op": "set_coverage_end_fraction", "fraction": "0.5"}),
        json!({"op": "set_thigh_squish", "value": -0.001}),
        json!({"op": "set_thigh_squish", "value": 1.001}),
        json!({"op": "set_thigh_squish", "value": f64::NAN}),
        json!({"op": "set_thigh_squish", "value": f64::INFINITY}),
        json!({"op": "set_welt_height", "value": 0.014}),
        json!({"op": "set_welt_height", "value": 0.141}),
        json!({"op": "set_welt_height", "value": null}),
        json!({"op": "set_open_toe", "enabled": 1}),
        json!({"op": "set_reinforced", "zone": "calf", "enabled": true}),
        json!({"op": "set_pose_preset", "preset": "flying"}),
        json!({"op": "set_animate_walk", "enabled": "true"}),
        json!({"op": "set_lighting", "lighting": "neon"}),
        json!({"op": "unknown_op"}),
    ] {
        refuse(bad);
    }

    // Cuts & StyleUiMeta coverage/welt derivation across all 5 cuts.
    let industrial_before = baseline["recipe"]["industrial"].clone();
    for cut in CutType::ALL {
        let res = bridge
            .style_dispatch(json!({"op": "set_cut", "cut": cut}))
            .unwrap();
        assert_eq!(res["recipe"]["silhouette"]["cut_type"], serialized(cut));
        assert_eq!(res["style_ui"]["has_welt"], json!(cut.has_welt()));
        let bounds = res["style_ui"]["coverage_bounds"].as_array().unwrap();
        let start_bounds = res["style_ui"]["coverage_start_edit_bounds"]
            .as_array()
            .unwrap();
        let end_bounds = res["style_ui"]["coverage_end_edit_bounds"]
            .as_array()
            .unwrap();
        assert!(bounds[0].as_f64().unwrap() < bounds[1].as_f64().unwrap());
        assert!(start_bounds[0].as_f64().unwrap() <= start_bounds[1].as_f64().unwrap());
        assert!(end_bounds[0].as_f64().unwrap() <= end_bounds[1].as_f64().unwrap());
        let sf = res["style_ui"]["coverage_start_fraction"].as_f64().unwrap();
        let ef = res["style_ui"]["coverage_end_fraction"].as_f64().unwrap();
        assert!((0.0..=1.0).contains(&sf));
        assert!((0.0..=1.0).contains(&ef));
        invariant(&res, &industrial_before);
    }

    // Return to thigh_high to test coverage fractions, welt controls, open_toe, reinforcements.
    bridge
        .style_dispatch(json!({"op": "set_cut", "cut": "thigh_high"}))
        .unwrap();

    let res = bridge
        .style_dispatch(json!({"op": "set_coverage_start_fraction", "fraction": 0.25}))
        .unwrap();
    assert!((res["style_ui"]["coverage_start_fraction"].as_f64().unwrap() - 0.25).abs() < 1e-4);
    invariant(&res, &industrial_before);

    let res = bridge
        .style_dispatch(json!({"op": "set_coverage_end_fraction", "fraction": 0.75}))
        .unwrap();
    assert!((res["style_ui"]["coverage_end_fraction"].as_f64().unwrap() - 0.75).abs() < 1e-4);
    invariant(&res, &industrial_before);

    let res = bridge
        .style_dispatch(json!({"op": "set_thigh_squish", "value": 0.62}))
        .unwrap();
    assert!((res["recipe"]["silhouette"]["thigh_squish"].as_f64().unwrap() - 0.62).abs() < 1e-5);
    invariant(&res, &industrial_before);

    let res = bridge
        .style_dispatch(json!({"op": "set_welt_height", "value": 0.095}))
        .unwrap();
    assert!((res["recipe"]["silhouette"]["welt_height"].as_f64().unwrap() - 0.095).abs() < 1e-5);
    invariant(&res, &industrial_before);

    let res = bridge
        .style_dispatch(json!({"op": "set_open_toe", "enabled": true}))
        .unwrap();
    assert_eq!(res["recipe"]["silhouette"]["open_toe"], json!(true));
    assert!(res["style_ui"]["coverage_bounds"][0].as_f64().unwrap() >= 0.065 - 1e-6);
    invariant(&res, &industrial_before);

    for (zone, field) in [
        ("toe", "reinforced_toe"),
        ("heel", "reinforced_heel"),
        ("gusset", "reinforced_gusset"),
    ] {
        for enabled in [false, true] {
            let res = bridge
                .style_dispatch(json!({"op": "set_reinforced", "zone": zone, "enabled": enabled}))
                .unwrap();
            assert_eq!(res["recipe"]["textile"][field], json!(enabled));
            invariant(&res, &industrial_before);
        }
    }

    // Pose presets, walk toggle, and lighting presets.
    let res = bridge
        .style_dispatch(json!({"op": "set_animate_walk", "enabled": true}))
        .unwrap();
    assert_eq!(res["recipe"]["pose"]["animate_walk"], json!(true));
    invariant(&res, &industrial_before);

    for preset in PosePreset::ALL {
        let res = bridge
            .style_dispatch(json!({"op": "set_pose_preset", "preset": preset}))
            .unwrap();
        assert_eq!(res["recipe"]["pose"]["preset"], serialized(preset));
        assert_eq!(res["recipe"]["pose"]["animate_walk"], json!(false));
        invariant(&res, &industrial_before);
    }

    for lighting in LightingPreset::ALL {
        let res = bridge
            .style_dispatch(json!({"op": "set_lighting", "lighting": lighting}))
            .unwrap();
        assert_eq!(res["recipe"]["style"]["lighting"], serialized(lighting));
        invariant(&res, &industrial_before);
    }

    // Preset application & keep_accessories_on_preset behavior.
    bridge
        .scene_dispatch(json!({"op": "apply_kit", "id": "french_garter"}))
        .unwrap();
    assert!(!bridge.snapshot().unwrap()["recipe"]["accessories"].as_array().unwrap().is_empty());

    let rev_before_keep = bridge.recipe_revision();
    let keep_on = bridge
        .style_dispatch(json!({"op": "set_keep_accessories_on_preset", "keep": true}))
        .unwrap();
    assert_eq!(keep_on["keep_accessories_on_preset"], json!(true));
    assert_eq!(bridge.recipe_revision(), rev_before_keep);

    let applied_keep = bridge
        .style_dispatch(json!({"op": "apply_preset", "id": "glossy_oil_15d"}))
        .unwrap();
    assert_eq!(applied_keep["active_preset"], json!("glossy_oil_15d"));
    assert_eq!(applied_keep["style_ui"]["has_welt"], json!(false));
    assert!(!applied_keep["recipe"]["accessories"].as_array().unwrap().is_empty());
    assert_eq!(applied_keep["wear"], baseline["wear"]);
    assert_eq!(bridge.camera_revision(), camera_rev);

    let keep_off = bridge
        .style_dispatch(json!({"op": "set_keep_accessories_on_preset", "keep": false}))
        .unwrap();
    assert_eq!(keep_off["keep_accessories_on_preset"], json!(false));

    let applied_drop = bridge
        .style_dispatch(json!({"op": "apply_preset", "id": "sheer_20d_black"}))
        .unwrap();
    assert_eq!(applied_drop["active_preset"], json!("sheer_20d_black"));
    assert!(
        applied_drop["recipe"]["accessories"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
    assert!(applied_drop["selected_accessory"].is_null());

    // Clear legacy decoration op (safe when absent and clears when present).
    let cleared = bridge
        .style_dispatch(json!({"op": "clear_legacy_decoration"}))
        .unwrap();
    assert_eq!(cleared["style_ui"]["has_legacy_decoration"], json!(false));
    assert_eq!(cleared["wear"], baseline["wear"]);
    assert_eq!(bridge.camera_revision(), camera_rev);

    drop(bridge);
    StudioBridge::reset_session(key);
}

#[test]
fn style_ui_meta_tracks_legacy_decoration_and_clear_removes_it() {
    use reachin_studio::controller::{StudioController, StyleUiMeta};

    let mut ctrl = StudioController::new_default();
    assert!(!ctrl.snapshot().style_ui.has_legacy_decoration);

    ctrl.mutate(|r| {
        r.silhouette.lace_welt = true;
        r.silhouette.back_seam = true;
        r.textile.damage_runs = 0.25;
    });
    let with_legacy = ctrl.snapshot();
    assert!(with_legacy.style_ui.has_legacy_decoration);
    assert_eq!(with_legacy.style_ui, StyleUiMeta::from_recipe(ctrl.recipe()));

    ctrl.clear_legacy_decoration();
    let cleared = ctrl.snapshot();
    assert!(!cleared.style_ui.has_legacy_decoration);
    assert!(!cleared.recipe.silhouette.lace_welt);
    assert!(!cleared.recipe.silhouette.back_seam);
    assert_eq!(cleared.recipe.textile.damage_runs, 0.0);
}
