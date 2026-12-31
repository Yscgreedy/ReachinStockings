//! Structured Export-tab command dispatcher for `StudioBridge`.
//!
//! Validates every incoming payload (schema, unknown fields, strict resolution
//! allowlist, strict custom render budget bounds, and export-in-flight lock)
//! before mutating `StudioController` so invalid commands are refused atomically.

use nsh_core::JsonValue;
use reachin_core::{ExportFitBasis, NormalConvention, render_budget::RenderTriangleBudget};
use serde::Deserialize;

use crate::controller::StudioController;
use crate::controller::body_export::EXPORT_RESOLUTIONS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderBudgetPreset {
    Off,
    Original,
    Fourfold,
    Sixteenfold,
}

impl RenderBudgetPreset {
    fn to_budget(self) -> Option<RenderTriangleBudget> {
        match self {
            Self::Off => None,
            Self::Original => Some(RenderTriangleBudget::Original {}),
            Self::Fourfold => Some(RenderTriangleBudget::Fourfold {}),
            Self::Sixteenfold => Some(RenderTriangleBudget::Sixteenfold {}),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum ExportBridgeCommand {
    SetNormalConvention { convention: NormalConvention },
    SetFitBasis { basis: ExportFitBasis },
    SetMacroResolution { resolution: u32 },
    SetOpticsV1 { enabled: bool },
    SetGltfWeightedSheen { enabled: bool },
    SetRequireStyleTopology { strict: bool },
    SetDisplayScene { enabled: bool },
    SetRenderBudgetPreset { preset: RenderBudgetPreset },
    SetRenderBudgetTarget { text: String },
    ApplyCustomRenderBudget { text: String },
}

pub fn dispatch(ctrl: &mut StudioController, command: JsonValue) -> Result<JsonValue, String> {
    let cmd: ExportBridgeCommand =
        serde_json::from_value(command).map_err(|e| format!("invalid export command: {e}"))?;

    match cmd {
        ExportBridgeCommand::SetNormalConvention { convention } => {
            ctrl.set_normal_convention(convention);
        }
        ExportBridgeCommand::SetFitBasis { basis } => {
            ctrl.set_fit_basis(basis);
        }
        ExportBridgeCommand::SetMacroResolution { resolution } => {
            if !EXPORT_RESOLUTIONS.contains(&resolution) {
                return Err(format!(
                    "macro_resolution must be one of {EXPORT_RESOLUTIONS:?}, got {resolution}"
                ));
            }
            ctrl.set_macro_resolution(resolution);
        }
        ExportBridgeCommand::SetOpticsV1 { enabled } => {
            // Never auto-clamp macro_resolution: preserves optics_export_hint contract.
            ctrl.set_optics_v1(enabled);
        }
        ExportBridgeCommand::SetGltfWeightedSheen { enabled } => {
            ctrl.set_gltf_weighted_sheen(enabled);
        }
        ExportBridgeCommand::SetRequireStyleTopology { strict } => {
            ctrl.set_require_style_topology(strict);
        }
        ExportBridgeCommand::SetDisplayScene { enabled } => {
            ctrl.set_display_scene(enabled);
        }
        ExportBridgeCommand::SetRenderBudgetPreset { preset } => {
            if !ctrl.set_render_budget(preset.to_budget()) {
                return Err(ctrl
                    .render_budget_error
                    .clone()
                    .unwrap_or_else(|| "正在导出；请在当前资产包完成后修改预算。".to_owned()));
            }
        }
        ExportBridgeCommand::SetRenderBudgetTarget { text } => {
            ctrl.set_render_budget_target(text);
        }
        ExportBridgeCommand::ApplyCustomRenderBudget { text } => {
            ctrl.apply_custom_render_budget(&text)?;
        }
    }

    serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
}
