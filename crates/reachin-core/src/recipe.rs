use serde::{Deserialize, Serialize};

use crate::GarmentCutTemplate;

/// Current Recipe IR schema version.
pub const SCHEMA_VERSION: &str = "0.1.0";

/// High-level garment category. Stockings are Vertical Slice #1;
/// additional categories reuse the same manifold, textile, and export core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GarmentClass {
    #[default]
    Stocking,
    Sleeve,
    Glove,
    Bodysuit,
    Strap,
}

/// Stocking length & cut silhouette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CutType {
    Ankle,
    KneeHigh,
    OverKnee,
    #[default]
    ThighHigh,
    Pantyhose,
}

impl CutType {
    pub const ALL: [CutType; 5] = [
        CutType::Ankle,
        CutType::KneeHigh,
        CutType::OverKnee,
        CutType::ThighHigh,
        CutType::Pantyhose,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CutType::Ankle => "Ankle",
            CutType::KneeHigh => "Knee",
            CutType::OverKnee => "OverKnee",
            CutType::ThighHigh => "ThighHigh",
            CutType::Pantyhose => "Pantyhose",
        }
    }

    /// Default anatomical top height `s_end` in `[0, 1]`.
    pub fn default_s_end(self) -> f32 {
        match self {
            CutType::Ankle => 0.24,
            CutType::KneeHigh => 0.48,
            CutType::OverKnee => 0.62,
            CutType::ThighHigh => 0.78,
            CutType::Pantyhose => 1.0,
        }
    }

    pub fn has_welt(self) -> bool {
        !matches!(self, CutType::Pantyhose)
    }
}

/// Procedural micro-weave family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WeaveType {
    #[default]
    PlainSheerNylon,
    MicroRib,
    Fishnet,
    OpaqueVelvet,
}

impl WeaveType {
    pub const ALL: [WeaveType; 4] = [
        WeaveType::PlainSheerNylon,
        WeaveType::MicroRib,
        WeaveType::Fishnet,
        WeaveType::OpaqueVelvet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WeaveType::PlainSheerNylon => "Plain",
            WeaveType::MicroRib => "MicroRib",
            WeaveType::Fishnet => "Fishnet",
            WeaveType::OpaqueVelvet => "Velvet",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            WeaveType::PlainSheerNylon => 0,
            WeaveType::MicroRib => 1,
            WeaveType::Fishnet => 2,
            WeaveType::OpaqueVelvet => 3,
        }
    }
}

/// Semantic-to-visual compilation target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StyleProfile {
    #[default]
    PhotorealPbr,
    StylizedPbr,
    AnimeNpr,
}

impl StyleProfile {
    pub const ALL: [StyleProfile; 3] = [
        StyleProfile::PhotorealPbr,
        StyleProfile::StylizedPbr,
        StyleProfile::AnimeNpr,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StyleProfile::PhotorealPbr => "Photoreal",
            StyleProfile::StylizedPbr => "Stylized",
            StyleProfile::AnimeNpr => "Anime NPR",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            StyleProfile::PhotorealPbr => 0,
            StyleProfile::StylizedPbr => 1,
            StyleProfile::AnimeNpr => 2,
        }
    }
}

/// Viewport visualization mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DebugViewMode {
    #[default]
    Shaded,
    StretchHeatmap,
    UvGrid,
    QuadWireframe,
}

impl DebugViewMode {
    pub const ALL: [DebugViewMode; 4] = [
        DebugViewMode::Shaded,
        DebugViewMode::StretchHeatmap,
        DebugViewMode::UvGrid,
        DebugViewMode::QuadWireframe,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DebugViewMode::Shaded => "Shaded",
            DebugViewMode::StretchHeatmap => "Stretch",
            DebugViewMode::UvGrid => "UV",
            DebugViewMode::QuadWireframe => "Wire",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            DebugViewMode::Shaded => 0,
            DebugViewMode::StretchHeatmap => 1,
            DebugViewMode::UvGrid => 2,
            DebugViewMode::QuadWireframe => 3,
        }
    }
}

/// Normal map green-channel convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NormalConvention {
    /// Unreal Engine / DirectX (Y- / flip green).
    #[default]
    DirectX,
    /// Blender / Unity / Godot / glTF (Y+).
    OpenGL,
}

impl NormalConvention {
    pub fn label(self) -> &'static str {
        match self {
            NormalConvention::DirectX => "DirectX (UE5)",
            NormalConvention::OpenGL => "OpenGL (Blender)",
        }
    }
}

/// Stocking geometric cut & topology parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StockingSilhouette {
    pub cut_type: CutType,
    pub s_start: f32,
    pub s_end: f32,
    pub open_toe: bool,
    pub welt_height: f32,
    pub lace_welt: bool,
    pub back_seam: bool,
    pub thigh_squish: f32,
    pub lod0_rings: u32,
    pub lod0_segments: u32,
}

impl Default for StockingSilhouette {
    fn default() -> Self {
        Self {
            cut_type: CutType::ThighHigh,
            s_start: 0.0,
            s_end: 0.78,
            open_toe: false,
            welt_height: 0.065,
            lace_welt: true,
            back_seam: true,
            thigh_squish: 0.35,
            lod0_rings: 32,
            lod0_segments: 20,
        }
    }
}

impl GarmentCutTemplate for StockingSilhouette {
    fn s_start(&self) -> f32 {
        self.s_start.clamp(0.0, 0.9)
    }

