use std::path::PathBuf;

use reachin_core::{BodyInputOrientation, BodyInputUnits, BuiltinMannequin, MannequinFinish};
use reachin_studio::bridge::StudioBridge;
use reachin_studio::bridge::session_store;
use serde_json::{Value, json};

fn serialized<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn body_bridge_models_finish_joints_draft_and_allowlist_enforcement() {
    let key = "body-bridge-regression".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());

    bridge.set_camera_viewpoint(4);
    bridge.wear_dispatch(json!({"op": "select", "index": 1})).unwrap();
    bridge
        .accessories_dispatch(json!({"op": "apply_kit", "id": "french_garter"}))
        .unwrap();
    let baseline = bridge.snapshot().unwrap();
    let camera_rev = bridge.camera_revision();

    let assert_preserved = |snap: &Value| {
        assert_eq!(snap["wear"], baseline["wear"]);
        assert_eq!(snap["recipe"]["accessories"], baseline["recipe"]["accessories"]);
        assert_eq!(snap["active_camera"], baseline["active_camera"]);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    let refuse = |cmd: Value| {
        let before = bridge.snapshot().unwrap();
        let rev = bridge.recipe_revision();
        assert!(
            bridge.body_dispatch(cmd.clone()).is_err(),
            "expected refusal for {cmd}"
        );
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), rev);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    // Built-in mannequins & finish.
    for mannequin in BuiltinMannequin::ALL {
        let res = bridge
            .body_dispatch(json!({"op": "choose_builtin", "mannequin": mannequin}))
            .unwrap();
        assert_eq!(res["recipe"]["pose"]["mannequin"], serialized(mannequin));
        assert_eq!(res["body_ui"]["external_selected"], json!(false));
        assert_eq!(res["body_ui"]["has_external_path"], json!(false));
        assert_preserved(&res);
    }

    for finish in MannequinFinish::ALL {
        let res = bridge
            .body_dispatch(json!({"op": "set_finish", "finish": finish}))
            .unwrap();
        assert_eq!(res["recipe"]["pose"]["mannequin_finish"], serialized(finish));
        assert_preserved(&res);
    }

    // Refresh local mannequins & reject arbitrary paths not in allowlist.
    let refreshed = bridge
        .body_dispatch(json!({"op": "refresh_local_mannequins"}))
        .unwrap();
    assert!(refreshed["local_mannequins"].is_array());
    refuse(json!({"op": "select_local_mannequin", "path": "C:/Windows/System32/evil.obj"}));
    refuse(json!({"op": "select_local_mannequin", "path": "local_mannequins/unlisted.glb"}));
    refuse(json!({"op": "select_local_mannequin", "path": "local_mannequins/notes.txt"}));
    refuse(json!({"op": "select_local_mannequin", "path": "   "}));

    // Staging without external body must refuse atomically.
    refuse(json!({"op": "stage_orientation", "orientation": BodyInputOrientation::ZUpPositiveY}));
    refuse(json!({"op": "stage_units", "units": BodyInputUnits::Mm}));
    refuse(json!({"op": "apply_body_input"}));

    // Seed an allowlisted local mannequin directly on the session controller to test selection & draft flow.
    let handle = session_store::attach_or_create(&key);
    {
        let mut ctrl = handle.controller.lock().unwrap();
        ctrl.local_mannequins = vec![PathBuf::from("local_mannequins/quinn_test.glb")];
    }

    let selected_local = bridge
        .body_dispatch(json!({
            "op": "select_local_mannequin",
            "path": "local_mannequins/quinn_test.glb"
        }))
        .unwrap();
    assert_eq!(
        selected_local["recipe"]["body_mesh_path"],
        json!("local_mannequins/quinn_test.glb")
    );
    assert_eq!(selected_local["body_ui"]["external_selected"], json!(true));
    assert_eq!(selected_local["body_ui"]["has_external_path"], json!(true));
    assert_eq!(selected_local["body_ui"]["body_input_label"], json!("自动推断"));
    assert_preserved(&selected_local);

    // Stage orientation & units -> 0 recipe_revision bumps!
    let rev_before_stage = bridge.recipe_revision();
    // Staging units while orientation is Auto (None) must refuse.
    refuse(json!({"op": "stage_units", "units": BodyInputUnits::Cm}));

    let staged_ori = bridge
        .body_dispatch(json!({
            "op": "stage_orientation",
            "orientation": BodyInputOrientation::ZUpPositiveY
        }))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev_before_stage);
    assert_eq!(staged_ori["body_input_dirty"], json!(true));
    assert_eq!(staged_ori["body_input_can_apply"], json!(false));

    // Applying incomplete orientation-only draft must refuse atomically (including export_status!).
    refuse(json!({"op": "apply_body_input"}));

    let staged_units = bridge
        .body_dispatch(json!({"op": "stage_units", "units": BodyInputUnits::Mm}))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev_before_stage);
    assert_eq!(staged_units["body_input_dirty"], json!(true));
    assert_eq!(staged_units["body_input_can_apply"], json!(true));

    // Cancel draft restores clean state with 0 recipe_revision bumps.
    let cancelled = bridge
        .body_dispatch(json!({"op": "cancel_body_input_draft"}))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev_before_stage);
    assert_eq!(cancelled["body_input_dirty"], json!(false));
    assert!(cancelled["body_input_draft"]["orientation"].is_null());

    // Re-stage and apply -> bumps recipe_revision and updates body_input_label.
    bridge
        .body_dispatch(json!({
            "op": "stage_orientation",
            "orientation": BodyInputOrientation::YUpNegativeZ
        }))
        .unwrap();
    bridge
        .body_dispatch(json!({"op": "stage_units", "units": BodyInputUnits::Cm}))
        .unwrap();
    let applied = bridge
        .body_dispatch(json!({"op": "apply_body_input"}))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev_before_stage + 1);
    assert_eq!(applied["body_input_dirty"], json!(false));
    assert_eq!(applied["body_ui"]["body_input_label"], json!("Y 上 / −Z 前 · cm"));
    assert_preserved(&applied);

    // Reset to builtin clears external path and body_input.
    let reset = bridge
        .body_dispatch(json!({"op": "reset_to_builtin"}))
        .unwrap();
    assert_eq!(reset["body_ui"]["external_selected"], json!(false));
    assert_eq!(reset["body_ui"]["has_external_path"], json!(false));
    assert!(reset["recipe"]["body_mesh_path"].is_null());
    assert!(reset["recipe"].get("body_input").is_none());
    assert_preserved(&reset);

    // Animation, transition, joints, and zero_pose_joints.
    let walk = bridge
        .body_dispatch(json!({"op": "set_animate_walk", "enabled": true}))
        .unwrap();
    assert_eq!(walk["recipe"]["pose"]["animate_walk"], json!(true));

    let trans = bridge
        .body_dispatch(json!({"op": "set_transition_duration", "seconds": 0.75}))
        .unwrap();
    assert!((trans["recipe"]["pose"]["transition_duration"].as_f64().unwrap() - 0.75).abs() < 1e-6);

    assert_eq!(trans["body_ui"]["has_nonzero_joints"], json!(false));
    let knee = bridge
        .body_dispatch(json!({"op": "set_knee_bend", "value": 0.45}))
        .unwrap();
    assert_eq!(knee["body_ui"]["has_nonzero_joints"], json!(true));
    let hip = bridge
        .body_dispatch(json!({"op": "set_hip_shift", "value": -0.35}))
        .unwrap();
    assert!((hip["recipe"]["pose"]["hip_shift"].as_f64().unwrap() + 0.35).abs() < 1e-6);
    let heel = bridge
        .body_dispatch(json!({"op": "set_heel_arch", "value": 0.60}))
        .unwrap();
    assert!((heel["recipe"]["pose"]["heel_arch"].as_f64().unwrap() - 0.60).abs() < 1e-6);

    let zeroed = bridge
        .body_dispatch(json!({"op": "zero_pose_joints"}))
        .unwrap();
    assert_eq!(zeroed["body_ui"]["has_nonzero_joints"], json!(false));
    assert_eq!(zeroed["recipe"]["pose"]["knee_bend"], json!(0.0));
    assert_eq!(zeroed["recipe"]["pose"]["hip_shift"], json!(0.0));
    assert_eq!(zeroed["recipe"]["pose"]["heel_arch"], json!(0.0));
    assert_preserved(&zeroed);

    // Out-of-range, NaN, and unknown field refusals.
    for bad in [
        json!({"op": "set_transition_duration", "seconds": -0.1}),
        json!({"op": "set_transition_duration", "seconds": 1.25}),
        json!({"op": "set_transition_duration", "seconds": f64::NAN}),
        json!({"op": "set_knee_bend", "value": -0.01}),
        json!({"op": "set_knee_bend", "value": 1.01}),
        json!({"op": "set_hip_shift", "value": -1.01}),
        json!({"op": "set_hip_shift", "value": 1.01}),
        json!({"op": "set_heel_arch", "value": -0.05}),
        json!({"op": "set_heel_arch", "value": 1.05}),
        json!({"op": "choose_builtin", "mannequin": "unknown_body"}),
        json!({"op": "set_finish", "finish": "chrome"}),
        json!({"op": "zero_pose_joints", "extra": true}),
        json!({"op": "unknown_body_op"}),
    ] {
        refuse(bad);
    }

    // Verify BodyUiMeta status label reflects live ready / error states.
    {
        let mut ctrl = handle.controller.lock().unwrap();
        ctrl.body_mesh_pending = false;
        ctrl.body_mesh_error = None;
    }
    let ready = bridge.snapshot().unwrap();
    assert!(
        ready["body_ui"]["mannequin_status_label"]
            .as_str()
            .unwrap()
            .starts_with("所选人台：")
    );
    {
        let mut ctrl = handle.controller.lock().unwrap();
        ctrl.body_mesh_error = Some("invalid mesh".to_owned());
    }
    let errored = bridge.snapshot().unwrap();
    assert_eq!(
        errored["body_ui"]["mannequin_status_label"],
        json!("人台未加载：invalid mesh")
    );

    StudioBridge::reset_session(key);
}
