//! Structured Body-tab command dispatcher for `StudioBridge`.
//!
//! Validates every incoming payload (schema, unknown fields, finite ranges,
//! `local_mannequins/` allowlist membership, and external coordinate/unit draft
//! readiness) BEFORE mutating `StudioController` so invalid commands are refused
//! atomically with zero side effects.

use std::path::Path;

use nsh_core::JsonValue;
use reachin_core::{BodyInputOrientation, BodyInputUnits, BuiltinMannequin, MannequinFinish};
use serde::Deserialize;

use crate::body_input::has_external_path;
use crate::controller::StudioController;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum BodyBridgeCommand {
    ChooseBuiltin {
        mannequin: BuiltinMannequin,
    },
    ResetToBuiltin {},
    SetFinish {
        finish: MannequinFinish,
    },
    RefreshLocalMannequins {},
    SelectLocalMannequin {
        path: String,
    },
    StageOrientation {
        orientation: Option<BodyInputOrientation>,
    },
    StageUnits {
        units: BodyInputUnits,
    },
    ApplyBodyInput {},
    CancelBodyInputDraft {},
    SetAnimateWalk {
        enabled: bool,
    },
    SetTransitionDuration {
        seconds: f64,
    },
    SetKneeBend {
        value: f64,
    },
    SetHipShift {
        value: f64,
    },
    SetHeelArch {
        value: f64,
    },
    ZeroPoseJoints {},
}

fn validate_range(name: &str, value: f64, min: f64, max: f64) -> Result<f32, String> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(format!("{name} must be finite in [{min}, {max}]"));
    }
    Ok(value as f32)
}

fn resolve_allowed_local_mannequin<'a>(
    ctrl: &'a StudioController,
    raw_path: &str,
) -> Result<&'a Path, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("local mannequin path must not be empty".to_owned());
    }
    let ext = Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if !matches!(ext.as_deref(), Some("obj" | "glb")) {
        return Err("local mannequin path must end with .obj or .glb".to_owned());
    }
    let candidate = Path::new(trimmed);
    ctrl.local_mannequins
        .iter()
        .find(|entry| entry.as_path() == candidate || entry.to_string_lossy() == trimmed)
        .map(|entry| entry.as_path())
        .ok_or_else(|| "所选本地人台不在 local_mannequins/ 列表中".to_owned())
}

pub fn dispatch(ctrl: &mut StudioController, command: JsonValue) -> Result<JsonValue, String> {
    let cmd: BodyBridgeCommand =
        serde_json::from_value(command).map_err(|e| format!("invalid body command: {e}"))?;

    match cmd {
        BodyBridgeCommand::ChooseBuiltin { mannequin } => {
            ctrl.choose_builtin(mannequin);
        }
        BodyBridgeCommand::ResetToBuiltin {} => {
            let mannequin = ctrl.recipe.pose.mannequin;
            ctrl.choose_builtin(mannequin);
        }
        BodyBridgeCommand::SetFinish { finish } => {
            ctrl.set_mannequin_finish(finish);
        }
        BodyBridgeCommand::RefreshLocalMannequins {} => {
            ctrl.refresh_local_mannequins();
        }
        BodyBridgeCommand::SelectLocalMannequin { path } => {
            let allowed = resolve_allowed_local_mannequin(ctrl, &path)?.to_path_buf();
            ctrl.select_local_mannequin(&allowed);
        }
        BodyBridgeCommand::StageOrientation { orientation } => {
            if !has_external_path(&ctrl.recipe) {
                return Err("请先导入外部人台".to_owned());
            }
            ctrl.stage_body_orientation(orientation);
        }
        BodyBridgeCommand::StageUnits { units } => {
            if !has_external_path(&ctrl.recipe) {
                return Err("请先导入外部人台".to_owned());
            }
            if ctrl.body_input_draft.orientation.is_none() {
                return Err("请先选择坐标朝向，再选择长度单位".to_owned());
            }
            ctrl.stage_body_units(units);
        }
        BodyBridgeCommand::ApplyBodyInput {} => {
            // Pre-validate on a clone so atomic refusal leaves export_status and recipe untouched.
            let mut preview = ctrl.recipe.clone();
            ctrl.body_input_draft
                .apply(&mut preview)
                .map_err(|e| e.to_owned())?;
            ctrl.apply_body_input()?;
        }
        BodyBridgeCommand::CancelBodyInputDraft {} => {
            ctrl.cancel_body_input_draft();
        }
        BodyBridgeCommand::SetAnimateWalk { enabled } => {
            ctrl.set_animate_walk(enabled);
        }
        BodyBridgeCommand::SetTransitionDuration { seconds } => {
            let validated = validate_range("transition_duration", seconds, 0.0, 1.2)?;
            ctrl.set_transition_duration(validated);
        }
        BodyBridgeCommand::SetKneeBend { value } => {
            let validated = validate_range("knee_bend", value, 0.0, 1.0)?;
            ctrl.set_knee_bend(validated);
        }
        BodyBridgeCommand::SetHipShift { value } => {
            let validated = validate_range("hip_shift", value, -1.0, 1.0)?;
            ctrl.set_hip_shift(validated);
        }
        BodyBridgeCommand::SetHeelArch { value } => {
            let validated = validate_range("heel_arch", value, 0.0, 1.0)?;
            ctrl.set_heel_arch(validated);
        }
        BodyBridgeCommand::ZeroPoseJoints {} => {
            ctrl.zero_pose_joints();
        }
    }

    serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
}
