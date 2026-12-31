//! Structured Accessories-tab command dispatcher for `StudioBridge`.
//!
//! Validates every incoming payload (JSON schema, unknown fields, finite ranges,
//! accessory/kit/parent IDs, cycle prevention, shape variant match, and compound
//! hardware slot eligibility) BEFORE mutating `StudioController` so invalid
//! commands are refused atomically with zero side effects.

use std::collections::HashSet;

use nsh_core::JsonValue;
use reachin_core::{
    AccessoryAnchor, AccessoryItem, AccessoryKind, AccessoryMaterial, AccessoryMaterialPreset,
    CharmShape, HardwareShape, ParentSocket, StrapProfile, SymmetryMode, find_accessory_kit,
};
use serde::Deserialize;

use crate::controller::StudioController;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AccessoryPrimitiveKey {
    LegStrap,
    GarterBelt,
    CrossLacing,
    BowRibbon,
    Hardware,
    ChainDrape,
    LaceFrill,
    Charm,
}

impl AccessoryPrimitiveKey {
    fn into_kind_and_name(self) -> (AccessoryKind, &'static str) {
        match self {
            Self::LegStrap => (AccessoryKind::default_leg_strap(), "腿环"),
            Self::GarterBelt => (AccessoryKind::default_garter_belt(), "吊袜带"),
            Self::CrossLacing => (AccessoryKind::default_cross_lacing(), "交叉系带"),
            Self::BowRibbon => (AccessoryKind::default_bow_ribbon(), "蝴蝶结"),
            Self::Hardware => (AccessoryKind::default_hardware(), "金属扣"),
            Self::ChainDrape => (AccessoryKind::default_chain_drape(), "链条"),
            Self::LaceFrill => (AccessoryKind::default_lace_frill(), "荷叶边"),
            Self::Charm => (AccessoryKind::default_charm(), "挂坠"),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AnchorMode {
    TrackWelt,
    Surface,
    AttachTo,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AccessoryMaterialField {
    Metalness,
    Roughness,
    CoatWeight,
    FuzzWeight,
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum LegStrapParam {
    Profile { value: StrapProfile },
    Width { value: f64 },
    Thickness { value: f64 },
    Layers { value: u8 },
    Squish { value: f64 },
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum GarterBeltParam {
    StrapCount { value: u8 },
    WaistS { value: f64 },
    StrapWidth { value: f64 },
    TrackWelt { value: bool },
    IncludeHardware { value: bool },
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum CrossLacingParam {
    Crossings { value: u8 },
    SpanDeg { value: f64 },
    RibbonWidth { value: f64 },
    IncludeEyelets { value: bool },
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum BowRibbonParam {
    LoopWidth { value: f64 },
    LoopPuff { value: f64 },
    TailLength { value: f64 },
    DoubleLayer { value: bool },
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum HardwareParam {
    Shape { value: HardwareShape },
    Radius { value: f64 },
    TubeRadius { value: f64 },
    TiltDeg { value: f64 },
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum ChainDrapeParam {
    FullWrap { value: bool },
    Sag { value: f64 },
    LinkCount { value: u16 },
    Thickness { value: f64 },
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum LaceFrillParam {
    Width { value: f64 },
    Pleats { value: u16 },
    FlareDeg { value: f64 },
    Layers { value: u8 },
}

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "snake_case", deny_unknown_fields)]
enum CharmParam {
    Shape { value: CharmShape },
    Size { value: f64 },
    DropLength { value: f64 },
}

#[derive(Deserialize)]
#[serde(tag = "kind", content = "field", rename_all = "snake_case", deny_unknown_fields)]
enum AccessoryShapeParam {
    LegStrap(LegStrapParam),
    GarterBelt(GarterBeltParam),
    CrossLacing(CrossLacingParam),
    BowRibbon(BowRibbonParam),
    Hardware(HardwareParam),
    ChainDrape(ChainDrapeParam),
    LaceFrill(LaceFrillParam),
    Charm(CharmParam),
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum AccessoryBridgeCommand {
    SetKeepOnPreset {
        keep: bool,
    },
    ApplyKit {
        id: String,
    },
    ClearAll {},
    AddPrimitive {
        kind: AccessoryPrimitiveKey,
    },
    Select {
        id: Option<String>,
    },
    SetEnabled {
        id: String,
        enabled: bool,
    },
    Duplicate {
        id: String,
    },
    Delete {
        id: String,
    },
    Reorder {
        id: String,
        to_index: usize,
    },
    SetSymmetry {
        id: String,
        symmetry: SymmetryMode,
    },
    SetAnchorMode {
        id: String,
        mode: AnchorMode,
    },
    SetAnchorParent {
        id: String,
        parent_id: String,
    },
    SetAnchorSocket {
        id: String,
        socket: ParentSocket,
    },
    SetAnchorS {
        id: String,
        value: f64,
    },
    SetAnchorTheta {
        id: String,
        value: f64,
    },
    SetAnchorNormalOffset {
        id: String,
        value: f64,
    },
    SetShapeParam {
        id: String,
        param: AccessoryShapeParam,
    },
    ApplyMaterialPreset {
        id: String,
        hardware: bool,
        preset: AccessoryMaterialPreset,
    },
    SetMaterialColor {
        id: String,
        hardware: bool,
        rgb: [f64; 3],
    },
    SetMaterialScalar {
        id: String,
        hardware: bool,
        field: AccessoryMaterialField,
        value: f64,
    },
}

fn validate_range(name: &str, value: f64, min: f64, max: f64) -> Result<f32, String> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(format!("{name} must be finite in [{min}, {max}]"));
    }
    Ok(value as f32)
}

fn validate_rgb(rgb: [f64; 3]) -> Result<[f32; 3], String> {
    Ok([
        validate_range("rgb[0]", rgb[0], 0.0, 1.0)?,
        validate_range("rgb[1]", rgb[1], 0.0, 1.0)?,
        validate_range("rgb[2]", rgb[2], 0.0, 1.0)?,
    ])
}

fn find_item<'a>(ctrl: &'a StudioController, id: &str) -> Result<&'a AccessoryItem, String> {
    ctrl.recipe
        .accessories
        .iter()
        .find(|a| a.id == id)
        .ok_or_else(|| format!("unknown accessory id: {id}"))
}

fn would_create_cycle(items: &[AccessoryItem], child_id: &str, candidate_parent: &str) -> bool {
    if child_id == candidate_parent {
        return true;
    }
    let mut visited = HashSet::new();
    let mut current = Some(candidate_parent);
    while let Some(pid) = current {
        if pid == child_id {
            return true;
        }
        if !visited.insert(pid) {
            return true;
        }
        current = items
            .iter()
            .find(|a| a.id == pid)
            .and_then(|a| match &a.anchor {
                AccessoryAnchor::AttachTo { parent_id, .. } => Some(parent_id.as_str()),
                _ => None,
            });
    }
    false
}

fn ensure_hardware_slot(item: &AccessoryItem, hardware: bool) -> Result<(), String> {
    if hardware && !item.kind.is_compound() {
        return Err(format!(
            "accessory {} ({}) does not have a compound hardware material slot",
            item.id,
            item.kind.kind_id()
        ));
    }
    Ok(())
}

fn validate_and_apply_shape_param(
    kind: &mut AccessoryKind,
    param: AccessoryShapeParam,
) -> Result<(), String> {
    match (kind, param) {
        (AccessoryKind::LegStrap { profile, width, thickness, layers, squish, .. }, AccessoryShapeParam::LegStrap(p)) => {
            match p {
                LegStrapParam::Profile { value } => *profile = value,
                LegStrapParam::Width { value } => *width = validate_range("leg_strap.width", value, 0.006, 0.055)?,
                LegStrapParam::Thickness { value } => *thickness = validate_range("leg_strap.thickness", value, 0.001, 0.008)?,
                LegStrapParam::Layers { value } => {
                    if !(1..=3).contains(&value) {
                        return Err("leg_strap.layers must be in 1..=3".to_owned());
                    }
                    *layers = value;
                }
                LegStrapParam::Squish { value } => *squish = validate_range("leg_strap.squish", value, 0.0, 1.0)?,
            }
            Ok(())
        }
        (AccessoryKind::GarterBelt { strap_count, waist_s, strap_width, track_welt, include_hardware, .. }, AccessoryShapeParam::GarterBelt(p)) => {
            match p {
                GarterBeltParam::StrapCount { value } => {
                    if !matches!(value, 2 | 4 | 6) {
                        return Err("garter_belt.strap_count must be one of {2, 4, 6}".to_owned());
                    }
                    *strap_count = value;
                }
                GarterBeltParam::WaistS { value } => *waist_s = validate_range("garter_belt.waist_s", value, 0.80, 0.95)?,
                GarterBeltParam::StrapWidth { value } => *strap_width = validate_range("garter_belt.strap_width", value, 0.005, 0.024)?,
                GarterBeltParam::TrackWelt { value } => *track_welt = value,
                GarterBeltParam::IncludeHardware { value } => *include_hardware = value,
            }
            Ok(())
        }
        (AccessoryKind::CrossLacing { crossings, span_deg, ribbon_width, include_eyelets, .. }, AccessoryShapeParam::CrossLacing(p)) => {
            match p {
                CrossLacingParam::Crossings { value } => {
                    if !(2..=10).contains(&value) {
                        return Err("cross_lacing.crossings must be in 2..=10".to_owned());
                    }
                    *crossings = value;
                }
                CrossLacingParam::SpanDeg { value } => *span_deg = validate_range("cross_lacing.span_deg", value, 20.0, 120.0)?,
                CrossLacingParam::RibbonWidth { value } => *ribbon_width = validate_range("cross_lacing.ribbon_width", value, 0.004, 0.020)?,
                CrossLacingParam::IncludeEyelets { value } => *include_eyelets = value,
            }
            Ok(())
        }
        (AccessoryKind::BowRibbon { loop_width, loop_puff, tail_length, double_layer, .. }, AccessoryShapeParam::BowRibbon(p)) => {
            match p {
                BowRibbonParam::LoopWidth { value } => *loop_width = validate_range("bow_ribbon.loop_width", value, 0.012, 0.068)?,
                BowRibbonParam::LoopPuff { value } => *loop_puff = validate_range("bow_ribbon.loop_puff", value, 0.005, 0.028)?,
                BowRibbonParam::TailLength { value } => *tail_length = validate_range("bow_ribbon.tail_length", value, 0.0, 0.12)?,
                BowRibbonParam::DoubleLayer { value } => *double_layer = value,
            }
            Ok(())
        }
        (AccessoryKind::Hardware { shape, radius, tube_radius, tilt_deg }, AccessoryShapeParam::Hardware(p)) => {
            match p {
                HardwareParam::Shape { value } => *shape = value,
                HardwareParam::Radius { value } => *radius = validate_range("hardware.radius", value, 0.006, 0.038)?,
                HardwareParam::TubeRadius { value } => *tube_radius = validate_range("hardware.tube_radius", value, 0.001, 0.006)?,
                HardwareParam::TiltDeg { value } => *tilt_deg = validate_range("hardware.tilt_deg", value, -90.0, 90.0)?,
            }
            Ok(())
        }
        (AccessoryKind::ChainDrape { full_wrap, sag, link_count, thickness, .. }, AccessoryShapeParam::ChainDrape(p)) => {
            match p {
                ChainDrapeParam::FullWrap { value } => *full_wrap = value,
                ChainDrapeParam::Sag { value } => *sag = validate_range("chain_drape.sag", value, 0.0, 0.10)?,
                ChainDrapeParam::LinkCount { value } => {
                    if !(8..=48).contains(&value) {
                        return Err("chain_drape.link_count must be in 8..=48".to_owned());
                    }
                    *link_count = value;
                }
                ChainDrapeParam::Thickness { value } => *thickness = validate_range("chain_drape.thickness", value, 0.001, 0.004)?,
            }
            Ok(())
        }
        (AccessoryKind::LaceFrill { width, pleats, flare_deg, layers, .. }, AccessoryShapeParam::LaceFrill(p)) => {
            match p {
                LaceFrillParam::Width { value } => *width = validate_range("lace_frill.width", value, 0.015, 0.085)?,
                LaceFrillParam::Pleats { value } => {
                    if !(8..=36).contains(&value) {
                        return Err("lace_frill.pleats must be in 8..=36".to_owned());
                    }
                    *pleats = value;
                }
                LaceFrillParam::FlareDeg { value } => *flare_deg = validate_range("lace_frill.flare_deg", value, 0.0, 60.0)?,
                LaceFrillParam::Layers { value } => {
                    if !(1..=2).contains(&value) {
                        return Err("lace_frill.layers must be in 1..=2".to_owned());
                    }
                    *layers = value;
                }
            }
            Ok(())
        }
        (AccessoryKind::Charm { shape, size, drop_length }, AccessoryShapeParam::Charm(p)) => {
            match p {
                CharmParam::Shape { value } => *shape = value,
                CharmParam::Size { value } => *size = validate_range("charm.size", value, 0.005, 0.028)?,
                CharmParam::DropLength { value } => *drop_length = validate_range("charm.drop_length", value, 0.005, 0.055)?,
            }
            Ok(())
        }
        (actual, _) => Err(format!(
            "shape parameter variant does not match accessory kind {}",
            actual.kind_id()
        )),
    }
}

pub fn dispatch(ctrl: &mut StudioController, command: JsonValue) -> Result<JsonValue, String> {
    let cmd: AccessoryBridgeCommand =
        serde_json::from_value(command).map_err(|e| format!("invalid accessories command: {e}"))?;

    match cmd {
        AccessoryBridgeCommand::SetKeepOnPreset { keep } => {
            ctrl.set_keep_accessories_on_preset(keep);
        }
        AccessoryBridgeCommand::ApplyKit { id } => {
            if find_accessory_kit(&id).is_none() {
                return Err(format!("unknown accessory kit id: {id}"));
            }
            ctrl.apply_accessory_kit(&id);
        }
        AccessoryBridgeCommand::ClearAll {} => {
            ctrl.clear_accessories();
        }
        AccessoryBridgeCommand::AddPrimitive { kind } => {
            let (default_kind, zh_name) = kind.into_kind_and_name();
            ctrl.add_accessory(default_kind, zh_name);
        }
        AccessoryBridgeCommand::Select { id } => {
            if let Some(ref target) = id {
                find_item(ctrl, target)?;
            }
            ctrl.select_accessory(id);
        }
        AccessoryBridgeCommand::SetEnabled { id, enabled } => {
            find_item(ctrl, &id)?;
            ctrl.update_accessory(&id, move |it| it.enabled = enabled);
        }
        AccessoryBridgeCommand::Duplicate { id } => {
            find_item(ctrl, &id)?;
            ctrl.duplicate_accessory(&id);
        }
        AccessoryBridgeCommand::Delete { id } => {
            find_item(ctrl, &id)?;
            ctrl.delete_accessory(&id);
        }
        AccessoryBridgeCommand::Reorder { id, to_index } => {
            find_item(ctrl, &id)?;
            if to_index >= ctrl.recipe.accessories.len() {
                return Err(format!(
                    "reorder target index {to_index} out of bounds for {} accessories",
                    ctrl.recipe.accessories.len()
                ));
            }
            ctrl.reorder_accessory(&id, to_index);
        }
        AccessoryBridgeCommand::SetSymmetry { id, symmetry } => {
            find_item(ctrl, &id)?;
            ctrl.update_accessory(&id, move |it| it.symmetry = symmetry);
        }
        AccessoryBridgeCommand::SetAnchorMode { id, mode } => {
            find_item(ctrl, &id)?;
            let next_anchor = match mode {
                AnchorMode::TrackWelt => AccessoryAnchor::TrackWelt {
                    offset_s: -0.03,
                    theta_deg: 0.0,
                    normal_offset: 0.0,
                },
                AnchorMode::Surface => AccessoryAnchor::Surface {
                    s: 0.60,
                    theta_deg: 0.0,
                    normal_offset: 0.0,
                },
                AnchorMode::AttachTo => {
                    let has_other = ctrl.recipe.accessories.iter().any(|a| a.id != id);
                    if !has_other {
                        return Err("没有可挂载的父级配饰".to_owned());
                    }
                    let parent_id = ctrl
                        .recipe
                        .accessories
                        .iter()
                        .find(|a| a.id != id && !would_create_cycle(&ctrl.recipe.accessories, &id, &a.id))
                        .map(|a| a.id.clone())
                        .ok_or_else(|| "没有可挂载的父级配饰".to_owned())?;
                    AccessoryAnchor::AttachTo {
                        parent_id,
                        socket: ParentSocket::Front,
                        offset_s: 0.0,
                        offset_theta_deg: 0.0,
                        normal_offset: 0.002,
                    }
                }
            };
            ctrl.update_accessory(&id, move |it| it.anchor = next_anchor.clone());
        }
        AccessoryBridgeCommand::SetAnchorParent { id, parent_id } => {
            let item = find_item(ctrl, &id)?;
            if !matches!(item.anchor, AccessoryAnchor::AttachTo { .. }) {
                return Err(format!("accessory {id} is not in attach_to anchor mode"));
            }
            find_item(ctrl, &parent_id)?;
            if would_create_cycle(&ctrl.recipe.accessories, &id, &parent_id) {
                return Err(format!("cannot attach {id} to {parent_id}: self or cyclic parent"));
            }
            ctrl.update_accessory(&id, move |it| {
                if let AccessoryAnchor::AttachTo {
                    parent_id: ref mut pid,
                    ..
                } = it.anchor
                {
                    *pid = parent_id.clone();
                }
            });
        }
        AccessoryBridgeCommand::SetAnchorSocket { id, socket } => {
            let item = find_item(ctrl, &id)?;
            if !matches!(item.anchor, AccessoryAnchor::AttachTo { .. }) {
                return Err(format!("accessory {id} is not in attach_to anchor mode"));
            }
            ctrl.update_accessory(&id, move |it| {
                if let AccessoryAnchor::AttachTo {
                    socket: ref mut s, ..
                } = it.anchor
                {
                    *s = socket;
                }
            });
        }
        AccessoryBridgeCommand::SetAnchorS { id, value } => {
            let item = find_item(ctrl, &id)?;
            let validated = match item.anchor {
                AccessoryAnchor::Surface { .. } => validate_range("anchor.s", value, 0.03, 0.96)?,
                AccessoryAnchor::TrackWelt { .. } => {
                    validate_range("anchor.offset_s", value, -0.35, 0.25)?
                }
                AccessoryAnchor::AttachTo { .. } => {
                    validate_range("anchor.offset_s", value, -0.25, 0.25)?
                }
            };
            ctrl.update_accessory(&id, move |it| match &mut it.anchor {
                AccessoryAnchor::Surface { s, .. } => *s = validated,
                AccessoryAnchor::TrackWelt { offset_s, .. }
                | AccessoryAnchor::AttachTo { offset_s, .. } => *offset_s = validated,
            });
        }
        AccessoryBridgeCommand::SetAnchorTheta { id, value } => {
            find_item(ctrl, &id)?;
            let validated = validate_range("anchor.theta_deg", value, -180.0, 180.0)?;
            ctrl.update_accessory(&id, move |it| match &mut it.anchor {
                AccessoryAnchor::Surface { theta_deg, .. }
                | AccessoryAnchor::TrackWelt { theta_deg, .. } => *theta_deg = validated,
                AccessoryAnchor::AttachTo {
                    offset_theta_deg, ..
                } => *offset_theta_deg = validated,
            });
        }
        AccessoryBridgeCommand::SetAnchorNormalOffset { id, value } => {
            find_item(ctrl, &id)?;
            let validated = validate_range("anchor.normal_offset", value, -0.004, 0.020)?;
            ctrl.update_accessory(&id, move |it| match &mut it.anchor {
                AccessoryAnchor::Surface { normal_offset, .. }
                | AccessoryAnchor::TrackWelt { normal_offset, .. }
                | AccessoryAnchor::AttachTo { normal_offset, .. } => *normal_offset = validated,
            });
        }
        AccessoryBridgeCommand::SetShapeParam { id, param } => {
            let mut next_kind = find_item(ctrl, &id)?.kind.clone();
            validate_and_apply_shape_param(&mut next_kind, param)?;
            ctrl.update_accessory(&id, move |it| it.kind = next_kind.clone());
        }
        AccessoryBridgeCommand::ApplyMaterialPreset {
            id,
            hardware,
            preset,
        } => {
            let item = find_item(ctrl, &id)?;
            ensure_hardware_slot(item, hardware)?;
            let next_mat = AccessoryMaterial::from_preset(preset);
            ctrl.update_accessory(&id, move |it| {
                if hardware {
                    it.hardware_material = Some(next_mat.clone());
                } else {
                    it.material = next_mat.clone();
                }
            });
        }
        AccessoryBridgeCommand::SetMaterialColor { id, hardware, rgb } => {
            let item = find_item(ctrl, &id)?;
            ensure_hardware_slot(item, hardware)?;
            let color = validate_rgb(rgb)?;
            ctrl.update_accessory(&id, move |it| {
                if hardware {
                    let mut hw = it.effective_hardware_material();
                    hw.base_color = color;
                    it.hardware_material = Some(hw);
                } else {
                    it.material.base_color = color;
                }
            });
        }
        AccessoryBridgeCommand::SetMaterialScalar {
            id,
            hardware,
            field,
            value,
        } => {
            let item = find_item(ctrl, &id)?;
            ensure_hardware_slot(item, hardware)?;
            let validated = match field {
                AccessoryMaterialField::Metalness => validate_range("metalness", value, 0.0, 1.0)?,
                AccessoryMaterialField::Roughness => {
                    validate_range("roughness", value, 0.04, 1.0)?
                }
                AccessoryMaterialField::CoatWeight => {
                    validate_range("coat_weight", value, 0.0, 1.0)?
                }
                AccessoryMaterialField::FuzzWeight => {
                    validate_range("fuzz_weight", value, 0.0, 1.0)?
                }
            };
            ctrl.update_accessory(&id, move |it| {
                let apply = |mat: &mut AccessoryMaterial| match field {
                    AccessoryMaterialField::Metalness => mat.metalness = validated,
                    AccessoryMaterialField::Roughness => mat.roughness = validated,
                    AccessoryMaterialField::CoatWeight => mat.coat_weight = validated,
                    AccessoryMaterialField::FuzzWeight => mat.fuzz_weight = validated,
                };
                if hardware {
                    let mut hw = it.effective_hardware_material();
                    apply(&mut hw);
                    it.hardware_material = Some(hw);
                } else {
                    apply(&mut it.material);
                }
            });
        }
    }

    serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
}
