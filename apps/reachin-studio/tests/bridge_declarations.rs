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
        "openBodyImportDialog(): Promise<",
        "openHdriDialog(): Promise<",
        "openRecipeDialog(): Promise<",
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