    fn s_end(&self) -> f32 {
        self.s_end.clamp((self.s_start + 0.08).min(1.0), 1.0)
    }

    fn has_welt(&self) -> bool {
        self.cut_type.has_welt() && self.s_end < 0.98
    }
}

/// Physical & procedural micro-textile parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextileParams {
    /// Optical yarn thickness in Denier (`5.0` ultra-sheer to `180.0` opaque).
    pub denier: f32,
    /// Linear sRGB yarn base color `[r, g, b]`.
    pub base_color: [f32; 3],
    /// Reference preview skin tone `[r, g, b]`.
    pub skin_color: [f32; 3],
    pub weave_type: WeaveType,
    /// Tiling frequency of the procedural micro-weave.
    pub micro_scale: f32,
    /// Soft micro-fiber grazing sheen intensity `[0, 1]`.
    pub sheen: f32,
    /// Oil-shine / glossy clearcoat specular intensity `[0, 1]`.
    pub oiliness: f32,
    /// Exponent controlling how strongly stretch increases transmittance.
    pub stretch_power: f32,
    pub reinforced_toe: bool,
    pub reinforced_heel: bool,
    pub reinforced_gusset: bool,
}

impl Default for TextileParams {
    fn default() -> Self {
        Self {
            denier: 20.0,
            base_color: [0.055, 0.05, 0.06],
            skin_color: [0.89, 0.72, 0.62],
            weave_type: WeaveType::PlainSheerNylon,
            micro_scale: 48.0,
            sheen: 0.48,
            oiliness: 0.28,
            stretch_power: 1.35,
            reinforced_toe: true,
            reinforced_heel: true,
            reinforced_gusset: true,
        }
    }
}

/// Style compiler & viewport visualization parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleParams {
    pub profile: StyleProfile,
    /// Number of tonal ramp steps for Anime NPR mode.
    pub npr_steps: f32,
    /// Specular band width for Stylized PBR / Anime NPR.
    pub stylized_highlight_width: f32,
    pub rim_strength: f32,
    pub debug_view: DebugViewMode,
}

impl Default for StyleParams {
    fn default() -> Self {
        Self {
            profile: StyleProfile::PhotorealPbr,
            npr_steps: 3.0,
            stylized_highlight_width: 0.22,
            rim_strength: 0.35,
            debug_view: DebugViewMode::Shaded,
        }
    }
}

/// Export configuration targeting UE5/game engines and offline CG pipelines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportProfile {
    pub normal_convention: NormalConvention,
    pub macro_resolution: u32,
    pub micro_resolution: u32,
    pub export_lods: bool,
    pub export_body_squish_morph: bool,
}

impl Default for ExportProfile {
    fn default() -> Self {
        Self {
            normal_convention: NormalConvention::DirectX,
            macro_resolution: 1024,
            micro_resolution: 256,
            export_lods: true,
            export_body_squish_morph: true,
        }
    }
}

/// Complete deterministic garment recipe IR (`.rsk.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub schema_version: String,
    pub garment_class: GarmentClass,
    pub silhouette: StockingSilhouette,
    pub textile: TextileParams,
    pub style: StyleParams,
    pub export: ExportProfile,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            garment_class: GarmentClass::Stocking,
            silhouette: StockingSilhouette::default(),
            textile: TextileParams::default(),
            style: StyleParams::default(),
            export: ExportProfile::default(),
        }
    }
}

impl Recipe {
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// Clamp all numeric sliders to safe engineering ranges.
    pub fn sanitize(&mut self) {
        self.silhouette.s_start = self.silhouette.s_start.clamp(0.0, 0.85);
        self.silhouette.s_end = self
            .silhouette
            .s_end
            .clamp((self.silhouette.s_start + 0.08).min(1.0), 1.0);
        self.silhouette.welt_height = self.silhouette.welt_height.clamp(0.015, 0.14);
        self.silhouette.thigh_squish = self.silhouette.thigh_squish.clamp(0.0, 1.0);
        self.silhouette.lod0_rings = self.silhouette.lod0_rings.clamp(12, 96);
        self.silhouette.lod0_segments = self.silhouette.lod0_segments.clamp(10, 64);

        self.textile.denier = self.textile.denier.clamp(5.0, 180.0);
        self.textile.micro_scale = self.textile.micro_scale.clamp(8.0, 160.0);
        self.textile.sheen = self.textile.sheen.clamp(0.0, 1.0);
        self.textile.oiliness = self.textile.oiliness.clamp(0.0, 1.0);
        self.textile.stretch_power = self.textile.stretch_power.clamp(0.2, 3.0);

        self.style.npr_steps = self.style.npr_steps.clamp(2.0, 8.0);
        self.style.stylized_highlight_width = self.style.stylized_highlight_width.clamp(0.04, 0.6);
        self.style.rim_strength = self.style.rim_strength.clamp(0.0, 1.0);

        self.export.macro_resolution = self.export.macro_resolution.clamp(256, 4096);
        self.export.micro_resolution = self.export.micro_resolution.clamp(64, 1024);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_json_roundtrip() {
        let recipe = Recipe::default();
        let json = recipe.to_json_pretty().expect("serialize recipe");
        let decoded = Recipe::from_json(&json).expect("deserialize recipe");
        assert_eq!(recipe, decoded);
    }
}
