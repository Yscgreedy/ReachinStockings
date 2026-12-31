use nsh_gpu::GpuRenderer;
use reachin_studio::bridge::StudioBridge;
use reachin_studio::bridge::session_store::StudioViewportAdapter;

#[test]
fn native_module_generates_complete_typescript_declarations() {
    let reg = reachin_studio::registry();
    assert_eq!(reg.undocumented(), Vec::<String>::new());
    let ts = nsh_core::element::declarations(&reg, &[]);
    for expected in [
        "export declare class StudioBridge {",
        "static attachOrCreate(sessionKey: string): StudioBridge;",
        "static resetSession(sessionKey: string): void;",
        "get sessionId(): number;",
        "get recipeRevision(): number;",
        "get cameraRevision(): number;",
        "get attachCount(): number;",
        "get rendererCreateCount(): number;",
        "snapshot():",
        "syncStats():",
        "getYarnCrossSection():",
        "getTensionCurve():",
        "setManualDenier(denier: number): number;",
        "setDenierLinked(linked: boolean): void;",
        "applyPreset(id: string): boolean;",
        "setCutType(cut: string): void;",
        "orbit(dx: number, dy: number): boolean;",
        "panVertical(dx: number, dy: number): boolean;",
        "zoom(dy: number): void;",
        "setCameraViewpoint(index: number): void;",
        "resetCamera(): void;",
        "stepTurntable(deltaYaw: number): void;",
        "toggleBundle(filter: boolean): void;",
        "playDynamicSequence(): void;",
        "toggleDynamicPause(): void;",
        "resetDynamicSimulation(): void;",
        "setStyleProfile(profile: string): void;",
        "toggleWireframe(): void;",
        "cyclePosePreset(): void;",
        "toggleWalk(): void;",
        "wearDispatch(",
        "materialDispatch(",
        "materialOverrideDispatch(",
        "sceneDispatch(",
        "styleDispatch(",
        "accessoriesDispatch(",
        "bodyDispatch(",
        "exportDispatch(",
        "openBodyImportDialog(): Promise<",
        "openHdriDialog(): Promise<",
        "openRecipeDialog(): Promise<",
        "openFrozenProductDialog(): Promise<",
        "saveRecipeDialog(): Promise<",
        "openAccessoryKitDialog(): Promise<",
        "saveAccessoryKitDialog(): Promise<",
        "openExportFolderDialog(): Promise<",
    ] {
        assert!(ts.contains(expected), "missing {expected:?} in:\n{ts}");
    }
    assert!(
        reg.registered_gpu_renderer("reachin.viewport").is_some(),
        "reachin.viewport GPU renderer must be registered"
    );
}

#[test]
fn session_store_preserves_state_across_bridge_reattach_and_counts_adapter_binds() {
    let key = "bridge-reattach-rust-test";
    StudioBridge::reset_session(key.to_owned());

    let first = StudioBridge::attach_or_create(key.to_owned());
    let id1 = first.session_id();
    assert_eq!(first.attach_count(), 1);
    assert_eq!(first.renderer_create_count(), 0);
    let initial = first.snapshot().expect("default snapshot serializes");
    assert!(initial["recipe"]["export"].get("optics_v1").is_none());
    assert!(initial["recipe"]["export"].get("render_triangle_budget").is_none());
    assert!(initial["recipe"].get("accessories").is_none());

    let rev0 = first.recipe_revision();
    let cam0 = first.camera_revision();
    let applied = first.set_manual_denier(80.0);
    assert!((applied - 80.0).abs() < 1e-4);
    assert!(first.orbit(12.0, -4.0));
    assert_eq!(first.recipe_revision(), rev0 + 1);
    assert_eq!(first.camera_revision(), cam0 + 1);

    let mut adapter = StudioViewportAdapter::new();
    let id_json = serde_json::json!(id1);
    adapter.set_prop("sessionId", Some(&id_json));
    assert_eq!(adapter.bound_session_id(), Some(id1));
    assert_eq!(first.renderer_create_count(), 1);

    // Dropping the handle does not evict the Rust-host session.
    drop(first);
    let second = StudioBridge::attach_or_create(key.to_owned());
    let id2 = second.session_id();
    assert_eq!(id2, id1);
    assert_eq!(second.attach_count(), 2);
    assert_eq!(second.recipe_revision(), rev0 + 1);
    assert_eq!(second.camera_revision(), cam0 + 1);

    let snap = second.snapshot().expect("snapshot serializes");
    let denier = snap["recipe"]["textile"]["denier"]
        .as_f64()
        .expect("numeric denier in snapshot");
    assert!((denier - 80.0).abs() < 1e-4);

    adapter.set_prop("sessionId", Some(&id_json));
    assert_eq!(second.renderer_create_count(), 1);

    // A second viewport reuses controller state but constructs its own adapter.
    drop(adapter);
    let mut replacement = StudioViewportAdapter::new();
    replacement.set_prop("sessionId", Some(&id_json));
    assert_eq!(replacement.bound_session_id(), Some(id1));
    assert_eq!(second.renderer_create_count(), 2);
    assert_eq!(second.recipe_revision(), rev0 + 1);
    assert_eq!(second.camera_revision(), cam0 + 1);

    drop(second);
    StudioBridge::reset_session(key.to_owned());
}

