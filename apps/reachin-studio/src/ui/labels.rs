#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::{widgets::*, ctx::*};

pub(crate) fn cut_label(c: CutType) -> &'static str {
    match c {
        CutType::Ankle => "船袜",
        CutType::KneeHigh => "中筒",
        CutType::OverKnee => "过膝",
        CutType::ThighHigh => "大腿袜",
        CutType::Pantyhose => "连裤袜",
    }
}

pub(crate) fn weave_label(w: WeaveType) -> &'static str {
    match w {
        WeaveType::PlainSheerNylon => "平纹",
        WeaveType::MicroRib => "罗纹",
        WeaveType::Fishnet => "渔网",
        WeaveType::OpaqueVelvet => "天鹅绒",
    }
}

pub(crate) fn style_label(s: StyleProfile) -> &'static str {
    match s {
        StyleProfile::PhotorealPbr => "写实 PBR",
        StyleProfile::StylizedPbr => "风格化",
        StyleProfile::AnimeNpr => "二次元",
    }
}

pub(crate) fn debug_label(d: DebugViewMode) -> &'static str {
    match d {
        DebugViewMode::Shaded => "正常",
        DebugViewMode::UvGrid => "UV",
        DebugViewMode::QuadWireframe => "线框",
        DebugViewMode::HoopStretch => "环向",
        DebugViewMode::AxialStretch => "轴向",
        DebugViewMode::Shear => "剪切",
        DebugViewMode::AreaRatio => "面积",
        DebugViewMode::Gap => "间隙",
        DebugViewMode::Contact => "接触",
    }
}

pub(crate) fn lighting_label(l: LightingPreset) -> &'static str {
    match l {
        LightingPreset::FashionSoftbox => "柔光",
        LightingPreset::WarmRim => "暖逆光",
        LightingPreset::HighKey => "高亮",
        LightingPreset::DramaticDark => "暗调",
        LightingPreset::AnimeKey => "二次元",
        LightingPreset::StudioCobalt => "影棚钴蓝",
    }
}

pub(crate) fn pattern_label(p: PatternType) -> &'static str {
    match p {
        PatternType::None => "无",
        PatternType::TopStripes => "条纹",
        PatternType::PolkaDot => "波点",
        PatternType::Argyle => "菱格",
        PatternType::HeartMotif => "爱心",
        PatternType::DiamondJacquard => "菱格提花",
        PatternType::EyeletLace => "镂空蕾丝",
    }
}

pub(crate) fn pose_label(p: PosePreset) -> &'static str {
    match p {
        PosePreset::Relaxed => "自然",
        PosePreset::Contrapposto => "微倾",
        PosePreset::HighHeel => "高跟",
        PosePreset::WalkStride => "步态",
        PosePreset::Seated => "坐姿",
        PosePreset::SeatedCrossed => "坐姿交叠",
        PosePreset::Squat => "蹲姿",
        PosePreset::APose => "A-Pose",
    }
}

pub(crate) fn finish_label(f: MannequinFinish) -> &'static str {
    match f {
        MannequinFinish::NaturalSkin => "自然肤质",
        MannequinFinish::StudioClay => "素模灰泥",
    }
}

pub(crate) fn body_axes_label(orientation: BodyInputOrientation) -> &'static str {
    match orientation {
        BodyInputOrientation::YUpPositiveZ => "Y 上 / +Z 前",
        BodyInputOrientation::YUpNegativeZ => "Y 上 / −Z 前",
        BodyInputOrientation::ZUpPositiveY => "Z 上 / +Y 前",
        BodyInputOrientation::ZUpNegativeY => "Z 上 / −Y 前",
    }
}

pub(crate) fn body_unit_label(units: BodyInputUnits) -> &'static str {
    match units {
        BodyInputUnits::M => "m",
        BodyInputUnits::Dm => "dm",
        BodyInputUnits::Cm => "cm",
        BodyInputUnits::Mm => "mm",
    }
}

pub(crate) fn body_input_label(input: Option<ExternalBodyInput>) -> String {
    match input {
        Some(input) => format!("{} · {}", body_axes_label(input.orientation), body_unit_label(input.units)),
        None => "自动推断".to_string(),
    }
}

pub(crate) fn preset_meta(id: &str) -> (&'static str, u32) {
    match id {
        "sheer_20d_black" => ("20D 黑丝", 0x1d1b20),
        "glossy_oil_15d" => ("15D 油光", 0x3b2c26),
        "fishnet_thigh_high" => ("渔网大腿", 0x26262e),
        "anime_jk_overknee" => ("二次元过膝", 0x1f222d),
        "velvet_120d_matte" => ("120D 天鹅绒", 0x141418),
        "sheer_nude_10d" => ("10D 裸感", 0xd6b49e),
        "white_lace_bridal" => ("25D 象牙白", 0xedeaf0),
        "jk_striped_overknee" => ("65D 罗纹", 0x2c3040),
        "ripped_fishnet_punk" => ("95D 渔网", 0x3a2028),
        _ => ("预设", 0x7c6cf0),
    }
}

pub(crate) fn format_denier(v: f32) -> String {
    let tier = if v < 25.0 {
        "薄透"
    } else if v < 60.0 {
        "半透"
    } else {
        "厚密"
    };
    format!("{v:.0}D · {tier}")
}

// ── Inspector Tabs ────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InspectorTab {
    Style,
    Material,
    Accessories,
    Body,
    Export,
}

impl InspectorTab {
    pub(crate) const ALL: [InspectorTab; 5] = [
        InspectorTab::Style,
        InspectorTab::Material,
        InspectorTab::Accessories,
        InspectorTab::Body,
        InspectorTab::Export,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            InspectorTab::Style => "款式",
            InspectorTab::Material => "材质",
            InspectorTab::Accessories => "配饰",
            InspectorTab::Body => "人台",
            InspectorTab::Export => "导出",
        }
    }
}
