//! Structured Material-tab command dispatcher for `StudioBridge`.
//!
//! Validates every incoming payload, finite/range bound, and candidate `Draft::parse()`
//! before mutating controller state so invalid/NaN/out-of-range/unknown commands are
//! refused atomically without touching the recipe, `industrial_draft`, or revisions.

use nsh_core::JsonValue;
use reachin_core::{
    DebugViewMode, PatternType, StyleProfile, WeaveType,
    covered::Hand,
    dynamics::{DynamicConfig, DynamicRegion},
    industrial::{Covering, IndustrialSpec, Source, Unit},
};
use serde::Deserialize;

use crate::{controller::StudioController, industrial::Draft};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeferredDraftGuard {
    recipe_revision: u64,
    draft: Draft,
}

fn verify_deferred_guard(ctrl: &StudioController, expected: &DeferredDraftGuard) -> Result<(), String> {
    let revision = ctrl.shared().lock().unwrap_or_else(|e| e.into_inner()).recipe_revision;
    if revision != expected.recipe_revision || ctrl.industrial_draft != expected.draft {
        return Err("industrial draft changed; stale deferred gesture refused".into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[allow(clippy::large_enum_variant)]
pub enum MaterialCommand {
    // Look · Presets & Weave
    SetWeave { weave: WeaveType },
    ApplyYarnCraftPreset { id: String },
    ApplyReferenceLook { id: String },
    // Look · Pattern & Colors
    SetPattern { pattern: PatternType },
    SetPatternScale { value: f64 },
    SetPatternOpacity { value: f64 },
    SetBaseColor { rgb: [f64; 3] },
    SetSkinColor { rgb: [f64; 3] },
    ToggleTopColor {},
    SetTopColor { rgb: [f64; 3] },
    TogglePatternColor {},
    SetPatternColor { rgb: [f64; 3] },
    // Look · Optical
    SetDenierLinked { linked: bool },
    SetManualDenier { value: f64 },
    SetOiliness { value: f64 },
    SetSheen { value: f64 },
    SetStretchPower { value: f64 },
    SetFiberRelief { value: f64 },
    SetYarnVariation { value: f64 },
    // Yarn · Structure & Components
    SetCovering { covering: Covering },
    SetFabricSource { source: Source },
    SetYarnMaterial { index: usize, material: String },
    SwitchYarnUnit { index: usize, unit: Unit },
    SetYarnDensity { index: usize, value: f64 },
    SetYarnFilaments { index: usize, value: u32 },
    // Yarn · Covering Process
    SetCoverEnabled { kind: Covering, enabled: bool },
    SetCoverHand { kind: Covering, layer: u8, hand: Hand },
    SetCoverParam { kind: Covering, index: usize, value: f64 },
    // Yarn · Fabric & Machine
    StageFabricDeferred { index: usize, value: f64, expected: Option<DeferredDraftGuard> },
    SetFabricParam { index: usize, value: f64 },
    SetMachineNeedles { count: Option<u32> },
    SetMachineCylinder { diameter_in: Option<f64> },
    ApplyIndustrialSample {},
    ResetIndustrialWeaveDefault {},
    SyncWalesFromMachine {},
    // Mechanics & VBD
    ToggleStaticContact {},
    SetDynamicsEnabled { enabled: bool },
    SetDynamicsRegion { region: DynamicRegion },
    SetDynamicsHysteresis { enabled: bool },
    SetDynamicsParam { index: usize, value: f64 },
    PlayDynamicSequence {},
    ToggleDynamicPause {},
    ResetDynamicSimulation {},
    StageTensionParam { index: usize, value: f64, expected: Option<DeferredDraftGuard> },
    CommitStagedIndustrialDraft { expected: Option<DeferredDraftGuard> },
    CancelStagedIndustrialDraft { expected: DeferredDraftGuard, restore: Draft, committed: IndustrialSpec },
    // Render & HDRI
    ToggleBundle { filter: bool },
    SetStyleProfile { profile: StyleProfile },
    SetNprSteps { value: f64 },
    SetRimStrength { value: f64 },
    SetDebugView { mode: DebugViewMode },
    SetMoviePostFx { enabled: bool },
    SetMacroDof { value: f64 },
    SetBloomStrength { value: f64 },
    SetFlyawayFuzz { value: f64 },
    ClearLocalHdri {},
    SetHdriRotation { deg: f64 },
    SetHdriExposure { value: f64 },
}

fn validate_range(name: &str, value: f64, min: f64, max: f64) -> Result<f64, String> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(format!("{name} must be finite in [{min}, {max}]"));
    }
    Ok(value)
}

fn validate_rgb(name: &str, rgb: [f64; 3]) -> Result<[f32; 3], String> {
    let r = validate_range(name, rgb[0], 0.0, 1.0)? as f32;
    let g = validate_range(name, rgb[1], 0.0, 1.0)? as f32;
    let b = validate_range(name, rgb[2], 0.0, 1.0)? as f32;
    Ok([r, g, b])
}

fn format_draft_number(value: f64) -> String {
    // Typed industrial f64 fields must round-trip without six-decimal loss.
    value.to_string()
}

fn check_component_index(index: usize, covering: Covering) -> Result<(), String> {
    let count = covering.count();
    if index >= count {
        return Err(format!(
            "component index {index} out of range for {covering:?} (count {count})"
        ));
    }
    Ok(())
}

fn validate_cover_param(kind: Covering, index: usize, value: f64) -> Result<f64, String> {
    let (min, max) = match (kind, index) {
        (Covering::SCY, 0) => (1.0, 5.0),
        (Covering::SCY, 1) => (200.0, 3500.0),
        (Covering::SCY, 2) => (2.0, 50.0),
        (Covering::SCY, 3 | 4) => (900.0, 1600.0),
        (Covering::DCY, 0) => (1.0, 5.0),
        (Covering::DCY, 1 | 2) => (200.0, 3500.0),
        (Covering::DCY, 3) => (2.0, 50.0),
        (Covering::DCY, 4..=6) => (900.0, 1600.0),
        (Covering::ACY, 0) => (1.0, 5.0),
        (Covering::ACY, 1) => (20.0, 300.0),
        (Covering::ACY, 2) => (0.05, 1.0),
        (Covering::ACY, 3) => (2.0, 50.0),
        (Covering::ACY, 4 | 5) => (900.0, 1600.0),
        _ => return Err(format!("invalid cover param ({kind:?}, index {index})")),
    };
    validate_range("cover_param", value, min, max)
}

fn validate_tension_param(index: usize, value: f64) -> Result<f64, String> {
    let (min, max) = match index {
        0 | 1 => (0.1, 5.0),
        2 | 3 => (1.0, 3.0),
        4 => (0.0, 50.0),
        5 => (1.0, 120.0),
        6 => (0.0, 50.0),
        7 => (0.0, 0.95),
        _ => return Err(format!("invalid tension param index {index}")),
    };
    validate_range("tension_param", value, min, max)
}

pub(super) fn dispatch(ctrl: &mut StudioController, command: JsonValue) -> Result<JsonValue, String> {
    let cmd: MaterialCommand =
        serde_json::from_value(command).map_err(|e| format!("invalid material command: {e}"))?;

    match cmd {
        // ── Look · Presets & Weave ────────────────────────────────────────────
        MaterialCommand::SetWeave { weave } => ctrl.set_weave_type(weave),
        MaterialCommand::ApplyYarnCraftPreset { id } => {
            if !ctrl.apply_yarn_craft_preset(&id) {
                return Err(format!("unknown yarn craft preset id: {id}"));
            }
        }
        MaterialCommand::ApplyReferenceLook { id } => {
            if !ctrl.apply_reference_look_preset(&id) {
                return Err(format!("unknown reference look preset id: {id}"));
            }
        }

        // ── Look · Pattern & Colors ───────────────────────────────────────────
        MaterialCommand::SetPattern { pattern } => ctrl.set_pattern(pattern),
        MaterialCommand::SetPatternScale { value } => {
            let v = validate_range("pattern_scale", value, 0.25, 4.0)? as f32;
            ctrl.set_pattern_scale(v);
        }
        MaterialCommand::SetPatternOpacity { value } => {
            let v = validate_range("pattern_opacity", value, 0.0, 1.0)? as f32;
            ctrl.set_pattern_opacity(v);
        }
        MaterialCommand::SetBaseColor { rgb } => {
            ctrl.set_base_color(validate_rgb("base_color", rgb)?);
        }
        MaterialCommand::SetSkinColor { rgb } => {
            ctrl.set_skin_color(validate_rgb("skin_color", rgb)?);
        }
        MaterialCommand::ToggleTopColor {} => ctrl.toggle_top_color(),
        MaterialCommand::SetTopColor { rgb } => {
            ctrl.set_top_color(validate_rgb("top_color", rgb)?);
        }
        MaterialCommand::TogglePatternColor {} => ctrl.toggle_pattern_color(),
        MaterialCommand::SetPatternColor { rgb } => {
            ctrl.set_pattern_color(validate_rgb("pattern_color", rgb)?);
        }

        // ── Look · Optical ────────────────────────────────────────────────────
        MaterialCommand::SetDenierLinked { linked } => ctrl.set_denier_linked(linked),
        MaterialCommand::SetManualDenier { value } => {
            let v = validate_range("manual_denier", value, 5.0, 180.0)? as f32;
            ctrl.set_manual_denier(v);
        }
        MaterialCommand::SetOiliness { value } => {
            let v = validate_range("oiliness", value, 0.0, 1.0)? as f32;
            ctrl.set_oiliness(v);
        }
        MaterialCommand::SetSheen { value } => {
            let v = validate_range("sheen", value, 0.0, 1.0)? as f32;
            ctrl.set_sheen(v);
        }
        MaterialCommand::SetStretchPower { value } => {
            let v = validate_range("stretch_power", value, 0.2, 3.0)? as f32;
            ctrl.set_stretch_power(v);
        }
        MaterialCommand::SetFiberRelief { value } => {
            let v = validate_range("fiber_relief", value, 0.0, 2.0)? as f32;
            ctrl.set_fiber_relief(v);
        }
        MaterialCommand::SetYarnVariation { value } => {
            let v = validate_range("yarn_variation", value, 0.0, 1.0)? as f32;
            ctrl.set_yarn_variation(v);
        }

        // ── Yarn · Structure & Components ─────────────────────────────────────
        MaterialCommand::SetCovering { covering } => {
            ctrl.edit_and_commit_draft(|draft| {
                draft.set_covering(covering);
                Ok(())
            })?;
        }
        MaterialCommand::SetFabricSource { source } => {
            ctrl.edit_and_commit_draft(|draft| {
                draft.source = source;
                Ok(())
            })?;
        }
        MaterialCommand::SetYarnMaterial { index, material } => {
            let trimmed = material.trim().to_owned();
            if trimmed.is_empty() {
                return Err("yarn material must be non-empty".to_owned());
            }
            ctrl.edit_and_commit_draft(|draft| {
                check_component_index(index, draft.covering)?;
                draft.set_component_material(index, &trimmed);
                Ok(())
            })?;
        }
        MaterialCommand::SwitchYarnUnit { index, unit } => {
            ctrl.edit_and_commit_draft(|draft| {
                check_component_index(index, draft.covering)?;
                draft.yarns[index].switch_unit(unit);
                Ok(())
            })?;
        }
        MaterialCommand::SetYarnDensity { index, value } => {
            let v = validate_range("yarn_density", value, 5.0, 120.0)?;
            ctrl.edit_and_commit_draft(|draft| {
                check_component_index(index, draft.covering)?;
                draft.yarns[index].set_density_value(v);
                Ok(())
            })?;
        }
        MaterialCommand::SetYarnFilaments { index, value } => {
            if !(1..=96).contains(&value) {
                return Err("yarn filaments must be in [1, 96]".to_owned());
            }
            ctrl.edit_and_commit_draft(|draft| {
                check_component_index(index, draft.covering)?;
                draft.yarns[index].filaments = value.to_string();
                Ok(())
            })?;
        }

        // ── Yarn · Covering Process ───────────────────────────────────────────
        MaterialCommand::SetCoverEnabled { kind, enabled } => {
            if kind == Covering::Plain {
                return Err("Plain covering has no cover process to toggle".to_owned());
            }
            ctrl.edit_and_commit_draft(|draft| {
                if draft.covering != kind {
                    return Err(format!(
                        "cover kind {kind:?} does not match active covering {:?}",
                        draft.covering
                    ));
                }
                match kind {
                    Covering::SCY => draft.scy_enabled = enabled,
                    Covering::DCY => draft.dcy_enabled = enabled,
                    Covering::ACY => draft.acy_enabled = enabled,
                    Covering::Plain => unreachable!(),
                }
                Ok(())
            })?;
        }
        MaterialCommand::SetCoverHand { kind, layer, hand } => {
            ctrl.edit_and_commit_draft(|draft| {
                if draft.covering != kind {
                    return Err(format!(
                        "cover kind {kind:?} does not match active covering {:?}",
                        draft.covering
                    ));
                }
                match (kind, layer) {
                    (Covering::SCY, 0) => draft.hand = hand,
                    (Covering::DCY, 0 | 1) => draft.dcy_hands[usize::from(layer)] = hand,
                    _ => return Err(format!("invalid cover hand ({kind:?}, layer {layer})")),
                }
                Ok(())
            })?;
        }
        MaterialCommand::SetCoverParam { kind, index, value } => {
            let v = validate_cover_param(kind, index, value)?;
            let formatted = format_draft_number(v);
            ctrl.edit_and_commit_draft(|draft| {
                if draft.covering != kind {
                    return Err(format!(
                        "cover kind {kind:?} does not match active covering {:?}",
                        draft.covering
                    ));
                }
                match kind {
                    Covering::SCY => draft.winding[index] = formatted,
                    Covering::DCY => draft.dcy_fields[index] = formatted,
                    Covering::ACY => draft.acy_fields[index] = formatted,
                    Covering::Plain => unreachable!(),
                }
                Ok(())
            })?;
        }

        // ── Yarn · Fabric & Machine ───────────────────────────────────────────
        MaterialCommand::StageFabricDeferred { index, value, expected } => {
            if let Some(expected) = &expected { verify_deferred_guard(ctrl, expected)?; }
            let v = match index {
                0 => validate_range("relaxed_circumference_mm", value, 100.0, 360.0)?,
                1 => validate_range("relaxed_length_mm", value, 300.0, 1000.0)?,
                _ => return Err(format!("invalid deferred fabric index {index}")),
            };
            let formatted = format_draft_number(v);
            ctrl.edit_and_stage_draft(|draft| {
                draft.fabric[index] = formatted;
                Ok(())
            })?;
        }
        MaterialCommand::SetFabricParam { index, value } => {
            let v = match index {
                2 => validate_range("wales_per_cm", value, 0.5, 80.0)?,
                3 => validate_range("courses_per_cm", value, 0.3, 100.0)?,
                4 => validate_range("loop_length_mm", value, 0.8, 20.0)?,
                _ => return Err(format!("invalid fabric param index {index}")),
            };
            let formatted = format_draft_number(v);
            ctrl.edit_and_commit_draft(|draft| {
                draft.fabric[index] = formatted;
                Ok(())
            })?;
        }
        MaterialCommand::SetMachineNeedles { count } => {
            let text = match count {
                None => String::new(),
                Some(n) if (1..=1000).contains(&n) => n.to_string(),
                Some(n) => return Err(format!("needle count {n} must be in [1, 1000]")),
            };
            ctrl.edit_and_commit_draft(|draft| {
                draft.fabric[5] = text;
                Ok(())
            })?;
        }
        MaterialCommand::SetMachineCylinder { diameter_in } => {
            let text = match diameter_in {
                None => String::new(),
                Some(d) => format_draft_number(validate_range("cylinder_diameter_in", d, 2.5, 6.0)?),
            };
            ctrl.edit_and_commit_draft(|draft| {
                draft.fabric[6] = text;
                Ok(())
            })?;
        }
        MaterialCommand::ApplyIndustrialSample {} => ctrl.apply_industrial_sample(),
        MaterialCommand::ResetIndustrialWeaveDefault {} => ctrl.reset_industrial_weave_default(),
        MaterialCommand::SyncWalesFromMachine {} => {
            ctrl.sync_wales_from_machine();
        }

        // ── Mechanics & VBD ───────────────────────────────────────────────────
        MaterialCommand::ToggleStaticContact {} => ctrl.toggle_static_contact(),
        MaterialCommand::SetDynamicsEnabled { enabled } => {
            ctrl.edit_and_commit_draft(|draft| {
                draft.dynamics.enabled = enabled;
                Ok(())
            })?;
        }
        MaterialCommand::SetDynamicsRegion { region } => {
            ctrl.edit_and_commit_draft(|draft| {
                draft.dynamics.region = region;
                Ok(())
            })?;
        }
        MaterialCommand::SetDynamicsHysteresis { enabled } => {
            ctrl.edit_and_commit_draft(|draft| {
                draft.dynamics.hysteresis = enabled;
                Ok(())
            })?;
        }
        MaterialCommand::SetDynamicsParam { index, value } => {
            let v = match index {
                0 => validate_range("dynamics_friction", value, 0.0, DynamicConfig::FRICTION_MAX)?,
                1 => validate_range("dynamics_bending_stiffness", value, 0.0, DynamicConfig::BENDING_STIFFNESS_MAX)?,
                2 => validate_range("dynamics_damping", value, 0.0, DynamicConfig::DAMPING_MAX)?,
                _ => return Err(format!("invalid dynamics param index {index}")),
            };
            let formatted = format_draft_number(v);
            ctrl.edit_and_commit_draft(|draft| {
                draft.dynamics_fields[index] = formatted;
                Ok(())
            })?;
        }
        MaterialCommand::PlayDynamicSequence {} => ctrl.play_dynamic_sequence(),
        MaterialCommand::ToggleDynamicPause {} => ctrl.toggle_dynamic_pause(),
        MaterialCommand::ResetDynamicSimulation {} => ctrl.reset_dynamic_simulation(),
        MaterialCommand::StageTensionParam { index, value, expected } => {
            if let Some(expected) = &expected { verify_deferred_guard(ctrl, expected)?; }
            let v = validate_tension_param(index, value)?;
            let formatted = format_draft_number(v);
            ctrl.edit_and_stage_draft(|draft| {
                draft.response[index] = formatted;
                Ok(())
            })?;
        }
        MaterialCommand::CommitStagedIndustrialDraft { expected } => {
            if let Some(expected) = &expected { verify_deferred_guard(ctrl, expected)?; }
            let spec = ctrl.industrial_draft.parse()?;
            // Guarded UI submits only actual changed industrial specs.
            // Preserve the preexisting direct staging/commit behavior.
            if expected.is_none() || spec != ctrl.recipe.industrial {
                ctrl.commit_staged_industrial_draft()?;
            }
        }
        MaterialCommand::CancelStagedIndustrialDraft { expected, restore, committed } => {
            // Unrelated committed edits may advance recipe_revision. Restore
            // only if the exact owned staged draft and committed industrial
            // specification are still current, never over a newer draft.
            if ctrl.industrial_draft != expected.draft || ctrl.recipe.industrial != committed {
                return Err("industrial draft changed; deferred cancellation refused".into());
            }
            restore.parse()?;
            ctrl.stage_industrial_draft(restore);
        }

        // ── Render & HDRI ─────────────────────────────────────────────────────
        MaterialCommand::ToggleBundle { filter } => ctrl.toggle_bundle(filter),
        MaterialCommand::SetStyleProfile { profile } => ctrl.set_style_profile(profile),
        MaterialCommand::SetNprSteps { value } => {
            let v = validate_range("npr_steps", value, 2.0, 8.0)?.round() as f32;
            ctrl.set_npr_steps(v);
        }
        MaterialCommand::SetRimStrength { value } => {
            let v = validate_range("rim_strength", value, 0.0, 1.0)? as f32;
            ctrl.set_rim_strength(v);
        }
        MaterialCommand::SetDebugView { mode } => ctrl.set_debug_view(mode),
        MaterialCommand::SetMoviePostFx { enabled } => ctrl.set_movie_post_fx(enabled),
        MaterialCommand::SetMacroDof { value } => {
            let v = validate_range("macro_dof", value, 0.0, 1.0)? as f32;
            ctrl.set_macro_dof(v);
        }
        MaterialCommand::SetBloomStrength { value } => {
            let v = validate_range("bloom_strength", value, 0.0, 1.0)? as f32;
            ctrl.set_bloom_strength(v);
        }
        MaterialCommand::SetFlyawayFuzz { value } => {
            let v = validate_range("flyaway_fuzz", value, 0.0, 1.0)? as f32;
            ctrl.set_flyaway_fuzz(v);
        }
        MaterialCommand::ClearLocalHdri {} => ctrl.clear_local_hdri(),
        MaterialCommand::SetHdriRotation { deg } => {
            let v = validate_range("hdri_rotation", deg, 0.0, 360.0)? as f32;
            ctrl.set_hdri_rotation(v);
        }
        MaterialCommand::SetHdriExposure { value } => {
            let v = validate_range("hdri_exposure", value, 0.25, 3.0)? as f32;
            ctrl.set_hdri_exposure(v);
        }
    }

    serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
}
