use std::fs;

use reachin_core::product::ProductDocument;
use reachin_core::product_library::{ProductLibrary, Provenance};
use reachin_core::{ExportFitBasis, NormalConvention};
use reachin_studio::bridge::StudioBridge;
use reachin_studio::bridge::session_store;
use serde_json::{Value, json};

fn serialized<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn export_bridge_profile_budget_optics_and_atomic_refusals() {
    let key = "export-bridge-regression".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());

    bridge.set_camera_viewpoint(3);
    bridge
        .wear_dispatch(json!({"op": "select", "index": 1}))
        .unwrap();
    bridge
        .accessories_dispatch(json!({"op": "apply_kit", "id": "french_garter"}))
        .unwrap();
    let baseline = bridge.snapshot().unwrap();
    let camera_rev = bridge.camera_revision();

    assert_eq!(baseline["export_ui"]["frozen_recipe_copy"], json!(false));
    assert_eq!(
        baseline["export_ui"]["render_budget_label"],
        json!("关闭（沿用原有导出）")
    );
    assert_eq!(
        baseline["export_ui"]["is_custom_render_budget"],
        json!(false)
    );
    assert_eq!(
        baseline["export_ui"]["resolutions"],
        json!([256, 512, 1024, 2048, 4096])
    );

    let assert_preserved = |snap: &Value| {
        assert_eq!(snap["wear"], baseline["wear"]);
        assert_eq!(
            snap["recipe"]["accessories"],
            baseline["recipe"]["accessories"]
        );
        assert_eq!(snap["active_camera"], baseline["active_camera"]);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    let refuse_no_mutation = |cmd: Value| {
        let before = bridge.snapshot().unwrap();
        let rev = bridge.recipe_revision();
        assert!(
            bridge.export_dispatch(cmd.clone()).is_err(),
            "expected refusal for {cmd}"
        );
        assert_eq!(bridge.snapshot().unwrap(), before);
        assert_eq!(bridge.recipe_revision(), rev);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };

    // 1. Normal convention & fit basis.
    for conv in [NormalConvention::OpenGL, NormalConvention::DirectX] {
        let res = bridge
            .export_dispatch(json!({"op": "set_normal_convention", "convention": conv}))
            .unwrap();
        assert_eq!(
            res["recipe"]["export"]["normal_convention"],
            serialized(conv)
        );
        assert_preserved(&res);
    }

    let neutral = bridge
        .export_dispatch(json!({
            "op": "set_fit_basis",
            "basis": ExportFitBasis::TargetNeutral
        }))
        .unwrap();
    assert_eq!(
        neutral["recipe"]["export"]["fit_basis"],
        serialized(ExportFitBasis::TargetNeutral)
    );
    assert_preserved(&neutral);
    let preview = bridge
        .export_dispatch(json!({
            "op": "set_fit_basis",
            "basis": ExportFitBasis::PreviewShape
        }))
        .unwrap();
    assert!(preview["recipe"]["export"].get("fit_basis").is_none());
    assert_preserved(&preview);

    // 2. Macro resolution allowlist + Optics V1 non-clamping hint contract.
    for res in [256_u32, 512, 1024, 2048, 4096] {
        let snap = bridge
            .export_dispatch(json!({"op": "set_macro_resolution", "resolution": res}))
            .unwrap();
        assert_eq!(snap["recipe"]["export"]["macro_resolution"], json!(res));
        assert_preserved(&snap);
    }
    for bad_res in [0_u32, 128, 768, 3000, 8192] {
        refuse_no_mutation(json!({"op": "set_macro_resolution", "resolution": bad_res}));
    }

    // Enabling Optics V1 at 4096 MUST NOT auto-clamp macro_resolution.
    let optics_warn = bridge
        .export_dispatch(json!({"op": "set_optics_v1", "enabled": true}))
        .unwrap();
    assert_eq!(optics_warn["recipe"]["export"]["optics_v1"], json!(true));
    assert_eq!(
        optics_warn["recipe"]["export"]["macro_resolution"],
        json!(4096)
    );
    assert_eq!(optics_warn["optics_resolution_valid"], json!(false));
    assert!(
        optics_warn["optics_export_hint"]
            .as_str()
            .unwrap()
            .contains("4096")
    );
    assert_preserved(&optics_warn);

    let optics_valid = bridge
        .export_dispatch(json!({"op": "set_macro_resolution", "resolution": 1024}))
        .unwrap();
    assert_eq!(optics_valid["optics_resolution_valid"], json!(true));
    assert!(
        optics_valid["optics_export_hint"]
            .as_str()
            .unwrap()
            .contains("Blender")
    );

    let optics_off = bridge
        .export_dispatch(json!({"op": "set_optics_v1", "enabled": false}))
        .unwrap();
    assert!(optics_off["recipe"]["export"].get("optics_v1").is_none());
    assert_eq!(optics_off["optics_resolution_valid"], json!(true));

    // 3. Weighted sheen, topology strictness, and display scene switches.
    let sheen = bridge
        .export_dispatch(json!({"op": "set_gltf_weighted_sheen", "enabled": true}))
        .unwrap();
    assert_eq!(sheen["recipe"]["export"]["gltf_weighted_sheen"], json!(true));
    let topo = bridge
        .export_dispatch(json!({"op": "set_require_style_topology", "strict": true}))
        .unwrap();
    assert_eq!(
        topo["recipe"]["export"]["require_style_topology"],
        json!(true)
    );
    let display = bridge
        .export_dispatch(json!({"op": "set_display_scene", "enabled": true}))
        .unwrap();
    assert_eq!(display["recipe"]["export"]["display_scene"], json!(true));
    assert_preserved(&display);

    // 4. Render budget presets & strict custom target (0 recipe_revision bumps!).
    let rev_before_budget = bridge.recipe_revision();
    for (preset, expected_label, expected_mode) in [
        ("original", "原始面数（校验回执）", Some("original")),
        ("fourfold", "原始面数 ×4", Some("4x")),
        ("sixteenfold", "原始面数 ×16", Some("16x")),
        ("off", "关闭（沿用原有导出）", None),
    ] {
        let res = bridge
            .export_dispatch(json!({"op": "set_render_budget_preset", "preset": preset}))
            .unwrap();
        assert_eq!(bridge.recipe_revision(), rev_before_budget);
        assert_eq!(res["export_ui"]["render_budget_label"], json!(expected_label));
        assert_eq!(res["export_ui"]["is_custom_render_budget"], json!(false));
        assert!(res["render_budget_error"].is_null());
        if let Some(mode) = expected_mode {
            assert_eq!(
                res["recipe"]["export"]["render_triangle_budget"]["mode"],
                json!(mode)
            );
        } else {
            assert!(
                res["recipe"]["export"]
                    .get("render_triangle_budget")
                    .is_none()
            );
        }
        assert_preserved(&res);
    }

    // Strict custom target refusals: NO clamping, 0 recipe_revision bump, sets render_budget_error.
    for bad in ["", "0", "-1", "1.5", "131073", "NaN"] {
        let prev_budget = bridge.snapshot().unwrap()["recipe"]["export"]
            .get("render_triangle_budget")
            .cloned();
        assert!(
            bridge
                .export_dispatch(json!({"op": "apply_custom_render_budget", "text": bad}))
                .is_err(),
            "expected invalid custom budget {bad:?} to fail"
        );
        let snap = bridge.snapshot().unwrap();
        assert_eq!(bridge.recipe_revision(), rev_before_budget);
        assert_eq!(
            snap["recipe"]["export"].get("render_triangle_budget").cloned(),
            prev_budget
        );
        assert!(snap["render_budget_error"].as_str().is_some());
        assert_preserved(&snap);
    }

    // Typing target clears render_budget_error without bumping recipe_revision.
    let typed = bridge
        .export_dispatch(json!({"op": "set_render_budget_target", "text": "40000"}))
        .unwrap();
    assert_eq!(bridge.recipe_revision(), rev_before_budget);
    assert_eq!(typed["render_budget_target"], json!("40000"));
    assert!(typed["render_budget_error"].is_null());

    // Valid custom targets (1, 40000, 131072) succeed with 0 recipe_revision bumps.
    for valid in ["1", "40000", "131072"] {
        let applied = bridge
            .export_dispatch(json!({"op": "apply_custom_render_budget", "text": valid}))
            .unwrap();
        assert_eq!(bridge.recipe_revision(), rev_before_budget);
        assert_eq!(applied["render_budget_target"], json!(valid));
        assert!(applied["render_budget_error"].is_null());
        assert_eq!(applied["export_ui"]["is_custom_render_budget"], json!(true));
        assert_eq!(
            applied["export_ui"]["render_budget_label"],
            json!(format!("自定义上限 {valid} 三角面"))
        );
        assert_eq!(
            applied["recipe"]["export"]["render_triangle_budget"]["mode"],
            json!("custom")
        );
        assert_preserved(&applied);
    }

    // 5. Export-in-flight lock blocks preset and custom budget changes without bumping revision.
    let handle = session_store::attach_or_create(&key);
    {
        let mut ctrl = handle.controller.lock().unwrap();
        ctrl.begin_export();
    }
    let locked_before = bridge.snapshot().unwrap();
    assert_eq!(locked_before["exporting"], json!(true));
    let preset_err = bridge
        .export_dispatch(json!({"op": "set_render_budget_preset", "preset": "off"}))
        .unwrap_err();
    assert!(preset_err.contains("正在导出"));
    assert_eq!(bridge.recipe_revision(), rev_before_budget);
    let custom_err = bridge
        .export_dispatch(json!({"op": "apply_custom_render_budget", "text": "20000"}))
        .unwrap_err();
    assert!(custom_err.contains("正在导出"));
    assert_eq!(bridge.recipe_revision(), rev_before_budget);
    assert_eq!(
        bridge.snapshot().unwrap()["recipe"]["export"]["render_triangle_budget"],
        locked_before["recipe"]["export"]["render_triangle_budget"]
    );
    {
        let mut ctrl = handle.controller.lock().unwrap();
        ctrl.exporting = false;
    }

    // 6. Unknown ops, unknown fields, and invalid enums refuse atomically.
    for bad in [
        json!({"op": "unknown_export_op"}),
        json!({"op": "set_optics_v1", "enabled": true, "extra": 1}),
        json!({"op": "set_normal_convention", "convention": "vulkan"}),
        json!({"op": "set_fit_basis", "basis": "custom"}),
        json!({"op": "set_render_budget_preset", "preset": "custom"}),
    ] {
        refuse_no_mutation(bad);
    }

    StudioBridge::reset_session(key);
}

