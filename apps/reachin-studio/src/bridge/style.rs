//! Structured Style-tab & stage-dock command dispatcher for `StudioBridge`.
//!
//! Validates every incoming payload before acquiring or mutating controller state
//! so invalid/NaN/out-of-range/unknown commands are refused atomically without
//! touching the recipe or bumping `recipe_revision`.

use nsh_core::JsonValue;
use reachin_core::{CutType, LightingPreset, PosePreset};
use serde::Deserialize;

use crate::controller::{ReinforcedZone, StudioController};

const WELT_HEIGHT_MIN: f64 = 0.015;
const WELT_HEIGHT_MAX: f64 = 0.14;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum StyleBridgeCommand {
    ApplyPreset { id: String },
    SetKeepAccessoriesOnPreset { keep: bool },
    ClearLegacyDecoration {},
    SetCut { cut: CutType },
    SetCoverageStartFraction { fraction: f64 },
    SetCoverageEndFraction { fraction: f64 },
    SetThighSquish { value: f64 },
    SetWeltHeight { value: f64 },
    SetOpenToe { enabled: bool },
    SetReinforced { zone: ReinforcedZone, enabled: bool },
    SetPosePreset { preset: PosePreset },
    SetAnimateWalk { enabled: bool },
    SetLighting { lighting: LightingPreset },
}

fn validate_unit_interval(name: &str, value: f64) -> Result<f32, String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!("{name} must be finite in [0, 1]"));
    }
    Ok(value as f32)
}

fn validate_welt_height(value: f64) -> Result<f32, String> {
    if !value.is_finite() || !(WELT_HEIGHT_MIN..=WELT_HEIGHT_MAX).contains(&value) {
        return Err(format!(
            "welt_height must be finite in [{WELT_HEIGHT_MIN}, {WELT_HEIGHT_MAX}]"
        ));
    }
    Ok(value as f32)
}

pub fn dispatch(ctrl: &mut StudioController, command: JsonValue) -> Result<JsonValue, String> {
    let cmd: StyleBridgeCommand =
        serde_json::from_value(command).map_err(|e| format!("invalid style command: {e}"))?;

    match cmd {
        StyleBridgeCommand::ApplyPreset { id } => {
            if !ctrl.apply_preset(&id) {
                return Err(format!("unknown preset id: {id}"));
            }
        }
        StyleBridgeCommand::SetKeepAccessoriesOnPreset { keep } => {
            ctrl.set_keep_accessories_on_preset(keep);
        }
        StyleBridgeCommand::ClearLegacyDecoration {} => {
            ctrl.clear_legacy_decoration();
        }
        StyleBridgeCommand::SetCut { cut } => {
            ctrl.set_cut_type(cut);
        }
        StyleBridgeCommand::SetCoverageStartFraction { fraction } => {
            let fraction = validate_unit_interval("coverage_start_fraction", fraction)?;
            ctrl.set_coverage_start_fraction(fraction);
        }
        StyleBridgeCommand::SetCoverageEndFraction { fraction } => {
            let fraction = validate_unit_interval("coverage_end_fraction", fraction)?;
            ctrl.set_coverage_end_fraction(fraction);
        }
        StyleBridgeCommand::SetThighSquish { value } => {
            let value = validate_unit_interval("thigh_squish", value)?;
            ctrl.set_thigh_squish(value);
        }
        StyleBridgeCommand::SetWeltHeight { value } => {
            let value = validate_welt_height(value)?;
            ctrl.set_welt_height(value);
        }
        StyleBridgeCommand::SetOpenToe { enabled } => {
            ctrl.set_open_toe(enabled);
        }
        StyleBridgeCommand::SetReinforced { zone, enabled } => {
            ctrl.set_reinforced_zone(zone, enabled);
        }
        StyleBridgeCommand::SetPosePreset { preset } => {
            ctrl.set_pose_preset(preset);
        }
        StyleBridgeCommand::SetAnimateWalk { enabled } => {
            ctrl.set_animate_walk(enabled);
        }
        StyleBridgeCommand::SetLighting { lighting } => {
            ctrl.set_lighting(lighting);
        }
    }

    serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
}
