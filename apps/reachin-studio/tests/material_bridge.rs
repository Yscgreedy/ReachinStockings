use reachin_core::{
    DebugViewMode, PatternType, StyleProfile, WeaveType,
    dynamics::DynamicConfig,
    industrial::Covering,
    tension::Profile,
};
use reachin_studio::bridge::StudioBridge;
use serde_json::{Value, json};

fn serialized<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

#[test]
fn material_bridge_look_and_render_ops_and_atomic_refusals() {
    let key = "material-bridge-look-render".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());

    bridge.set_camera_viewpoint(2);
    bridge.wear_dispatch(json!({"op": "select", "index": 1})).unwrap();
    bridge
        .scene_dispatch(json!({"op": "apply_kit", "id": "french_garter"}))
        .unwrap();
    let baseline = bridge.snapshot().unwrap();
    let camera_rev = bridge.camera_revision();

    let assert_isolated = |snap: &Value| {
        assert_eq!(snap["wear"], baseline["wear"]);
        assert_eq!(snap["active_camera"], baseline["active_camera"]);
        assert_eq!(snap["recipe"]["accessories"], baseline["recipe"]["accessories"]);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    let refuse = |cmd: Value| {
        let before = bridge.snapshot().unwrap();
        let rev = bridge.recipe_revision();
        assert!(
            bridge.material_dispatch(cmd.clone()).is_err(),
            "expected refusal for {cmd}"
        );
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), rev);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    for bad in [
        json!({"op": "unknown_op"}),
        json!({"op": "set_weave", "weave": "linen"}),
        json!({"op": "set_weave", "weave": "fishnet", "extra": 1}),
        json!({"op": "apply_yarn_craft_preset", "id": "missing"}),
        json!({"op": "apply_reference_look", "id": "missing"}),
        json!({"op": "set_pattern", "pattern": "stripes_99"}),
        json!({"op": "set_pattern_scale", "value": 0.24}),
        json!({"op": "set_pattern_scale", "value": 4.01}),
        json!({"op": "set_pattern_scale", "value": f64::NAN}),
        json!({"op": "set_pattern_opacity", "value": -0.01}),
        json!({"op": "set_pattern_opacity", "value": 1.01}),
        json!({"op": "set_base_color", "rgb": [-0.1, 0.5, 0.5]}),
        json!({"op": "set_base_color", "rgb": [0.5, f64::INFINITY, 0.5]}),
        json!({"op": "set_skin_color", "rgb": [1.1, 0.5, 0.5]}),
        json!({"op": "set_top_color", "rgb": [0.5, 0.5, -0.01]}),
        json!({"op": "set_pattern_color", "rgb": [0.5, 2.0, 0.5]}),
        json!({"op": "set_manual_denier", "value": 4.9}),
        json!({"op": "set_manual_denier", "value": 180.1}),
        json!({"op": "set_oiliness", "value": -0.01}),
        json!({"op": "set_sheen", "value": 1.01}),
        json!({"op": "set_stretch_power", "value": 0.19}),
        json!({"op": "set_stretch_power", "value": 3.01}),
        json!({"op": "set_fiber_relief", "value": -0.01}),
        json!({"op": "set_fiber_relief", "value": 2.01}),
        json!({"op": "set_yarn_variation", "value": 1.05}),
        json!({"op": "set_npr_steps", "value": 1.9}),
        json!({"op": "set_npr_steps", "value": 8.1}),
        json!({"op": "set_rim_strength", "value": -0.1}),
        json!({"op": "set_macro_dof", "value": 1.1}),
        json!({"op": "set_bloom_strength", "value": -0.1}),
        json!({"op": "set_flyaway_fuzz", "value": 1.2}),
        json!({"op": "set_hdri_rotation", "deg": -1.0}),
        json!({"op": "set_hdri_rotation", "deg": 360.1}),
        json!({"op": "set_hdri_exposure", "value": 0.24}),
        json!({"op": "set_hdri_exposure", "value": 3.01}),
    ] {
        refuse(bad);
    }

    // Look · Weave & Presets
    for weave in WeaveType::ALL {
        let res = bridge
            .material_dispatch(json!({"op": "set_weave", "weave": weave}))
            .unwrap();
        assert_eq!(res["recipe"]["textile"]["weave_type"], serialized(weave));
        assert_isolated(&res);
    }

    for id in [
        "crystal_10d",
        "classic_scy_20d",
        "double_dcy_40d",
        "air_velvet_80d",
        "coarse_fishnet",
    ] {
        let res = bridge
            .material_dispatch(json!({"op": "apply_yarn_craft_preset", "id": id}))
            .unwrap();
        assert_isolated(&res);
    }

    for id in ["diamond_glint_20d", "white_eyelet_25d", "studio_cobalt_30d"] {
        let res = bridge
            .material_dispatch(json!({"op": "apply_reference_look", "id": id}))
            .unwrap();
        assert_isolated(&res);
    }

    // Look · Pattern & Colors
    for pat in PatternType::ALL {
        let res = bridge
            .material_dispatch(json!({"op": "set_pattern", "pattern": pat}))
            .unwrap();
        assert_eq!(res["recipe"]["textile"]["pattern"], serialized(pat));
    }
    let res = bridge
        .material_dispatch(json!({"op": "set_pattern_scale", "value": 2.25}))
        .unwrap();
    close(res["recipe"]["textile"]["pattern_scale"].as_f64().unwrap(), 2.25);

    let res = bridge
        .material_dispatch(json!({"op": "set_pattern_opacity", "value": 0.65}))
        .unwrap();
    close(res["recipe"]["textile"]["pattern_opacity"].as_f64().unwrap(), 0.65);

    let res = bridge
        .material_dispatch(json!({"op": "set_base_color", "rgb": [0.2, 0.3, 0.4]}))
        .unwrap();
    close(res["recipe"]["textile"]["base_color"][0].as_f64().unwrap(), 0.2);

    let res = bridge
        .material_dispatch(json!({"op": "set_skin_color", "rgb": [0.8, 0.6, 0.5]}))
        .unwrap();
    close(res["recipe"]["textile"]["skin_color"][1].as_f64().unwrap(), 0.6);

    let res = bridge.material_dispatch(json!({"op": "toggle_top_color"})).unwrap();
    assert!(res["recipe"]["textile"]["top_color"].is_array());
    let res = bridge
        .material_dispatch(json!({"op": "set_top_color", "rgb": [0.4, 0.1, 0.2]}))
        .unwrap();
    close(res["recipe"]["textile"]["top_color"][0].as_f64().unwrap(), 0.4);
    let res = bridge.material_dispatch(json!({"op": "toggle_top_color"})).unwrap();
    assert!(res["recipe"]["textile"]["top_color"].is_null());
    // Re-toggling restores last_top_color.
    let res = bridge.material_dispatch(json!({"op": "toggle_top_color"})).unwrap();
    close(res["recipe"]["textile"]["top_color"][0].as_f64().unwrap(), 0.4);

    let res = bridge
        .material_dispatch(json!({"op": "toggle_pattern_color"}))
        .unwrap();
    assert!(res["recipe"]["textile"]["pattern_color"].is_array());
    let res = bridge
        .material_dispatch(json!({"op": "set_pattern_color", "rgb": [0.1, 0.5, 0.7]}))
        .unwrap();
    close(res["recipe"]["textile"]["pattern_color"][2].as_f64().unwrap(), 0.7);
    let res = bridge
        .material_dispatch(json!({"op": "toggle_pattern_color"}))
        .unwrap();
    assert!(res["recipe"]["textile"]["pattern_color"].is_null());

    // Look · Optical
    let res = bridge
        .material_dispatch(json!({"op": "set_manual_denier", "value": 45.0}))
        .unwrap();
    assert_eq!(res["denier_linked"], json!(false));
    close(res["recipe"]["textile"]["denier"].as_f64().unwrap(), 45.0);

    let res = bridge
        .material_dispatch(json!({"op": "set_denier_linked", "linked": true}))
        .unwrap();
    assert_eq!(res["denier_linked"], json!(true));

    for (op, field, val) in [
        ("set_oiliness", "oiliness", 0.44),
        ("set_sheen", "sheen", 0.66),
        ("set_stretch_power", "stretch_power", 1.85),
        ("set_fiber_relief", "fiber_relief", 1.4),
        ("set_yarn_variation", "yarn_variation", 0.32),
    ] {
        let res = bridge
            .material_dispatch(json!({"op": op, "value": val}))
            .unwrap();
        close(res["recipe"]["textile"][field].as_f64().unwrap(), val);
    }

    // Render & HDRI
    let res = bridge
        .material_dispatch(json!({"op": "toggle_bundle", "filter": false}))
        .unwrap();
    let enabled = res["bundle"]["enabled"].as_bool().unwrap();
    assert_eq!(enabled, !baseline["bundle"]["enabled"].as_bool().unwrap());
    let res = bridge
        .material_dispatch(json!({"op": "toggle_bundle", "filter": true}))
        .unwrap();
    assert_eq!(
        res["bundle"]["filter"].as_bool().unwrap(),
        !baseline["bundle"]["filter"].as_bool().unwrap()
    );

    for profile in StyleProfile::ALL {
        let res = bridge
            .material_dispatch(json!({"op": "set_style_profile", "profile": profile}))
            .unwrap();
        assert_eq!(res["recipe"]["style"]["profile"], serialized(profile));
    }
    let res = bridge
        .material_dispatch(json!({"op": "set_npr_steps", "value": 5.4}))
        .unwrap();
    close(res["recipe"]["style"]["npr_steps"].as_f64().unwrap(), 5.0);

    let res = bridge
        .material_dispatch(json!({"op": "set_rim_strength", "value": 0.72}))
        .unwrap();
    close(res["recipe"]["style"]["rim_strength"].as_f64().unwrap(), 0.72);

    for mode in DebugViewMode::ALL {
        let res = bridge
            .material_dispatch(json!({"op": "set_debug_view", "mode": mode}))
            .unwrap();
        assert_eq!(res["recipe"]["style"]["debug_view"], serialized(mode));
    }

    let res = bridge
        .material_dispatch(json!({"op": "set_movie_post_fx", "enabled": false}))
        .unwrap();
    assert!(res["recipe"]["style"].get("macro_dof").is_none());
    let res = bridge
        .material_dispatch(json!({"op": "set_movie_post_fx", "enabled": true}))
        .unwrap();
    close(res["recipe"]["style"]["macro_dof"].as_f64().unwrap(), 0.40);
    close(res["recipe"]["style"]["bloom_strength"].as_f64().unwrap(), 0.20);
    close(res["recipe"]["style"]["flyaway_fuzz"].as_f64().unwrap(), 0.45);

    let res = bridge
        .material_dispatch(json!({"op": "set_macro_dof", "value": 0.55}))
        .unwrap();
    close(res["recipe"]["style"]["macro_dof"].as_f64().unwrap(), 0.55);
    let res = bridge
        .material_dispatch(json!({"op": "set_bloom_strength", "value": 0.33}))
        .unwrap();
    close(res["recipe"]["style"]["bloom_strength"].as_f64().unwrap(), 0.33);
    let res = bridge
        .material_dispatch(json!({"op": "set_flyaway_fuzz", "value": 0.77}))
        .unwrap();
    close(res["recipe"]["style"]["flyaway_fuzz"].as_f64().unwrap(), 0.77);

    let res = bridge
        .material_dispatch(json!({"op": "set_hdri_rotation", "deg": 135.0}))
        .unwrap();
    close(
        res["recipe"]["style"]["env_hdri_rotation_deg"].as_f64().unwrap(),
        135.0,
    );
    let res = bridge
        .material_dispatch(json!({"op": "set_hdri_exposure", "value": 1.65}))
        .unwrap();
    close(
        res["recipe"]["style"]["env_hdri_exposure"].as_f64().unwrap(),
        1.65,
    );
    let res = bridge
        .material_dispatch(json!({"op": "clear_local_hdri"}))
        .unwrap();
    assert!(res["hdri_name"].is_null());
    assert_isolated(&res);

    drop(bridge);
    StudioBridge::reset_session(key);
}