#[test]
fn frozen_product_import_updates_export_ui_meta_and_enforces_fresh_copy_save_guard() {
    let key = "export-bridge-frozen-copy".to_owned();
    StudioBridge::reset_session(key.clone());
    let bridge = StudioBridge::attach_or_create(key.clone());
    let handle = session_store::attach_or_create(&key);

    let dir = std::env::temp_dir().join(format!(
        "reachin_export_bridge_frozen_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let source = include_str!("../../../validation/asset-v1/black.rsk.json");
    let doc = ProductDocument::migrate_json("bridge-frozen", source).unwrap();
    let mut lib = ProductLibrary::default();
    lib.insert(
        doc.clone(),
        Provenance {
            source: "bridge test fixture".into(),
            license: "MIT".into(),
        },
    )
    .unwrap();
    let frozen_json = lib.freeze(&doc.instance.key).unwrap();
    let frozen_path = dir.join("frozen-product.json");
    fs::write(&frozen_path, &frozen_json).unwrap();

    {
        let mut ctrl = handle.controller.lock().unwrap();
        ctrl.load_frozen_product_from_path(&frozen_path).unwrap();
    }

    let snap = bridge.snapshot().unwrap();
    assert_eq!(snap["export_ui"]["frozen_recipe_copy"], json!(true));
    assert!(
        snap["export_status"]
            .as_str()
            .unwrap()
            .contains("仅保存新配方文件")
    );

    // Overwriting the frozen source must be refused; saving to a new file succeeds once.
    let copy_path = dir.join("new-editable.rsk.json");
    {
        let mut ctrl = handle.controller.lock().unwrap();
        assert!(ctrl.save_recipe_to_path(&frozen_path).is_err());
        ctrl.save_recipe_to_path(&copy_path).unwrap();
        // Second save while still in frozen_recipe_copy mode cannot overwrite existing file.
        assert!(ctrl.save_recipe_to_path(&copy_path).is_err());
        // Reopening the saved recipe clears frozen_recipe_copy and restores normal save,
        // while keeping frozen_path protected against overwrite.
        ctrl.load_recipe_from_path(&copy_path).unwrap();
        assert!(ctrl.save_recipe_to_path(&copy_path).is_ok());
        assert!(ctrl.save_recipe_to_path(&frozen_path).is_err());
    }

    let restored = bridge.snapshot().unwrap();
    assert_eq!(restored["export_ui"]["frozen_recipe_copy"], json!(false));
    assert_eq!(fs::read_to_string(&frozen_path).unwrap(), frozen_json);

    let _ = fs::remove_dir_all(&dir);
    StudioBridge::reset_session(key);
}
