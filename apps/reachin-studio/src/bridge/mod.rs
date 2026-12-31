//! Thin NSH 0.11.1 `#[class]` bridge delegating 100% of Studio domain state
//! and mutations to `StudioController` via the host-owned `SessionStore`.

mod accessories;
mod body;
mod dialogs;
mod export;
mod material;
pub mod session_store;
mod style;

use nsh_core::JsonValue;
use nsh_core::prelude::{Instance, Registry, class};
use nsh_gpu::GpuRegistry;
use reachin_core::{BuiltinMannequin, CutType, LightingPreset, PatternType, PosePreset, StyleProfile, WeaveType};
use reachin_export::wear_targets::Adjustment;
use serde::Deserialize;

use crate::controller::{OpenPbrOverrideField, PoseAdjustmentField};
use crate::controller::wear::WearAction;

use self::session_store::{SessionHandle, StudioViewportAdapter};

/// Register `StudioBridge` and the `"reachin.viewport"` GPU renderer on `registry`.
pub fn register(registry: &mut Registry) {
    registry
        .class::<StudioBridge>()
        .gpu_renderer("reachin.viewport", StudioViewportAdapter::new);
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum WearBridgeCommand {
    SetPath { index: usize, value: String },
    SetPaths { paths: [String; 3] },
    SetOutput { value: String },
    SetCommand { value: String },
    Open,
    Select { index: usize },
    Step { delta: isize },
    HeightMm { delta: f64 },
    TwistDeg { delta: f64 },
    Reset,
    Command,
    Snapshot,
    Report,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum MaterialOverrideCommand {
    Toggle { field: OpenPbrOverrideField },
    Set { field: OpenPbrOverrideField, value: f64 },
}

/// Narrow authoring commands for bundled scene inputs only. No external paths.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum SceneCommand {
    ChooseBuiltin { mannequin: BuiltinMannequin },
    SetCut { cut: CutType },
    SetLighting { lighting: LightingPreset },
    SetWeave { weave: WeaveType },
    SetPattern { pattern: PatternType },
    SetStyleProfile { profile: StyleProfile },
    SetPosePreset { preset: PosePreset },
    SetPoseAdjustment { field: PoseAdjustmentField, value: f64 },
    SetWalk { enabled: bool },
    ZeroPoseJoints {},
    ApplyKit { id: String },
    ClearAccessories {},
}

/// Host-backed handle to a persistent ReachinStockings Studio session.
///
/// In the same Rust host, re-attaching with the same `sessionKey` reuses
/// its controller and viewport state. The mounted viewport owns its renderer.
#[class]
pub struct StudioBridge {
    handle: SessionHandle,
}

#[class]
impl StudioBridge {
    /// Attach to an existing host session for `session_key`, or create one if absent.
    pub fn attach_or_create(session_key: String) -> Self {
        Self {
            handle: session_store::attach_or_create(&session_key),
        }
    }

    /// Evict the host session registered under `session_key` (test isolation helper).
    pub fn reset_session(session_key: String) {
        session_store::reset_session(&session_key);
    }

    /// Stable numeric viewport session identifier passed to `<ReachinViewport sessionId={...} />`.
    #[getter]
    pub fn session_id(&self) -> u32 {
        self.handle.id
    }

    /// Monotonic recipe revision counter from `SharedViewportState`.
    #[getter]
    pub fn recipe_revision(&self) -> u64 {
        self.handle
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recipe_revision
    }

    /// Monotonic camera revision counter from `SharedViewportState`.
    #[getter]
    pub fn camera_revision(&self) -> u64 {
        self.handle
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .camera_revision
    }

    /// Number of times `attachOrCreate` has bound to this host session key.
    #[getter]
    pub fn attach_count(&self) -> u64 {
        self.handle.attach_count()
    }

    /// Number of renderer adapter constructions for this session, not GPU preparations.
    #[getter]
    pub fn renderer_create_count(&self) -> u64 {
        self.handle.renderer_create_count()
    }

    /// Return the full point-in-time `StudioSnapshot` JSON read model.
    pub fn snapshot(&self) -> Result<JsonValue, String> {
        let ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
    }

    /// Pull live guarded viewport stats and bundle status; returns `{ changed, snapshot }`.
    pub fn sync_stats(&self) -> Result<JsonValue, String> {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let changed = ctrl.sync_stats();
        let snapshot = serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({
            "changed": changed,
            "snapshot": snapshot,
        }))
    }

    /// Compute the yarn cross-section 2D chart DTO from the active draft or recipe.
    pub fn get_yarn_cross_section(&self) -> Result<JsonValue, String> {
        let ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        serde_json::to_value(ctrl.yarn_cross_section_data()).map_err(|e| e.to_string())
    }

    /// Compute the biaxial tension curve 2D chart DTO from the active draft or recipe.
    pub fn get_tension_curve(&self) -> Result<JsonValue, String> {
        let ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        serde_json::to_value(ctrl.tension_curve_data()).map_err(|e| e.to_string())
    }

    /// Override optical denier manually (unlinking industrial yarn sync) and return the applied value.
    pub fn set_manual_denier(&self, denier: f64) -> f64 {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.set_manual_denier(denier as f32);
        ctrl.recipe().textile.denier as f64
    }

    /// Toggle an existing OpenPBR override (native derived seed), or set an enabled
    /// override to a finite value in [0,1]. Invalid commands leave the session unchanged.
    pub fn material_override_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let cmd: MaterialOverrideCommand = serde_json::from_value(command)
            .map_err(|e| format!("invalid material override command: {e}"))?;
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match cmd {
            MaterialOverrideCommand::Toggle { field } => ctrl.toggle_openpbr_override(field),
            MaterialOverrideCommand::Set { field, value } => {
                if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                    return Err("material override value must be finite in [0,1]".to_owned());
                }
                if ctrl.openpbr_override_value(field).is_none() {
                    return Err("material override must be enabled first".to_owned());
                }
                ctrl.set_openpbr_override(field, value as f32);
            }
        }
        serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
    }

    /// Dispatch a validated Material-tab mutation and return the updated `StudioSnapshot`.
    pub fn material_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        material::dispatch(&mut ctrl, command)
    }

    /// Dispatch a validated Style-tab or stage-dock mutation and return the updated `StudioSnapshot`.
    pub fn style_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        style::dispatch(&mut ctrl, command)
    }

    /// Dispatch a validated Accessories-tab mutation and return the updated `StudioSnapshot`.
    pub fn accessories_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        accessories::dispatch(&mut ctrl, command)
    }

    /// Dispatch a validated Body-tab mutation and return the updated `StudioSnapshot`.
    pub fn body_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        body::dispatch(&mut ctrl, command)
    }

    /// Dispatch a validated Export-tab mutation and return the updated `StudioSnapshot`.
    pub fn export_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        export::dispatch(&mut ctrl, command)
    }

    /// Change bundled scene controls using the same native controller as the Rust UI.
    /// Invalid variants/fields, adjustment bounds, and unknown kit IDs are rejected before mutation.
    pub fn scene_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let cmd: SceneCommand = serde_json::from_value(command)
            .map_err(|e| format!("invalid scene command: {e}"))?;
        let mut ctrl = self.handle.controller.lock().unwrap_or_else(|e| e.into_inner());
        match cmd {
            SceneCommand::ChooseBuiltin { mannequin } => ctrl.choose_builtin(mannequin),
            SceneCommand::SetCut { cut } => ctrl.set_cut_type(cut),
            SceneCommand::SetLighting { lighting } => ctrl.set_lighting(lighting),
            SceneCommand::SetWeave { weave } => ctrl.set_weave_type(weave),
            SceneCommand::SetPattern { pattern } => ctrl.set_pattern(pattern),
            SceneCommand::SetStyleProfile { profile } => ctrl.set_style_profile(profile),
            SceneCommand::SetPosePreset { preset } => {
                // This panel offers the six static diagnostic poses. The native legacy
                // cycle still supports all eight; no implicit remapping or extra commands.
                if !matches!(preset, PosePreset::APose | PosePreset::Relaxed | PosePreset::Contrapposto
                    | PosePreset::Seated | PosePreset::SeatedCrossed | PosePreset::Squat) {
                    return Err("unsupported static scene pose preset".to_owned());
                }
                ctrl.set_pose_preset(preset);
            }
            SceneCommand::SetPoseAdjustment { field, value } => ctrl.set_pose_adjustment(field, value)?,
            SceneCommand::SetWalk { enabled } => ctrl.set_walk(enabled),
            SceneCommand::ZeroPoseJoints {} => ctrl.zero_pose_joints(),
            SceneCommand::ApplyKit { id } => {
                if !ctrl.apply_accessory_kit(&id) {
                    return Err("unknown built-in accessory kit".to_owned());
                }
            }
            SceneCommand::ClearAccessories {} => ctrl.clear_accessories(),
        }
        serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
    }

    /// Toggle whether optical denier stays synchronized with the industrial yarn model.
    pub fn set_denier_linked(&self, linked: bool) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.set_denier_linked(linked);
    }

    /// Apply a built-in design preset by id while preserving the current mannequin.
    pub fn apply_preset(&self, id: String) -> bool {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.apply_preset(&id)
    }

    /// Set the silhouette cut type (`"ankle"`, `"knee_high"`, `"over_knee"`, `"thigh_high"`, `"pantyhose"`).
    pub fn set_cut_type(&self, cut: String) -> Result<(), String> {
        let parsed: CutType = serde_json::from_value(JsonValue::String(cut))
            .map_err(|e| format!("invalid cut type: {e}"))?;
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.set_cut_type(parsed);
        Ok(())
    }

    /// Orbit the viewport camera by pointer deltas `(dx, dy)` in points.
    pub fn orbit(&self, dx: f64, dy: f64) -> bool {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.orbit(dx as f32, dy as f32)
    }

    /// Pan the viewport camera target vertically by pointer deltas `(dx, dy)`.
    pub fn pan_vertical(&self, dx: f64, dy: f64) -> bool {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.pan_vertical(dx as f32, dy as f32)
    }

    /// Zoom the viewport camera by scroll delta `dy`.
    pub fn zoom(&self, dy: f64) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.zoom(dy as f32);
    }

    /// Jump the camera to a preset viewpoint index (`0..=4` or `5` for yarn closeup).
    pub fn set_camera_viewpoint(&self, index: u32) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.set_camera_viewpoint(index as usize);
    }

    /// Reset the viewport camera to its default 3/4 framing.
    pub fn reset_camera(&self) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.reset_camera();
    }

    /// Advance the turntable yaw angle by `delta_yaw` radians.
    pub fn step_turntable(&self, delta_yaw: f64) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.step_turntable(delta_yaw as f32);
    }

    /// Toggle covered-bundle scattering (`filter = false`) or directional filtering (`filter = true`).
    pub fn toggle_bundle(&self, filter: bool) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.toggle_bundle(filter);
    }

    /// Play the VBD dynamic simulation sequence.
    pub fn play_dynamic_sequence(&self) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.play_dynamic_sequence();
    }

    /// Toggle pause on the VBD dynamic simulation sequence.
    pub fn toggle_dynamic_pause(&self) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.toggle_dynamic_pause();
    }

    /// Reset the VBD dynamic simulation back to its initial frame.
    pub fn reset_dynamic_simulation(&self) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.reset_dynamic_simulation();
    }

    /// Set the rendering style profile (`"photoreal_pbr"`, `"stylized_pbr"`, `"anime_npr"`).
    pub fn set_style_profile(&self, profile: String) -> Result<(), String> {
        let parsed: StyleProfile = serde_json::from_value(JsonValue::String(profile))
            .map_err(|e| format!("invalid style profile: {e}"))?;
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.set_style_profile(parsed);
        Ok(())
    }

    /// Toggle quad wireframe overlay on the viewport.
    pub fn toggle_wireframe(&self) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.toggle_wireframe();
    }

    /// Cycle through the built-in mannequin pose presets.
    pub fn cycle_pose_preset(&self) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.cycle_pose_preset();
    }

    /// Toggle continuous walk animation on the mannequin pose.
    pub fn toggle_walk(&self) {
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        ctrl.toggle_walk();
    }

    /// Dispatch a structured static-wear replay command and return the updated `WearSnapshot`.
    pub fn wear_dispatch(&self, command: JsonValue) -> Result<JsonValue, String> {
        let cmd: WearBridgeCommand = serde_json::from_value(command)
            .map_err(|e| format!("invalid wear command: {e}"))?;
        let mut ctrl = self
            .handle
            .controller
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let wear = ctrl.wear_mut();
        let outcome = match cmd {
            WearBridgeCommand::SetPath { index, value } => {
                wear.set_path(index, value);
                Ok("updated")
            }
            WearBridgeCommand::SetPaths { paths } => {
                wear.set_paths(paths);
                Ok("updated")
            }
            WearBridgeCommand::SetOutput { value } => {
                wear.set_output(value);
                Ok("updated")
            }
            WearBridgeCommand::SetCommand { value } => {
                wear.set_command(value);
                Ok("updated")
            }
            WearBridgeCommand::Open => wear.execute(WearAction::Open),
            WearBridgeCommand::Select { index } => wear.execute(WearAction::Select(index)),
            WearBridgeCommand::Step { delta } => wear.execute(WearAction::Step(delta)),
            WearBridgeCommand::HeightMm { delta } => {
                wear.execute(WearAction::Edit(Adjustment::HeightMm(delta)))
            }
            WearBridgeCommand::TwistDeg { delta } => {
                wear.execute(WearAction::Edit(Adjustment::TwistDeg(delta)))
            }
            WearBridgeCommand::Reset => wear.execute(WearAction::Edit(Adjustment::Reset)),
            WearBridgeCommand::Command => wear.execute(WearAction::Command),
            WearBridgeCommand::Snapshot => wear.execute(WearAction::Snapshot),
            WearBridgeCommand::Report => wear.execute(WearAction::Report),
        };
        let wear_snap = serde_json::to_value(wear.snapshot()).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({
            "ok": outcome.is_ok(),
            "message": outcome.as_ref().ok().copied(),
            "error": outcome.err(),
            "wear": wear_snap,
        }))
    }

    /// Open the native file dialog to import an external `.obj`/`.glb` mannequin mesh.
    pub async fn open_body_import_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::open_body_import(handle).await
    }

    /// Open the native file dialog to load an external `.hdr`/`.pfm` studio environment.
    pub async fn open_hdri_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::open_hdri(handle).await
    }

    /// Open the native file dialog to load a ReachinStockings recipe JSON file.
    pub async fn open_recipe_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::open_recipe(handle).await
    }

    /// Open the native file dialog to import a frozen product snapshot as an editable recipe copy.
    pub async fn open_frozen_product_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::open_frozen_product(handle).await
    }

    /// Open the native save dialog to write the active recipe JSON file.
    pub async fn save_recipe_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::save_recipe(handle).await
    }

    /// Open the native file dialog to load an accessory kit JSON file.
    pub async fn open_accessory_kit_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::open_accessory_kit(handle).await
    }

    /// Open the native save dialog to export the current accessory kit JSON file.
    pub async fn save_accessory_kit_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::save_accessory_kit(handle).await
    }

    /// Open the native folder dialog and export the GLB + PBR asset package.
    pub async fn open_export_folder_dialog(this: Instance<Self>) -> Result<JsonValue, String> {
        let handle = this.with(Self::clone_handle);
        dialogs::open_export_folder(handle).await
    }

    fn clone_handle(&self) -> SessionHandle {
        self.handle.clone()
    }
}