#[test]
fn material_bridge_yarn_mechanics_deferred_staging_and_private_draft_invariants() {
    let key = "material-bridge-yarn-mech".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());

    let res = bridge
        .material_dispatch(json!({"op": "apply_industrial_sample"}))
        .unwrap();
    assert_eq!(res["industrial_ui"]["covering_count"], json!(2));
    assert_eq!(res["industrial_ui"]["has_needle_count"], json!(true));
    assert!(
        res["industrial_ui"]["machine_gauge_label"]
            .as_str()
            .unwrap()
            .contains("针/in")
    );
    assert_eq!(
        res["industrial_ui"]["component_summaries"][1],
        json!("PA66 · 20.00 D · 22.22 dtex · 0.83 DPF")
    );

    // Lossless D -> dtex -> D roundtrip preserves YarnDraft::original in Rust!
    let res = bridge
        .material_dispatch(json!({"op": "switch_yarn_unit", "index": 1, "unit": "dtex"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["components"][1]["unit"], json!("dtex"));
    close(
        res["recipe"]["industrial"]["components"][1]["linear_density"]
            .as_f64()
            .unwrap(),
        20.0 / 0.9,
    );
    assert_eq!(res["industrial_ui"]["component_densities"][1], json!(20.0 / 0.9));
    let res = bridge
        .material_dispatch(json!({"op": "switch_yarn_unit", "index": 1, "unit": "D"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["components"][1]["unit"], json!("D"));
    close(
        res["recipe"]["industrial"]["components"][1]["linear_density"]
            .as_f64()
            .unwrap(),
        20.0,
    );

    // Polymer material auto-syncs kg/m3 across SCY/DCY/ACY
    let res = bridge
        .material_dispatch(json!({"op": "set_yarn_material", "index": 1, "material": "PET"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["components"][1]["material"], json!("PET"));
    close(
        res["recipe"]["industrial"]["scy"]["cover_kg_m3"].as_f64().unwrap(),
        1380.0,
    );
    assert_eq!(res["industrial_draft"]["winding"][4], json!("1380"));
    assert_eq!(res["industrial_draft"]["dcy_fields"][5], json!("1380"));
    assert_eq!(res["industrial_draft"]["acy_fields"][5], json!("1380"));

    // Density & filaments
    let res = bridge
        .material_dispatch(json!({"op": "set_yarn_density", "index": 1, "value": 31.0}))
        .unwrap();
    close(
        res["recipe"]["industrial"]["components"][1]["linear_density"]
            .as_f64()
            .unwrap(),
        31.0,
    );
    let res = bridge
        .material_dispatch(json!({"op": "set_yarn_filaments", "index": 1, "value": 7}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["components"][1]["filaments"], json!(7));

    // Covering process params & hands across SCY / DCY / ACY
    let res = bridge
        .material_dispatch(json!({"op": "set_cover_hand", "kind": "SCY", "layer": 0, "hand": "S"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["scy"]["hand"], json!("S"));
    let res = bridge
        .material_dispatch(json!({"op": "set_cover_param", "kind": "SCY", "index": 1, "value": 2100.0}))
        .unwrap();
    close(res["recipe"]["industrial"]["scy"]["turns_per_m"].as_f64().unwrap(), 2100.0);
    let res = bridge
        .material_dispatch(json!({"op": "set_cover_enabled", "kind": "SCY", "enabled": false}))
        .unwrap();
    assert!(res["recipe"]["industrial"].get("scy").is_none());
    assert_eq!(res["kpi"]["finished_denier_label"], json!("—"));

    let res = bridge
        .material_dispatch(json!({"op": "set_covering", "covering": Covering::DCY}))
        .unwrap();
    assert_eq!(res["industrial_ui"]["covering_count"], json!(3));
    let res = bridge
        .material_dispatch(json!({"op": "set_cover_hand", "kind": "DCY", "layer": 1, "hand": "S"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["dcy"]["outer_hand"], json!("S"));
    let res = bridge
        .material_dispatch(json!({"op": "set_cover_param", "kind": "DCY", "index": 2, "value": 2000.0}))
        .unwrap();
    close(
        res["recipe"]["industrial"]["dcy"]["outer_turns_per_m"]
            .as_f64()
            .unwrap(),
        2000.0,
    );

    let res = bridge
        .material_dispatch(json!({"op": "set_covering", "covering": Covering::ACY}))
        .unwrap();
    assert_eq!(res["industrial_ui"]["covering_count"], json!(2));
    let res = bridge
        .material_dispatch(json!({"op": "set_cover_param", "kind": "ACY", "index": 1, "value": 180.0}))
        .unwrap();
    close(res["recipe"]["industrial"]["acy"]["nips_per_m"].as_f64().unwrap(), 180.0);

    // Fabric source, live params, machine metadata & sync wales
    let tension_before = res["recipe"]["industrial"]["tension"].clone();
    let res = bridge
        .material_dispatch(json!({"op": "set_fabric_source", "source": "measured"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["fabric_source"], json!("measured"));
    assert_eq!(res["recipe"]["industrial"]["tension"], tension_before);

    let res = bridge
        .material_dispatch(json!({"op": "set_fabric_param", "index": 2, "value": 25.5}))
        .unwrap();
    close(res["recipe"]["industrial"]["wales_per_cm"].as_f64().unwrap(), 25.5);
    let res = bridge
        .material_dispatch(json!({"op": "set_fabric_param", "index": 3, "value": 42.0}))
        .unwrap();
    close(res["recipe"]["industrial"]["courses_per_cm"].as_f64().unwrap(), 42.0);
    let res = bridge
        .material_dispatch(json!({"op": "set_fabric_param", "index": 4, "value": 2.1}))
        .unwrap();
    close(res["recipe"]["industrial"]["loop_length_mm"].as_f64().unwrap(), 2.1);

    let res = bridge
        .material_dispatch(json!({"op": "set_machine_needles", "count": 600}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["needle_count"], json!(600));
    assert_eq!(res["industrial_ui"]["has_needle_count"], json!(true));
    let res = bridge
        .material_dispatch(json!({"op": "set_machine_cylinder", "diameter_in": 4.5}))
        .unwrap();
    close(
        res["recipe"]["industrial"]["cylinder_diameter_in"].as_f64().unwrap(),
        4.5,
    );
    let res = bridge
        .material_dispatch(json!({"op": "sync_wales_from_machine"}))
        .unwrap();
    assert!(res["recipe"]["industrial"]["wales_per_cm"].as_f64().unwrap() > 0.0);

    let res = bridge
        .material_dispatch(json!({"op": "set_machine_needles", "count": null}))
        .unwrap();
    assert!(res["recipe"]["industrial"].get("needle_count").is_none());
    assert_eq!(res["industrial_ui"]["has_needle_count"], json!(false));
    let res = bridge
        .material_dispatch(json!({"op": "set_machine_cylinder", "diameter_in": null}))
        .unwrap();
    assert!(res["recipe"]["industrial"].get("cylinder_diameter_in").is_none());

    // Deferred staging: 0 recipe_revision bumps while staging all 10 deferred params,
    // tension curve updates live, then commit bumps recipe_revision once!
    bridge
        .material_dispatch(json!({"op": "apply_industrial_sample"}))
        .unwrap();
    let rev0 = bridge.recipe_revision();
    let curve0 = bridge.get_tension_curve().unwrap();

    let staged = bridge
        .material_dispatch(json!({"op": "stage_fabric_deferred", "index": 0, "value": 270.0}))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev0);
    assert_eq!(staged["industrial_draft"]["fabric"][0], json!("270"));
    assert_ne!(staged["recipe"]["industrial"]["relaxed_circumference_mm"], json!(270.0));

    bridge
        .material_dispatch(json!({"op": "stage_fabric_deferred", "index": 1, "value": 680.0}))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev0);

    for (idx, val) in [
        (0usize, 1.85),
        (1, 1.45),
        (2, 1.9),
        (3, 1.7),
        (4, 12.5),
        (5, 35.0),
        (6, 8.5),
        (7, 0.42),
    ] {
        bridge
            .material_dispatch(json!({"op": "stage_tension_param", "index": idx, "value": val}))
            .unwrap();
        assert_eq!(
            bridge.recipe_revision(),
            rev0,
            "staging tension param {idx} must not bump recipe_revision"
        );
    }

    let curve_staged = bridge.get_tension_curve().unwrap();
    assert_eq!(curve_staged["enabled"], json!(true));
    assert_ne!(curve_staged["summary_text"], curve0["summary_text"]);
    assert!(curve_staged["unload_segment"].is_array());

    let committed = bridge
        .material_dispatch(json!({"op": "commit_staged_industrial_draft"}))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev0 + 1);
    close(
        committed["recipe"]["industrial"]["relaxed_circumference_mm"]
            .as_f64()
            .unwrap(),
        270.0,
    );
    close(
        committed["recipe"]["industrial"]["relaxed_length_mm"]
            .as_f64()
            .unwrap(),
        680.0,
    );
    close(
        committed["recipe"]["industrial"]["tension"]["poisson"]
            .as_f64()
            .unwrap(),
        0.42,
    );

    // Mechanics & VBD + Draft::had_dynamics preservation
    let res = bridge
        .material_dispatch(json!({"op": "toggle_static_contact"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["tension"]["contact"], json!(false));
    let res = bridge
        .material_dispatch(json!({"op": "toggle_static_contact"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["tension"]["contact"], json!(true));

    let res = bridge
        .material_dispatch(json!({"op": "set_dynamics_enabled", "enabled": true}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["dynamics"]["enabled"], json!(true));
    let res = bridge
        .material_dispatch(json!({"op": "set_dynamics_region", "region": "ankle"}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["dynamics"]["region"], json!("ankle"));
    let res = bridge
        .material_dispatch(json!({"op": "set_dynamics_hysteresis", "enabled": false}))
        .unwrap();
    assert_eq!(res["recipe"]["industrial"]["dynamics"]["hysteresis"], json!(false));
    let res = bridge
        .material_dispatch(json!({"op": "set_dynamics_param", "index": 0, "value": 0.65}))
        .unwrap();
    close(res["recipe"]["industrial"]["dynamics"]["friction"].as_f64().unwrap(), 0.65);
    let res = bridge
        .material_dispatch(json!({"op": "set_dynamics_param", "index": 1, "value": 0.0025}))
        .unwrap();
    close(
        res["recipe"]["industrial"]["dynamics"]["bending_stiffness"]
            .as_f64()
            .unwrap(),
        0.0025,
    );
    let res = bridge
        .material_dispatch(json!({"op": "set_dynamics_param", "index": 2, "value": 0.12}))
        .unwrap();
    close(res["recipe"]["industrial"]["dynamics"]["damping"].as_f64().unwrap(), 0.12);

    bridge.material_dispatch(json!({"op": "play_dynamic_sequence"})).unwrap();
    bridge.material_dispatch(json!({"op": "toggle_dynamic_pause"})).unwrap();
    bridge.material_dispatch(json!({"op": "reset_dynamic_simulation"})).unwrap();

    // The authoring bounds/defaults are published from the core contract.
    let d = DynamicConfig::default();
    let profile = Profile::default();
    let ui = bridge.snapshot().unwrap()["industrial_ui"].clone();
    assert_eq!(ui["dynamics_maxima"], json!([
        DynamicConfig::FRICTION_MAX, DynamicConfig::BENDING_STIFFNESS_MAX, DynamicConfig::DAMPING_MAX
    ]));
    assert_eq!(ui["dynamics_defaults"], serialized([d.friction, d.bending_stiffness, d.damping]));
    assert_eq!(ui["tension_defaults"], serialized([
        profile.stiffness_scale[0], profile.stiffness_scale[1],
        profile.previous_peak[0], profile.previous_peak[1],
        profile.coupling_n_m, profile.half_response_n_m, profile.shear_n_m, profile.poisson
    ]));
    for bending in [0.02, DynamicConfig::BENDING_STIFFNESS_MAX] {
        let before_rev = bridge.recipe_revision();
        let res = bridge.material_dispatch(json!({
            "op": "set_dynamics_param", "index": 1, "value": bending
        })).unwrap();
        close(res["recipe"]["industrial"]["dynamics"]["bending_stiffness"].as_f64().unwrap(), bending);
        assert_eq!(bridge.recipe_revision(), before_rev + 1);
    }

    // Reset weave default
    let res = bridge
        .material_dispatch(json!({"op": "reset_industrial_weave_default"}))
        .unwrap();
    assert!(res["recipe"]["industrial"].get("dynamics").is_none());

    // Invalid yarn / covering / machine / tension / dynamics bounds refused atomically
    let before = bridge.snapshot().unwrap();
    let rev = bridge.recipe_revision();
    for bad in [
        json!({"op": "set_yarn_material", "index": 0, "material": "   "}),
        json!({"op": "set_yarn_material", "index": 2, "material": "PA"}),
        json!({"op": "switch_yarn_unit", "index": 2, "unit": "dtex"}),
        json!({"op": "set_yarn_density", "index": 0, "value": 4.9}),
        json!({"op": "set_yarn_density", "index": 0, "value": 120.1}),
        json!({"op": "set_yarn_filaments", "index": 0, "value": 0}),
        json!({"op": "set_yarn_filaments", "index": 0, "value": 97}),
        json!({"op": "set_cover_enabled", "kind": "Plain", "enabled": true}),
        json!({"op": "set_cover_enabled", "kind": "DCY", "enabled": true}),
        json!({"op": "set_cover_hand", "kind": "SCY", "layer": 1, "hand": "S"}),
        json!({"op": "set_cover_hand", "kind": "ACY", "layer": 0, "hand": "S"}),
        json!({"op": "set_cover_param", "kind": "SCY", "index": 0, "value": 0.9}),
        json!({"op": "set_cover_param", "kind": "SCY", "index": 1, "value": 3600.0}),
        json!({"op": "set_cover_param", "kind": "SCY", "index": 5, "value": 1000.0}),
        json!({"op": "stage_fabric_deferred", "index": 0, "value": 99.0}),
        json!({"op": "stage_fabric_deferred", "index": 1, "value": 1001.0}),
        json!({"op": "stage_fabric_deferred", "index": 2, "value": 20.0}),
        json!({"op": "set_fabric_param", "index": 0, "value": 240.0}),
        json!({"op": "set_fabric_param", "index": 2, "value": 0.4}),
        json!({"op": "set_fabric_param", "index": 3, "value": 101.0}),
        json!({"op": "set_fabric_param", "index": 4, "value": 21.0}),
        json!({"op": "set_machine_needles", "count": 0}),
        json!({"op": "set_machine_needles", "count": 1001}),
        json!({"op": "set_machine_cylinder", "diameter_in": 2.4}),
        json!({"op": "set_machine_cylinder", "diameter_in": 6.1}),
        json!({"op": "set_dynamics_param", "index": 0, "value": 1.6}),
        json!({"op": "set_dynamics_param", "index": 1, "value": 0.100001}),
        json!({"op": "set_dynamics_param", "index": 1, "value": -0.000001}),
        json!({"op": "set_dynamics_param", "index": 2, "value": 0.6}),
        json!({"op": "set_dynamics_param", "index": 3, "value": 0.1}),
        json!({"op": "stage_tension_param", "index": 0, "value": 0.05}),
        json!({"op": "stage_tension_param", "index": 2, "value": 3.5}),
        json!({"op": "stage_tension_param", "index": 7, "value": 0.96}),
        json!({"op": "stage_tension_param", "index": 8, "value": 0.5}),
    ] {
        assert!(
            bridge.material_dispatch(bad.clone()).is_err(),
            "expected refusal for {bad}"
        );
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), rev);
    }

    drop(bridge);
    StudioBridge::reset_session(key);
}

#[test]
fn material_deferred_guard_rejects_stale_and_preserves_exact_draft() {
    let key = "material-deferred-guard".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());
    let base = bridge.material_dispatch(json!({"op":"apply_industrial_sample"})).unwrap();
    let guard = |snap: &Value| json!({
        "recipe_revision":bridge.recipe_revision(),"draft":snap["industrial_draft"],
    });
    let rev = bridge.recipe_revision();
    let first = guard(&base);
    let staged = bridge.material_dispatch(json!({
        "op":"stage_fabric_deferred","index":0,"value":270.123456789_f64,"expected":first
    })).unwrap();
    assert_eq!(bridge.recipe_revision(), rev);
    assert_eq!(staged["recipe"], base["recipe"]);
    assert_eq!(staged["industrial_draft"]["fabric"][0], "270.123456789");
    let second = guard(&staged);
    let refuse = |command:Value| {
        let before = bridge.snapshot().unwrap();
        let rev = bridge.recipe_revision();
        assert!(bridge.material_dispatch(command).is_err());
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), rev);
    };
    refuse(json!({"op":"stage_fabric_deferred","index":1,"value":660,"expected":first}));
    refuse(json!({"op":"stage_fabric_deferred","index":0,"value":99,"expected":second}));
    refuse(json!({"op":"commit_staged_industrial_draft","expected":first}));
    let restored = bridge.material_dispatch(json!({
        "op":"cancel_staged_industrial_draft","expected":second,
        "restore":base["industrial_draft"],"committed":base["recipe"]["industrial"]
    })).unwrap();
    assert_eq!(restored["industrial_draft"], base["industrial_draft"]);
    assert_eq!(restored["recipe"], base["recipe"]);
    assert_eq!(bridge.recipe_revision(), rev);
    refuse(json!({"op":"commit_staged_industrial_draft","expected":second}));

    // A stale revision after a non-industrial scene edit cannot commit. Only
    // the exact still-owned draft can be safely cancelled without rewinding lighting.
    let staged = bridge.material_dispatch(json!({
        "op":"stage_tension_param","index":0,"value":1.234567891_f64,"expected":guard(&restored)
    })).unwrap();
    assert_eq!(staged["industrial_draft"]["response"][0],"1.234567891");
    let owned = guard(&staged);
    let curve = bridge.get_tension_curve().unwrap();
    bridge.scene_dispatch(json!({"op":"set_lighting","lighting":"warm_rim"})).unwrap();
    refuse(json!({"op":"commit_staged_industrial_draft","expected":owned}));
    let restored = bridge.material_dispatch(json!({
        "op":"cancel_staged_industrial_draft","expected":owned,
        "restore":base["industrial_draft"],"committed":base["recipe"]["industrial"]
    })).unwrap();
    assert_eq!(restored["industrial_draft"], base["industrial_draft"]);
    assert_eq!(restored["recipe"]["style"]["lighting"],"warm_rim");
    assert_ne!(bridge.get_tension_curve().unwrap(),curve);

    // Another native draft edit wins; an older owner's cancel or commit may
    // not replace it. Reload the sample explicitly afterwards.
    let staged = bridge.material_dispatch(json!({
        "op":"stage_fabric_deferred","index":0,"value":280,"expected":guard(&restored)
    })).unwrap();
    let owned = guard(&staged);
    let external = bridge.material_dispatch(json!({
        "op":"stage_fabric_deferred","index":1,"value":690
    })).unwrap();
    refuse(json!({"op":"commit_staged_industrial_draft","expected":owned}));
    refuse(json!({"op":"cancel_staged_industrial_draft","expected":owned,
        "restore":base["industrial_draft"],"committed":base["recipe"]["industrial"]}));
    assert_eq!(bridge.snapshot().unwrap(),external);
    let clean = bridge.material_dispatch(json!({"op":"apply_industrial_sample"})).unwrap();

    // Exact unchanged guard commits no revision; changed valid step commits once.
    let rev = bridge.recipe_revision();
    let unchanged = bridge.material_dispatch(json!({
        "op":"commit_staged_industrial_draft","expected":guard(&clean)
    })).unwrap();
    assert_eq!(unchanged["recipe"],clean["recipe"]);
    assert_eq!(bridge.recipe_revision(),rev);
    let staged = bridge.material_dispatch(json!({
        "op":"stage_fabric_deferred","index":0,"value":270.123456789_f64,"expected":guard(&unchanged)
    })).unwrap();
    let owned = guard(&staged);
    let committed = bridge.material_dispatch(json!({
        "op":"commit_staged_industrial_draft","expected":owned
    })).unwrap();
    assert_eq!(committed["recipe"]["industrial"]["relaxed_circumference_mm"],json!(270.123456789_f64));
    assert_eq!(bridge.recipe_revision(),rev+1);
    refuse(json!({"op":"commit_staged_industrial_draft","expected":owned}));

    // The two appearance surfaces share native behavior (including same weave no-op).
    let before = bridge.snapshot().unwrap();
    let rev = bridge.recipe_revision();
    let same = bridge.material_dispatch(json!({"op":"set_weave","weave":before["recipe"]["textile"]["weave_type"]})).unwrap();
    assert_eq!(same,before);
    assert_eq!(bridge.recipe_revision(),rev);
    drop(bridge);
    StudioBridge::reset_session(key);
}