#[test]
fn material_override_bridge_checks_all_eight_fields_before_mutating() {
    use serde_json::json;
    let key = "bridge-material-override-test";
    StudioBridge::reset_session(key.to_owned());
    let bridge = StudioBridge::attach_or_create(key.to_owned());
    bridge.set_camera_viewpoint(2);
    bridge.wear_dispatch(json!({"op":"select","index":1})).unwrap();
    let baseline = bridge.snapshot().unwrap();
    assert_eq!(baseline["active_camera"], 2);
    assert_eq!(baseline["wear"]["selected"], 1);
    let camera_rev = bridge.camera_revision();
    let fields = [
        ("CoatWeight", "coat_weight_override", "coat_weight"),
        ("CoatRoughness", "coat_roughness_override", "coat_roughness"),
        ("SpecularRoughness", "specular_roughness_override", "specular_roughness"),
        ("SpecularWeight", "specular_weight_override", "specular_weight"),
        ("Anisotropy", "anisotropy_override", "specular_roughness_anisotropy"),
        ("AxisRotation", "axis_rotation_override", "axis_rotation_half_turns"),
        ("MicroNormal", "micro_normal_override", "micro_normal_gain"),
        ("RoughnessVariation", "roughness_variation_override", "roughness_variation"),
    ];
    let refuse = |command| {
        let before = bridge.snapshot().unwrap();
        let recipe_rev = bridge.recipe_revision();
        assert!(bridge.material_override_dispatch(command).is_err());
        let after = bridge.snapshot().unwrap();
        assert_eq!(before["recipe"], after["recipe"]);
        assert_eq!(before["openpbr"], after["openpbr"]);
        assert_eq!(before["wear"], after["wear"]);
        assert_eq!(before["active_preset"], after["active_preset"]);
        assert_eq!(before["active_camera"], after["active_camera"]);
        assert_eq!(bridge.recipe_revision(), recipe_rev);
        assert_eq!(bridge.camera_revision(), camera_rev);
    };
    refuse(json!({"op":"toggle","field":"Unknown"}));
    refuse(json!({"op":"set","field":"Unknown","value":0.5}));
    refuse(json!({"op":"toggle","field":"CoatWeight","value":0.5}));
    refuse(json!({"op":"replace","field":"CoatWeight","value":0.5}));
    for (field, slot, effective) in fields {
        refuse(json!({"op":"set","field":field,"value":0.5}));
        let rev = bridge.recipe_revision();
        let seeded = bridge.material_override_dispatch(json!({"op":"toggle","field":field})).unwrap();
        let seed = seeded["recipe"]["textile"][slot].as_f64().unwrap();
        let expected = baseline["openpbr"][effective].as_f64().unwrap();
        assert!((seed - expected).abs() < 1e-6, "{field}: {seed} != {expected}");
        assert_eq!(bridge.recipe_revision(), rev + 1);
        for bad in [json!(-0.01), json!(1.01), json!(null), json!("0.50"), json!(1e100)] {
            refuse(json!({"op":"set","field":field,"value":bad}));
        }
        for value in [0.0, 1.0, 0.37] {
            let res = bridge.material_override_dispatch(json!({"op":"set","field":field,"value":value})).unwrap();
            assert!((res["recipe"]["textile"][slot].as_f64().unwrap() - value).abs() < 1e-6);
            let effective_value = if field == "AxisRotation" && value == 1.0 { 0.0 } else { value };
            assert!((res["openpbr"][effective].as_f64().unwrap() - effective_value).abs() < 1e-6);
            let mut restored = res["recipe"].clone();
            restored["textile"].as_object_mut().unwrap().remove(slot);
            assert_eq!(restored, baseline["recipe"]);
            assert_eq!(res["wear"], baseline["wear"]);
            assert_eq!(res["active_camera"], baseline["active_camera"]);
            assert_eq!(bridge.camera_revision(), camera_rev);
        }
        let reattached = StudioBridge::attach_or_create(key.to_owned());
        assert_eq!(reattached.recipe_revision(), bridge.recipe_revision());
        assert_eq!(reattached.snapshot().unwrap()["recipe"], bridge.snapshot().unwrap()["recipe"]);
        let cleared = bridge.material_override_dispatch(json!({"op":"toggle","field":field})).unwrap();
        assert_eq!(cleared["recipe"], baseline["recipe"]);
        assert_eq!(cleared["openpbr"], baseline["openpbr"]);
        assert_eq!(cleared["wear"], baseline["wear"]);
        assert_eq!(cleared["active_camera"], baseline["active_camera"]);
    }
    StudioBridge::reset_session(key.to_owned());
}
