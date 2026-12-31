use reachin_core::{
    ACCESSORY_KITS, AccessoryMaterialPreset, CharmShape, HardwareShape, ParentSocket, StrapProfile,
    Recipe, SymmetryMode,
};
use reachin_studio::bridge::StudioBridge;
use serde_json::{Value, json};

fn serialized<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn find_acc<'a>(snap: &'a Value, id: &str) -> &'a Value {
    snap["recipe"]["accessories"]
        .as_array()
        .expect("accessories array")
        .iter()
        .find(|item| item["id"] == id)
        .expect("accessory present")
}

fn find_ui<'a>(snap: &'a Value, id: &str) -> &'a Value {
    snap["accessories_ui"]
        .as_array()
        .expect("accessories_ui array")
        .iter()
        .find(|item| item["id"] == id)
        .expect("accessories_ui entry present")
}

#[test]
fn accessories_bridge_kits_primitives_layer_ops_and_anchors() {
    let key = "accessories-bridge-layers".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());

    bridge.set_camera_viewpoint(3);
    bridge.wear_dispatch(json!({"op": "select", "index": 1})).unwrap();
    let baseline = bridge.snapshot().unwrap();
    let camera_rev = bridge.camera_revision();

    let assert_side_effects_clean = |snap: &Value| {
        assert_eq!(snap["wear"], baseline["wear"]);
        assert_eq!(snap["active_camera"], baseline["active_camera"]);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    // Keep-on-preset toggle.
    let res = bridge
        .accessories_dispatch(json!({"op": "set_keep_on_preset", "keep": false}))
        .unwrap();
    assert_eq!(res["keep_accessories_on_preset"], json!(false));
    let res = bridge
        .accessories_dispatch(json!({"op": "set_keep_on_preset", "keep": true}))
        .unwrap();
    assert_eq!(res["keep_accessories_on_preset"], json!(true));
    assert_side_effects_clean(&res);

    // Apply all 4 built-in kits.
    for kit in ACCESSORY_KITS {
        let res = bridge
            .accessories_dispatch(json!({"op": "apply_kit", "id": kit.id}))
            .unwrap();
        let items = res["recipe"]["accessories"].as_array().unwrap();
        assert!(!items.is_empty(), "kit {} should populate accessories", kit.id);
        assert_eq!(res["selected_accessory"], items[0]["id"]);
        assert_eq!(res["accessories_ui"].as_array().unwrap().len(), items.len());
        assert_side_effects_clean(&res);
    }

    // Clear all.
    let cleared = bridge
        .accessories_dispatch(json!({"op": "clear_all"}))
        .unwrap();
    assert!(
        cleared["recipe"]["accessories"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
    assert!(cleared["selected_accessory"].is_null());
    assert!(cleared["accessories_ui"].as_array().unwrap().is_empty());

    // Add all 8 primitives and verify ornament auto-attach heuristic.
    let belt_snap = bridge
        .accessories_dispatch(json!({"op": "add_primitive", "kind": "garter_belt"}))
        .unwrap();
    let belt_id = belt_snap["selected_accessory"].as_str().unwrap().to_owned();
    assert_eq!(find_ui(&belt_snap, &belt_id)["is_compound"], json!(true));

    // Bow added while GarterBelt is selected auto-attaches to ClipFront with normal_offset 0.002.
    let bow_snap = bridge
        .accessories_dispatch(json!({"op": "add_primitive", "kind": "bow_ribbon"}))
        .unwrap();
    let bow_id = bow_snap["selected_accessory"].as_str().unwrap().to_owned();
    let bow = find_acc(&bow_snap, &bow_id);
    assert_eq!(bow["anchor"]["mode"], json!("attach_to"));
    assert_eq!(bow["anchor"]["parent_id"], json!(belt_id));
    assert_eq!(bow["anchor"]["socket"], json!("clip_front"));
    assert!((bow["anchor"]["normal_offset"].as_f64().unwrap() - 0.002).abs() < 1e-6);

    // Charm added while BowRibbon is selected auto-attaches to Bottom.
    let charm_snap = bridge
        .accessories_dispatch(json!({"op": "add_primitive", "kind": "charm"}))
        .unwrap();
    let charm_id = charm_snap["selected_accessory"].as_str().unwrap().to_owned();
    let charm = find_acc(&charm_snap, &charm_id);
    assert_eq!(charm["anchor"]["mode"], json!("attach_to"));
    assert_eq!(charm["anchor"]["parent_id"], json!(bow_id));
    assert_eq!(charm["anchor"]["socket"], json!("bottom"));

    // Hardware added while Charm is selected auto-attaches to Front.
    let hw_snap = bridge
        .accessories_dispatch(json!({"op": "add_primitive", "kind": "hardware"}))
        .unwrap();
    let hw_id = hw_snap["selected_accessory"].as_str().unwrap().to_owned();
    assert_eq!(find_acc(&hw_snap, &hw_id)["anchor"]["socket"], json!("front"));

    // Remaining 4 primitives.
    for kind in ["leg_strap", "cross_lacing", "chain_drape", "lace_frill"] {
        let s = bridge
            .accessories_dispatch(json!({"op": "add_primitive", "kind": kind}))
            .unwrap();
        let added_id = s["selected_accessory"].as_str().unwrap();
        assert_eq!(find_acc(&s, added_id)["kind"]["type"], json!(kind));
    }

    // Pure selection changes neither recipe bytes nor recipe revision.
    let selection_recipe = bridge.snapshot().unwrap()["recipe"].clone();
    let selection_rev = bridge.recipe_revision();
    // Select, visibility, reorder, duplicate, delete.
    let sel_none = bridge
        .accessories_dispatch(json!({"op": "select", "id": null}))
        .unwrap();
    assert!(sel_none["selected_accessory"].is_null());

    let sel_bow = bridge
        .accessories_dispatch(json!({"op": "select", "id": bow_id}))
        .unwrap();
    assert_eq!(sel_bow["selected_accessory"], json!(bow_id));
    assert_eq!(sel_bow["recipe"], selection_recipe);
    assert_eq!(bridge.recipe_revision(), selection_rev);

    let disabled = bridge
        .accessories_dispatch(json!({"op": "set_enabled", "id": bow_id, "enabled": false}))
        .unwrap();
    assert_eq!(find_acc(&disabled, &bow_id)["enabled"], json!(false));

    let reordered = bridge
        .accessories_dispatch(json!({"op": "reorder", "id": bow_id, "to_index": 0}))
        .unwrap();
    assert_eq!(reordered["recipe"]["accessories"][0]["id"], json!(bow_id));

    let dup_snap = bridge
        .accessories_dispatch(json!({"op": "duplicate", "id": bow_id}))
        .unwrap();
    let dup_id = dup_snap["selected_accessory"].as_str().unwrap().to_owned();
    assert!(find_acc(&dup_snap, &dup_id)["name"].as_str().unwrap().ends_with(" 副本"));

    let del_snap = bridge
        .accessories_dispatch(json!({"op": "delete", "id": dup_id}))
        .unwrap();
    assert_eq!(
        del_snap["selected_accessory"],
        del_snap["recipe"]["accessories"][0]["id"]
    );

    // Anchor modes, parent/socket, s/theta/normal_offset, symmetry.
    for sym in SymmetryMode::ALL {
        let s = bridge
            .accessories_dispatch(json!({"op": "set_symmetry", "id": bow_id, "symmetry": sym}))
            .unwrap();
        assert_eq!(find_acc(&s, &bow_id)["symmetry"], serialized(sym));
    }

    let tw = bridge
        .accessories_dispatch(json!({"op": "set_anchor_mode", "id": bow_id, "mode": "track_welt"}))
        .unwrap();
    assert_eq!(find_acc(&tw, &bow_id)["anchor"]["mode"], json!("track_welt"));
    let tw_s = bridge
        .accessories_dispatch(json!({"op": "set_anchor_s", "id": bow_id, "value": -0.25}))
        .unwrap();
    assert!((find_acc(&tw_s, &bow_id)["anchor"]["offset_s"].as_f64().unwrap() + 0.25).abs() < 1e-6);

    let surf = bridge
        .accessories_dispatch(json!({"op": "set_anchor_mode", "id": bow_id, "mode": "surface"}))
        .unwrap();
    assert_eq!(find_acc(&surf, &bow_id)["anchor"]["mode"], json!("surface"));
    let surf_s = bridge
        .accessories_dispatch(json!({"op": "set_anchor_s", "id": bow_id, "value": 0.72}))
        .unwrap();
    assert!((find_acc(&surf_s, &bow_id)["anchor"]["s"].as_f64().unwrap() - 0.72).abs() < 1e-6);

    let att = bridge
        .accessories_dispatch(json!({"op": "set_anchor_mode", "id": bow_id, "mode": "attach_to"}))
        .unwrap();
    assert_eq!(find_acc(&att, &bow_id)["anchor"]["mode"], json!("attach_to"));
    let att_p = bridge
        .accessories_dispatch(json!({"op": "set_anchor_parent", "id": bow_id, "parent_id": belt_id}))
        .unwrap();
    assert_eq!(find_acc(&att_p, &bow_id)["anchor"]["parent_id"], json!(belt_id));

    for socket in ParentSocket::ALL {
        let s = bridge
            .accessories_dispatch(json!({"op": "set_anchor_socket", "id": bow_id, "socket": socket}))
            .unwrap();
        assert_eq!(find_acc(&s, &bow_id)["anchor"]["socket"], serialized(socket));
    }

    let att_s = bridge
        .accessories_dispatch(json!({"op": "set_anchor_s", "id": bow_id, "value": 0.15}))
        .unwrap();
    assert!((find_acc(&att_s, &bow_id)["anchor"]["offset_s"].as_f64().unwrap() - 0.15).abs() < 1e-6);

    let th = bridge
        .accessories_dispatch(json!({"op": "set_anchor_theta", "id": bow_id, "value": -95.0}))
        .unwrap();
    assert!((find_acc(&th, &bow_id)["anchor"]["offset_theta_deg"].as_f64().unwrap() + 95.0).abs() < 1e-5);

    let noff = bridge
        .accessories_dispatch(json!({"op": "set_anchor_normal_offset", "id": bow_id, "value": 0.012}))
        .unwrap();
    assert!((find_acc(&noff, &bow_id)["anchor"]["normal_offset"].as_f64().unwrap() - 0.012).abs() < 1e-6);
    assert_side_effects_clean(&noff);

    StudioBridge::reset_session(key);
}

#[test]
fn accessories_bridge_all_eight_shape_variants_materials_and_atomic_refusals() {
    let key = "accessories-bridge-shapes-materials".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());
    bridge.wear_dispatch(json!({"op": "select", "index": 1})).unwrap();
    let camera_rev = bridge.camera_revision();

    let refuse = |cmd: Value| {
        let before = bridge.snapshot().unwrap();
        let rev = bridge.recipe_revision();
        assert!(
            bridge.accessories_dispatch(cmd.clone()).is_err(),
            "expected refusal for {cmd}"
        );
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), rev);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    // Exercise every single AccessoryKind shape parameter + material slot.
    let shape_cases: Vec<(&str, Vec<Value>)> = vec![
        (
            "leg_strap",
            vec![
                json!({"kind": "leg_strap", "field": {"name": "profile", "value": StrapProfile::Piped}}),
                json!({"kind": "leg_strap", "field": {"name": "width", "value": 0.032}}),
                json!({"kind": "leg_strap", "field": {"name": "thickness", "value": 0.004}}),
                json!({"kind": "leg_strap", "field": {"name": "layers", "value": 3}}),
                json!({"kind": "leg_strap", "field": {"name": "squish", "value": 0.75}}),
            ],
        ),
        (
            "garter_belt",
            vec![
                json!({"kind": "garter_belt", "field": {"name": "strap_count", "value": 6}}),
                json!({"kind": "garter_belt", "field": {"name": "waist_s", "value": 0.90}}),
                json!({"kind": "garter_belt", "field": {"name": "strap_width", "value": 0.016}}),
                json!({"kind": "garter_belt", "field": {"name": "track_welt", "value": false}}),
                json!({"kind": "garter_belt", "field": {"name": "include_hardware", "value": true}}),
            ],
        ),
        (
            "cross_lacing",
            vec![
                json!({"kind": "cross_lacing", "field": {"name": "crossings", "value": 8}}),
                json!({"kind": "cross_lacing", "field": {"name": "span_deg", "value": 90.0}}),
                json!({"kind": "cross_lacing", "field": {"name": "ribbon_width", "value": 0.014}}),
                json!({"kind": "cross_lacing", "field": {"name": "include_eyelets", "value": false}}),
            ],
        ),
        (
            "bow_ribbon",
            vec![
                json!({"kind": "bow_ribbon", "field": {"name": "loop_width", "value": 0.045}}),
                json!({"kind": "bow_ribbon", "field": {"name": "loop_puff", "value": 0.020}}),
                json!({"kind": "bow_ribbon", "field": {"name": "tail_length", "value": 0.085}}),
                json!({"kind": "bow_ribbon", "field": {"name": "double_layer", "value": true}}),
            ],
        ),
        (
            "hardware",
            vec![
                json!({"kind": "hardware", "field": {"name": "shape", "value": HardwareShape::PinBuckle}}),
                json!({"kind": "hardware", "field": {"name": "radius", "value": 0.024}}),
                json!({"kind": "hardware", "field": {"name": "tube_radius", "value": 0.004}}),
                json!({"kind": "hardware", "field": {"name": "tilt_deg", "value": -45.0}}),
            ],
        ),
        (
            "chain_drape",
            vec![
                json!({"kind": "chain_drape", "field": {"name": "full_wrap", "value": true}}),
                json!({"kind": "chain_drape", "field": {"name": "sag", "value": 0.05}}),
                json!({"kind": "chain_drape", "field": {"name": "link_count", "value": 32}}),
                json!({"kind": "chain_drape", "field": {"name": "thickness", "value": 0.003}}),
            ],
        ),
        (
            "lace_frill",
            vec![
                json!({"kind": "lace_frill", "field": {"name": "width", "value": 0.060}}),
                json!({"kind": "lace_frill", "field": {"name": "pleats", "value": 24}}),
                json!({"kind": "lace_frill", "field": {"name": "flare_deg", "value": 42.0}}),
                json!({"kind": "lace_frill", "field": {"name": "layers", "value": 2}}),
            ],
        ),
        (
            "charm",
            vec![
                json!({"kind": "charm", "field": {"name": "shape", "value": CharmShape::Star}}),
                json!({"kind": "charm", "field": {"name": "size", "value": 0.020}}),
                json!({"kind": "charm", "field": {"name": "drop_length", "value": 0.035}}),
            ],
        ),
    ];

    for (kind, params) in shape_cases {
        bridge.accessories_dispatch(json!({"op": "clear_all"})).unwrap();
        let added = bridge
            .accessories_dispatch(json!({"op": "add_primitive", "kind": kind}))
            .unwrap();
        let id = added["selected_accessory"].as_str().unwrap().to_owned();
        for param in params {
            bridge
                .accessories_dispatch(json!({"op": "set_shape_param", "id": id, "param": param}))
                .unwrap();
        }
    }

    // Single item AttachTo must be refused atomically.
    bridge.accessories_dispatch(json!({"op": "clear_all"})).unwrap();
    let solo = bridge
        .accessories_dispatch(json!({"op": "add_primitive", "kind": "leg_strap"}))
        .unwrap();
    let strap_id = solo["selected_accessory"].as_str().unwrap().to_owned();
    refuse(json!({"op": "set_anchor_mode", "id": strap_id, "mode": "attach_to"}));

    // Hardware material slot on non-compound item must be refused.
    refuse(json!({"op": "apply_material_preset", "id": strap_id, "hardware": true, "preset": AccessoryMaterialPreset::Gold}));
    refuse(json!({"op": "set_material_color", "id": strap_id, "hardware": true, "rgb": [0.5, 0.5, 0.5]}));
    refuse(json!({"op": "set_material_scalar", "id": strap_id, "hardware": true, "field": "metalness", "value": 0.8}));

    // Compound item (GarterBelt) accepts both primary and hardware material edits.
    let belt_snap = bridge
        .accessories_dispatch(json!({"op": "add_primitive", "kind": "garter_belt"}))
        .unwrap();
    let belt_id = belt_snap["selected_accessory"].as_str().unwrap().to_owned();

    // Material-only changes preserve the actual native geometry cache key.
    // This is a key invariant, not a claim about observed GPU rebuild counts.
    let geometry_key = |snapshot: &Value| {
        serde_json::from_value::<Recipe>(snapshot["recipe"].clone())
            .unwrap().accessories_geometry_key()
    };
    let geometry_before = geometry_key(&belt_snap);
    for hardware in [false, true] {
        let p = bridge
            .accessories_dispatch(json!({
                "op": "apply_material_preset",
                "id": belt_id,
                "hardware": hardware,
                "preset": if hardware { AccessoryMaterialPreset::RoseGold } else { AccessoryMaterialPreset::Velvet }
            }))
            .unwrap();
        let c = bridge
            .accessories_dispatch(json!({
                "op": "set_material_color",
                "id": belt_id,
                "hardware": hardware,
                "rgb": [0.24, 0.045, 0.075]
            }))
            .unwrap();
        assert_eq!(geometry_key(&p), geometry_before);
        assert_eq!(geometry_key(&c), geometry_before);
        for (field, val) in [
            ("metalness", 0.65),
            ("roughness", 0.32),
            ("coat_weight", 0.45),
            ("fuzz_weight", 0.55),
        ] {
            let s = bridge
                .accessories_dispatch(json!({
                    "op": "set_material_scalar",
                    "id": belt_id,
                    "hardware": hardware,
                    "field": field,
                    "value": val
                }))
                .unwrap();
            let slot = if hardware {
                &find_ui(&s, &belt_id)["effective_hardware_material"]
            } else {
                &find_acc(&s, &belt_id)["material"]
            };
            assert!((slot[field].as_f64().unwrap() - val).abs() < 1e-5);
            assert_eq!(geometry_key(&s), geometry_before);
        }
        assert!(p["recipe"]["accessories"].is_array());
        assert!(c["recipe"]["accessories"].is_array());
    }

    // Comprehensive atomic refusals.
    bridge
        .accessories_dispatch(json!({"op": "set_anchor_mode", "id": strap_id, "mode": "attach_to"}))
        .unwrap();
    for bad in [
        json!({"op": "apply_kit", "id": "nonexistent_kit"}),
        json!({"op": "select", "id": "missing_id"}),
        json!({"op": "set_enabled", "id": "missing_id", "enabled": false}),
        json!({"op": "duplicate", "id": "missing_id"}),
        json!({"op": "delete", "id": "missing_id"}),
        json!({"op": "reorder", "id": strap_id, "to_index": 99}),
        json!({"op": "set_anchor_parent", "id": strap_id, "parent_id": strap_id}),
        json!({"op": "set_anchor_parent", "id": belt_id, "parent_id": strap_id}), // belt not AttachTo
        json!({"op": "set_anchor_socket", "id": belt_id, "socket": "front"}),    // belt not AttachTo
        json!({"op": "set_anchor_s", "id": strap_id, "value": 0.50}),            // AttachTo max 0.25
        json!({"op": "set_anchor_s", "id": strap_id, "value": f64::NAN}),
        json!({"op": "set_anchor_theta", "id": strap_id, "value": 181.0}),
        json!({"op": "set_anchor_normal_offset", "id": strap_id, "value": 0.025}),
        json!({"op": "set_shape_param", "id": strap_id, "param": {"kind": "charm", "field": {"name": "size", "value": 0.01}}}),
        json!({"op": "set_shape_param", "id": belt_id, "param": {"kind": "garter_belt", "field": {"name": "strap_count", "value": 5}}}),
        json!({"op": "set_shape_param", "id": strap_id, "param": {"kind": "leg_strap", "field": {"name": "width", "value": 0.001}}}),
        json!({"op": "set_shape_param", "id": strap_id, "param": {"kind": "leg_strap", "field": {"name": "layers", "value": 4}}}),
        json!({"op": "set_material_color", "id": belt_id, "hardware": false, "rgb": [-0.1, 0.2, 0.3]}),
        json!({"op": "set_material_scalar", "id": belt_id, "hardware": false, "field": "roughness", "value": 0.02}),
        json!({"op": "set_material_scalar", "id": belt_id, "hardware": false, "field": "metalness", "value": 1.2}),
        json!({"op": "clear_all", "unexpected": 1}),
        json!({"op": "unknown_op"}),
    ] {
        refuse(bad);
    }

    // Cycle refusal: belt_id -> strap_id when strap_id is already attached to belt_id.
    refuse(json!({"op": "set_anchor_mode", "id": belt_id, "mode": "attach_to"}));

    StudioBridge::reset_session(key);
}
