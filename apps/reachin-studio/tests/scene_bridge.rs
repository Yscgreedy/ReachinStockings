use reachin_core::{ACCESSORY_KITS, BuiltinMannequin, CutType, LightingPreset, find_accessory_kit};
use reachin_studio::bridge::StudioBridge;
use serde_json::{Value, json};

fn serialized<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn scene_bridge_bundled_commands_and_refusals_preserve_unrelated_state() {
    let key = "scene-bridge-regression".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());
    bridge.set_camera_viewpoint(2);
    bridge.set_manual_denier(80.);
    bridge.wear_dispatch(json!({"op":"select","index":1})).unwrap();
    let baseline = bridge.snapshot().unwrap();
    let camera_rev = bridge.camera_revision();
    let session = bridge.session_id();
    assert_eq!(baseline["recipe"]["textile"]["denier"], 80.);
    assert_eq!(baseline["wear"]["selected"], 1);

    let invariant = |state: &Value| {
        assert_eq!(state["wear"], baseline["wear"]);
        assert_eq!(state["active_camera"], baseline["active_camera"]);
        assert_eq!(state["recipe"]["textile"], baseline["recipe"]["textile"]);
        assert_eq!(state["recipe"]["industrial"], baseline["recipe"]["industrial"]);
        assert_eq!(state["denier_linked"], baseline["denier_linked"]);
        assert_eq!(bridge.camera_revision(), camera_rev);
        assert_eq!(bridge.session_id(), session);
    };
    let refuse = |command| {
        let before = bridge.snapshot().unwrap();
        let revision = bridge.recipe_revision();
        assert!(bridge.scene_dispatch(command).is_err());
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), revision);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };
    for bad in [
        json!({"op":"choose_builtin","mannequin":"missing"}),
        json!({"op":"choose_builtin","mannequin":"cc0_female_standard","path":"external.obj"}),
        json!({"op":"set_cut","cut":"invalid"}),
        json!({"op":"set_lighting","lighting":"invalid"}),
        json!({"op":"set_lighting","lighting":"high_key","extra":true}),
        json!({"op":"apply_kit","id":"nonexistent"}),
        json!({"op":"apply_kit","id":"french_garter","path":"kit.json"}),
        json!({"op":"clear_accessories","id":"french_garter"}),
        json!({"op":"set_cut","cut":null}),
        json!({"op":"replace","recipe":{}}),
    ] {
        refuse(bad);
    }

    for body in BuiltinMannequin::ALL {
        let before = bridge.snapshot().unwrap();
        let res = bridge.scene_dispatch(json!({"op":"choose_builtin","mannequin":body})).unwrap();
        assert_eq!(res["recipe"]["pose"]["mannequin"], serialized(body));
        assert!(res["recipe"]["body_mesh_path"].is_null());
        assert_ne!(res["recipe"]["body_mesh_required"], true);
        assert!(res["recipe"]["body_input"].is_null());
        assert!(res["body_mesh_pending"].as_bool().unwrap());
        assert_eq!(res["recipe"]["silhouette"], before["recipe"]["silhouette"]);
        assert_eq!(res["recipe"]["style"], before["recipe"]["style"]);
        invariant(&res);
    }
    let before = bridge.snapshot().unwrap();
    for (cut, end) in CutType::ALL.into_iter().zip([0.24, 0.48, 0.62, 0.66, 0.90]) {
        let res = bridge.scene_dispatch(json!({"op":"set_cut","cut":cut})).unwrap();
        assert_eq!(res["recipe"]["silhouette"]["cut_type"], serialized(cut));
        assert!((res["recipe"]["silhouette"]["s_end"].as_f64().unwrap() - end).abs() < 1e-6);
        assert_eq!(res["recipe"]["pose"], before["recipe"]["pose"]);
        assert_eq!(res["recipe"]["style"], before["recipe"]["style"]);
        invariant(&res);
    }
    let before = bridge.snapshot().unwrap();
    for lighting in LightingPreset::ALL {
        let res = bridge.scene_dispatch(json!({"op":"set_lighting","lighting":lighting})).unwrap();
        let mut expected_recipe = before["recipe"].clone();
        expected_recipe["style"]["lighting"] = serialized(lighting);
        assert_eq!(res["recipe"], expected_recipe);
        invariant(&res);
    }
    let restored = bridge.scene_dispatch(json!({"op":"set_lighting","lighting":before["recipe"]["style"]["lighting"]})).unwrap();
    assert_eq!(restored["recipe"], before["recipe"]);
    for kit in ACCESSORY_KITS {
        let expected: Vec<_> = find_accessory_kit(kit.id).unwrap().accessories.into_iter().map(|a| a.id).collect();
        let res = bridge.scene_dispatch(json!({"op":"apply_kit","id":kit.id})).unwrap();
        let ids: Vec<_> = res["recipe"]["accessories"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_owned()).collect();
        assert_eq!(ids, expected);
        assert_eq!(res["selected_accessory"], json!(expected[0]));
        assert!(res["export_status"].as_str().unwrap().starts_with("已应用配饰方案"));
        assert!(res["body_mesh_pending"].as_bool().unwrap());
        invariant(&res);
        refuse(json!({"op":"apply_kit","id":"not_a_kit"}));
    }
    let cleared = bridge.scene_dispatch(json!({"op":"clear_accessories"})).unwrap();
    assert!(cleared["recipe"]["accessories"].as_array().is_none_or(Vec::is_empty));
    assert!(cleared["selected_accessory"].is_null());
    invariant(&cleared);
    let reattached = StudioBridge::attach_or_create(key.clone());
    assert_eq!(reattached.session_id(), session);
    assert_eq!(reattached.snapshot().unwrap(), cleared);
    drop(reattached);
    drop(bridge);
    StudioBridge::reset_session(key);
}
