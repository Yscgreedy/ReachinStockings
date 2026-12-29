use serde::{Deserialize, Serialize};

use crate::accessory::{AccessoryGeometryKey, AccessoryItem, sanitize_accessories};
use crate::GarmentCutTemplate;

pub use crate::SCHEMA_VERSION;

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
    UvGrid,
    QuadWireframe,
    #[serde(alias = "stretch_heatmap")]
    HoopStretch,
    AxialStretch,
    Shear,
    AreaRatio,
    Gap,
    Contact,
}

impl DebugViewMode {
    pub const ALL: [DebugViewMode; 9] = [
        DebugViewMode::Shaded,
        DebugViewMode::HoopStretch,
        DebugViewMode::AxialStretch,
        DebugViewMode::Shear,
        DebugViewMode::AreaRatio,
        DebugViewMode::Gap,
        DebugViewMode::Contact,
        DebugViewMode::UvGrid,
        DebugViewMode::QuadWireframe,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DebugViewMode::Shaded => "Shaded",
            DebugViewMode::UvGrid => "UV",
            DebugViewMode::QuadWireframe => "Wire",
            DebugViewMode::HoopStretch => "HoopStretch",
            DebugViewMode::AxialStretch => "AxialStretch",
            DebugViewMode::Shear => "Shear",
            DebugViewMode::AreaRatio => "AreaRatio",
            Self::Gap => "Gap",
            Self::Contact => "Contact",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            DebugViewMode::Shaded => 0,
            DebugViewMode::UvGrid => 2,
            DebugViewMode::QuadWireframe => 3,
            DebugViewMode::HoopStretch => 4,
            DebugViewMode::AxialStretch => 5,
            DebugViewMode::Shear => 6,
            DebugViewMode::AreaRatio => 7,
            Self::Gap => 8,
            Self::Contact => 9,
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
            lace_welt: false,
            back_seam: false,
            thigh_squish: 0.35,
            lod0_rings: 32,
            lod0_segments: 20,
        }
    }
}

impl StockingSilhouette {
    /// Longitudinal bounds shared by the mesh, preview, and texture bake.
    pub fn coverage_bounds(&self) -> [f32; 2] {
        let start = if self.open_toe {
            self.s_start().max(0.065)
        } else {
            self.s_start()
        };
        [start, self.s_end()]
    }

    /// Editable effective lower edge, constrained by the current upper edge.
    pub fn coverage_start_edit_bounds(&self) -> [f32; 2] {
        let min = if self.open_toe { 0.065 } else { 0.0 };
        let end = self.s_end();
        let mut max = (end - 0.08).min(0.85);
        if max + 0.08 > end {
            max = max.next_down();
        }
        [min, max.max(min)]
    }

    /// Editable upper edge, retaining the serialized minimum interval.
    pub fn coverage_end_edit_bounds(&self) -> [f32; 2] {
        let start = if self.open_toe && self.s_start <= 0.065 {
            0.0
        } else {
            self.s_start
        };
        [(start + 0.08).min(1.0), 1.0]
    }

    pub fn set_coverage_start(&mut self, value: f32) {
        let [min, max] = self.coverage_start_edit_bounds();
        if min == max {
            return;
        }
        let value = value.clamp(min, max);
        // At the open-toe floor preserve the latent lower edge if already
        // there, otherwise restore the original zero-based open-toe trim.
        if self.open_toe && value == min {
            if self.s_start > min {
                self.s_start = 0.0;
            }
        } else {
            self.s_start = value;
        }
    }

    pub fn set_coverage_end(&mut self, value: f32) {
        let [min, max] = self.coverage_end_edit_bounds();
        let end = value.clamp(min, max);
        if self.open_toe && self.s_start <= 0.065 && self.s_start + 0.08 > end {
            let mut start = (end - 0.08).max(0.0);
            if start + 0.08 > end {
                start = start.next_down().max(0.0);
            }
            self.s_start = start;
        }
        self.s_end = end;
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

/// Procedural decorative pattern overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PatternType {
    #[default]
    None,
    TopStripes,
    PolkaDot,
    Argyle,
    HeartMotif,
    DiamondJacquard,
    EyeletLace,
}

impl PatternType {
    pub const ALL: [PatternType; 7] = [
        PatternType::None,
        PatternType::TopStripes,
        PatternType::PolkaDot,
        PatternType::Argyle,
        PatternType::HeartMotif,
        PatternType::DiamondJacquard,
        PatternType::EyeletLace,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PatternType::None => "None",
            PatternType::TopStripes => "Stripes",
            PatternType::PolkaDot => "Dots",
            PatternType::Argyle => "Argyle",
            PatternType::HeartMotif => "Hearts",
            PatternType::DiamondJacquard => "Jacquard",
            PatternType::EyeletLace => "EyeletLace",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            PatternType::None => 0,
            PatternType::TopStripes => 1,
            PatternType::PolkaDot => 2,
            PatternType::Argyle => 3,
            PatternType::HeartMotif => 4,
            PatternType::DiamondJacquard => 5,
            PatternType::EyeletLace => 6,
        }
    }
}

/// Studio look-dev lighting & cyclorama backdrop preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LightingPreset {
    #[default]
    FashionSoftbox,
    WarmRim,
    HighKey,
    DramaticDark,
    AnimeKey,
    StudioCobalt,
}

impl LightingPreset {
    pub const ALL: [LightingPreset; 6] = [
        LightingPreset::FashionSoftbox,
        LightingPreset::WarmRim,
        LightingPreset::HighKey,
        LightingPreset::DramaticDark,
        LightingPreset::AnimeKey,
        LightingPreset::StudioCobalt,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LightingPreset::FashionSoftbox => "Softbox",
            LightingPreset::WarmRim => "WarmRim",
            LightingPreset::HighKey => "HighKey",
            LightingPreset::DramaticDark => "Dark",
            LightingPreset::AnimeKey => "Anime",
            LightingPreset::StudioCobalt => "Cobalt",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            LightingPreset::FashionSoftbox => 0,
            LightingPreset::WarmRim => 1,
            LightingPreset::HighKey => 2,
            LightingPreset::DramaticDark => 3,
            LightingPreset::AnimeKey => 4,
            LightingPreset::StudioCobalt => 5,
        }
    }
}

fn default_fiber_relief() -> f32 {
    1.0
}

fn default_yarn_variation() -> f32 {
    0.25
}

fn default_pattern_scale() -> f32 {
    1.0
}

fn default_pattern_opacity() -> f32 {
    0.85
}

fn default_damage_seed() -> u32 {
    42
}

/// Physical & procedural micro-textile parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextileParams {
    /// Optical yarn thickness in Denier (`5.0` ultra-sheer to `180.0` opaque).
    pub denier: f32,
    /// Linear RGB yarn base color `[r, g, b]`.
    pub base_color: [f32; 3],
    /// Optional linear RGB at the welt, blended along the garment.
    #[serde(default)]
    pub top_color: Option<[f32; 3]>,
    /// Linear RGB for motifs. None selects automatic contrast.
    #[serde(default)]
    pub pattern_color: Option<[f32; 3]>,
    /// Weave normal and displacement amplitude, independent of coverage.
    #[serde(default = "default_fiber_relief")]
    pub fiber_relief: f32,
    /// Correlated dye, density and roughness variation.
    #[serde(default = "default_yarn_variation")]
    pub yarn_variation: f32,
    /// Reference preview skin tone `[r, g, b]`.
    pub skin_color: [f32; 3],
    pub weave_type: WeaveType,
    /// Soft micro-fiber grazing sheen intensity `[0, 1]`.
    pub sheen: f32,
    /// Oil-shine / glossy clearcoat specular intensity `[0, 1]`.
    pub oiliness: f32,
    /// Base PBR coat weight, independent of oiliness; None follows the weave's oil-derived value.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_coat_weight_override"
    )]
    pub coat_weight_override: Option<f32>,
    /// Base dielectric roughness before local textile modulation; None preserves the automatic model.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_specular_roughness_override"
    )]
    pub specular_roughness_override: Option<f32>,
    /// Main dielectric reflection weight, independent of coverage, coat, and fuzz.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_specular_weight_override"
    )]
    pub specular_weight_override: Option<f32>,
    /// Base coating roughness independent of oiliness; None retains automatic roughness.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_coat_roughness_override"
    )]
    pub coat_roughness_override: Option<f32>,
    /// Primary anisotropy before direction filtering.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_anisotropy_override"
    )]
    pub anisotropy_override: Option<f32>,
    /// UV line-axis offset in half turns.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_axis_rotation_override"
    )]
    pub axis_rotation_override: Option<f32>,
    /// Micro normal slope multiplier, independent of the macro normal.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_micro_normal_override"
    )]
    pub micro_normal_override: Option<f32>,
    /// Blend from uniform main roughness to the legacy local variation.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_roughness_variation_override"
    )]
    pub roughness_variation_override: Option<f32>,
    /// Exponent controlling how strongly stretch increases transmittance.
    pub stretch_power: f32,
    pub reinforced_toe: bool,
    pub reinforced_heel: bool,
    pub reinforced_gusset: bool,
    #[serde(default)]
    pub pattern: PatternType,
    #[serde(default = "default_pattern_scale")]
    pub pattern_scale: f32,
    #[serde(default = "default_pattern_opacity")]
    pub pattern_opacity: f32,
    #[serde(default)]
    pub damage_runs: f32,
    #[serde(default = "default_damage_seed")]
    pub damage_seed: u32,
}

fn deserialize_coat_weight_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "coat_weight_override")
}

fn deserialize_specular_roughness_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "specular_roughness_override")
}

fn deserialize_specular_weight_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "specular_weight_override")
}

fn deserialize_coat_roughness_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "coat_roughness_override")
}

fn deserialize_anisotropy_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "anisotropy_override")
}

fn deserialize_axis_rotation_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "axis_rotation_override")
}

fn deserialize_micro_normal_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "micro_normal_override")
}

fn deserialize_roughness_variation_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f32>, D::Error> {
    deserialize_unit_override(deserializer, "roughness_variation_override")
}

fn deserialize_unit_override<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
    field: &str,
) -> Result<Option<f32>, D::Error> {
    match Option::<f64>::deserialize(deserializer)? {
        None => Ok(None),
        Some(value) if (0.0..=1.0).contains(&value) => Ok(Some(value as f32)),
        Some(_) => Err(serde::de::Error::custom(format_args!(
            "{field} must be null or a finite number in 0..=1"
        ))),
    }
}

impl TextileParams {
    /// A half turn leaves a line axis unchanged.
    pub fn axis_rotation_radians(&self) -> f32 {
        self.axis_rotation_override
            .filter(|x| (0.0..1.0).contains(x))
            .unwrap_or(0.0)
            * std::f32::consts::PI
    }

    pub fn micro_normal_gain(&self) -> f32 {
        self.micro_normal_override
            .filter(|x| (0.0..=1.0).contains(x))
            .unwrap_or(1.0)
    }

    pub fn roughness_variation(&self) -> f32 {
        self.roughness_variation_override
            .filter(|x| (0.0..=1.0).contains(x))
            .unwrap_or(1.0)
    }

    /// Use one accent for the entire garment so a gradient cannot split motifs.
    pub fn motif_dye(&self) -> [f32; 3] {
        self.pattern_color.unwrap_or_else(|| {
            let luminance = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let top = self.top_color.unwrap_or(self.base_color);
            if (luminance(self.base_color) + luminance(top)) * 0.5 > 0.35 {
                [0.025, 0.025, 0.032]
            } else {
                [0.84, 0.85, 0.88]
            }
        })
    }
}

impl Default for TextileParams {
    fn default() -> Self {
        Self {
            denier: 20.0,
            base_color: [0.055, 0.05, 0.06],
            top_color: None,
            pattern_color: None,
            fiber_relief: default_fiber_relief(),
            yarn_variation: default_yarn_variation(),
            skin_color: [0.89, 0.72, 0.62],
            weave_type: WeaveType::PlainSheerNylon,
            sheen: 0.48,
            oiliness: 0.28,
            coat_weight_override: None,
            specular_roughness_override: None,
            specular_weight_override: None,
            coat_roughness_override: None,
            anisotropy_override: None,
            axis_rotation_override: None,
            micro_normal_override: None,
            roughness_variation_override: None,
            stretch_power: 1.35,
            reinforced_toe: true,
            reinforced_heel: true,
            reinforced_gusset: true,
            pattern: PatternType::None,
            pattern_scale: 1.0,
            pattern_opacity: 0.85,
            damage_runs: 0.0,
            damage_seed: 42,
        }
    }
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn default_one_f32() -> f32 {
    1.0
}

fn is_one_f32(v: &f32) -> bool {
    (*v - 1.0).abs() < 1e-6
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
    #[serde(default)]
    pub lighting: LightingPreset,
    /// Macro depth-of-field strength `[0, 1]`, omitted from JSON when zero.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub macro_dof: f32,
    /// Soft linear-HDR highlight bloom strength `[0, 1]`, omitted from JSON when zero.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub bloom_strength: f32,
    /// Grazing silhouette flyaway micro-fiber shell strength `[0, 1]`, omitted from JSON when zero.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub flyaway_fuzz: f32,
    /// Azimuthal rotation of a manually selected local preview HDRI in degrees `[0, 360)`.
    /// The environment file itself is session-local and is not part of a recipe.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub env_hdri_rotation_deg: f32,
    /// Exposure multiplier for external studio HDRI `[0.1, 8.0]`, omitted when `1.0`.
    #[serde(default = "default_one_f32", skip_serializing_if = "is_one_f32")]
    pub env_hdri_exposure: f32,
}

impl Default for StyleParams {
    fn default() -> Self {
        Self {
            profile: StyleProfile::PhotorealPbr,
            npr_steps: 3.0,
            stylized_highlight_width: 0.22,
            rim_strength: 0.35,
            debug_view: DebugViewMode::Shaded,
            lighting: LightingPreset::FashionSoftbox,
            macro_dof: 0.0,
            bloom_strength: 0.0,
            flyaway_fuzz: 0.0,
            env_hdri_rotation_deg: 0.0,
            env_hdri_exposure: 1.0,
        }
    }
}

/// Which static body shape the exported garment should fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExportFitBasis {
    /// Keep the design's compression preview in the exported garment (legacy default).
    #[default]
    PreviewShape,
    /// Generate and bake against the selected mannequin before analytical compression.
    TargetNeutral,
}

impl ExportFitBasis {
    fn is_preview_shape(&self) -> bool {
        *self == Self::PreviewShape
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
    /// Optional downstream optical footprint; omitted from legacy recipe snapshots.
    #[serde(default, skip_serializing_if = "is_false")]
    pub optics_v1: bool,
    /// Map canonical fuzz weight into the GLB sheen color factor.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gltf_weighted_sheen: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub require_style_topology: bool,
    /// Export a separate static pose and camera companion.
    #[serde(default, skip_serializing_if = "is_false")]
    pub display_scene: bool,
    #[serde(default, skip_serializing_if = "ExportFitBasis::is_preview_shape")]
    pub fit_basis: ExportFitBasis,
    /// Optional static render-only LOD0 triangle budget, separate from fit and baking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_triangle_budget: Option<crate::render_budget::RenderTriangleBudget>,
}

impl Default for ExportProfile {
    fn default() -> Self {
        Self {
            normal_convention: NormalConvention::DirectX,
            macro_resolution: 1024,
            micro_resolution: 256,
            export_lods: true,
            export_body_squish_morph: true,
            optics_v1: false,
            gltf_weighted_sheen: false,
            require_style_topology: false,
            display_scene: false,
            fit_basis: ExportFitBasis::PreviewShape,
            render_triangle_budget: None,
        }
    }
}

/// Studio mannequin pose preset driven by the 14-bone UE5/MetaHuman FK solver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PosePreset {
    #[default]
    Relaxed,
    Contrapposto,
    HighHeel,
    WalkStride,
    Seated,
    SeatedCrossed,
    Squat,
    APose,
}

impl PosePreset {
    pub const ALL: [PosePreset; 8] = [
        PosePreset::Relaxed,
        PosePreset::Contrapposto,
        PosePreset::HighHeel,
        PosePreset::WalkStride,
        PosePreset::Seated,
        PosePreset::SeatedCrossed,
        PosePreset::Squat,
        PosePreset::APose,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PosePreset::Relaxed => "Relaxed",
            PosePreset::Contrapposto => "Contrapposto",
            PosePreset::HighHeel => "High-Heel",
            PosePreset::WalkStride => "Walk",
            PosePreset::Seated => "Seated",
            PosePreset::SeatedCrossed => "Crossed",
            PosePreset::Squat => "Squat",
            PosePreset::APose => "A-Pose",
        }
    }
}

/// Visual finish of the reference mannequin in the studio viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MannequinFinish {
    #[default]
    NaturalSkin,
    StudioClay,
}

impl MannequinFinish {
    pub const ALL: [MannequinFinish; 2] = [
        MannequinFinish::NaturalSkin,
        MannequinFinish::StudioClay,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MannequinFinish::NaturalSkin => "Natural Skin",
            MannequinFinish::StudioClay => "Studio Clay",
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            MannequinFinish::NaturalSkin => 0,
            MannequinFinish::StudioClay => 1,
        }
    }
}

fn default_transition_duration() -> f32 {
    0.55
}

/// Built-in CC0 1.0 female lower-body mannequin variants derived from MakeHuman / MPFB2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinMannequin {
    #[default]
    Cc0FemaleStandard,
    Cc0FemaleGeneric,
    Cc0FemaleAthletic,
}

impl BuiltinMannequin {
    pub const ALL: [BuiltinMannequin; 3] = [
        Self::Cc0FemaleStandard,
        Self::Cc0FemaleGeneric,
        Self::Cc0FemaleAthletic,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Cc0FemaleStandard => "builtin_cc0_female_lower",
            Self::Cc0FemaleGeneric => "builtin_cc0_female_generic_lower",
            Self::Cc0FemaleAthletic => "builtin_cc0_female_athletic_lower",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cc0FemaleStandard => "标准女性",
            Self::Cc0FemaleGeneric => "精修关节",
            Self::Cc0FemaleAthletic => "运动体态",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Cc0FemaleStandard => "CC0 标准",
            Self::Cc0FemaleGeneric => "CC0 精修",
            Self::Cc0FemaleAthletic => "CC0 运动",
        }
    }

    pub fn cli_name(self) -> &'static str {
        match self {
            Self::Cc0FemaleStandard => "standard",
            Self::Cc0FemaleGeneric => "generic",
            Self::Cc0FemaleAthletic => "athletic",
        }
    }

    pub fn from_cli_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "standard" | "default" | "cc0" | "cc0_female_standard" => Some(Self::Cc0FemaleStandard),
            "generic" | "cc0_female_generic" => Some(Self::Cc0FemaleGeneric),
            "athletic" | "muscle" | "cc0_female_athletic" => Some(Self::Cc0FemaleAthletic),
            _ => None,
        }
    }
}

fn default_use_cc0_mannequin() -> bool {
    true
}

/// Real-time skeletal posing & mannequin finish parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoseParams {
    #[serde(default)]
    pub preset: PosePreset,
    /// Additive knee bend override `[0.0, 1.0]`.
    #[serde(default)]
    pub knee_bend: f32,
    /// Additive pelvis hip shift / tilt `[-1.0, 1.0]`.
    #[serde(default)]
    pub hip_shift: f32,
    /// Additive high-heel plantar flexion arch `[0.0, 1.0]`.
    #[serde(default)]
    pub heel_arch: f32,
    #[serde(default)]
    pub animate_walk: bool,
    #[serde(default)]
    pub mannequin_finish: MannequinFinish,
    /// Duration (seconds) of smooth pose-to-pose transition animations.
    #[serde(default = "default_transition_duration")]
    pub transition_duration: f32,
    /// Selected built-in CC0 mannequin when no external body mesh is loaded.
    #[serde(default)]
    pub mannequin: BuiltinMannequin,
    /// Legacy deserialize-only field retained for backwards compatibility with older recipes.
    #[serde(default = "default_use_cc0_mannequin", skip_serializing)]
    pub use_cc0_mannequin: bool,
}

impl Default for PoseParams {
    fn default() -> Self {
        Self {
            preset: PosePreset::Relaxed,
            knee_bend: 0.0,
            hip_shift: 0.0,
            heel_arch: 0.0,
            animate_walk: false,
            mannequin_finish: MannequinFinish::NaturalSkin,
            transition_duration: default_transition_duration(),
            mannequin: BuiltinMannequin::default(),
            use_cc0_mannequin: default_use_cc0_mannequin(),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Orientation of the raw external mesh in right-handed source coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyInputOrientation {
    YUpPositiveZ,
    YUpNegativeZ,
    ZUpPositiveY,
    ZUpNegativeY,
}

/// Length represented by one raw source position unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyInputUnits {
    M,
    Dm,
    Cm,
    Mm,
}

impl BodyInputUnits {
    pub fn meters_per_unit(self) -> f32 {
        match self {
            Self::M => 1.0,
            Self::Dm => 0.1,
            Self::Cm => 0.01,
            Self::Mm => 0.001,
        }
    }
}

/// Explicit axes and units are an atomic choice. Omission keeps legacy Auto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalBodyInput {
    pub orientation: BodyInputOrientation,
    pub units: BodyInputUnits,
}

/// Complete deterministic garment recipe IR (`.rsk.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub schema_version: String,
    pub garment_class: GarmentClass,
    pub silhouette: StockingSilhouette,
    pub textile: TextileParams,
    pub industrial: crate::industrial::IndustrialSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_optics: Vec<crate::layer_optics::LayerOptics>,
    pub style: StyleParams,
    pub export: ExportProfile,
    /// Optional path to an external MetaHuman/custom lower-body `.obj` or `.glb` mesh.
    #[serde(default)]
    pub body_mesh_path: Option<String>,
    /// Portable export snapshots require the external mannequin to be supplied again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub body_mesh_required: bool,
    /// Explicit interpretation of external raw positions; None uses legacy Auto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_input: Option<ExternalBodyInput>,
    #[serde(default)]
    pub pose: PoseParams,
    /// Free-form, preset-decoupled procedural accessories & trims stack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accessories: Vec<AccessoryItem>,
}

impl Default for Recipe {
    fn default() -> Self {
        let mut recipe = Self::with_nominal_default_cut();
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(recipe.silhouette.cut_type);
        recipe
    }
}

impl Recipe {
    /// Fresh recipe with the original generic cut, for an explicitly selected non-bundled body.
    pub fn with_nominal_default_cut() -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            garment_class: GarmentClass::Stocking,
            silhouette: StockingSilhouette::default(),
            textile: TextileParams::default(),
            industrial: crate::industrial::IndustrialSpec::default(),
            layer_optics: Vec::new(),
            style: StyleParams::default(),
            export: ExportProfile::default(),
            body_mesh_path: None,
            body_mesh_required: false,
            body_input: None,
            pose: PoseParams::default(),
            accessories: Vec::new(),
        }
    }

    pub fn uses_bundled_cc0(&self) -> bool {
        self.body_mesh_path.is_none() && !self.body_mesh_required && self.body_input.is_none()
    }

    /// Initial cut height for this recipe's selected mannequin, not a constraint on an authored cut.
    pub fn default_s_end_for_cut(&self, cut: CutType) -> f32 {
        if self.uses_bundled_cc0() {
            match cut {
                CutType::ThighHigh => 0.66,
                CutType::Pantyhose => 0.90,
                _ => cut.default_s_end(),
            }
        } else {
            cut.default_s_end()
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        self.validate_industrial().map_err(serde::ser::Error::custom)?;
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        let recipe: Self = serde_json::from_str(s).or_else(|error| {
            use crate::industrial::IndustrialSpec;
            let mut value: serde_json::Value = serde_json::from_str(s)?;
            if let Some(spec) = value.get_mut("industrial") {
                if !IndustrialSpec::migrate_optics_flag(spec) {
                    return Err(error);
                }
            } else {
                // Pre-industrial recipes need the correct chart for their weave.
                let weave = serde_json::from_value(value["textile"]["weave_type"].clone())?;
                value["industrial"] = serde_json::to_value(IndustrialSpec::for_weave_default(weave))?;
            }
            serde_json::from_value(value)
        })?;
        recipe.validate_industrial().map_err(serde::de::Error::custom)?;
        Ok(recipe)
    }

    pub fn validate_industrial(&self) -> Result<(), String> {
        self.industrial.validate()?;
        crate::layer_optics::validate(&self.industrial, &self.layer_optics)
    }

    /// Whether a recipe contains any of the original decoration settings.
    pub fn has_legacy_decoration(&self) -> bool {
        self.silhouette.lace_welt
            || self.silhouette.back_seam
            || self.textile.pattern != PatternType::None
            || self.textile.pattern_color.is_some()
            || self.textile.damage_runs > 0.0
    }

    /// Remove decoration without changing garment construction, dye or weave.
    pub fn clear_legacy_decoration(&mut self) {
        self.silhouette.lace_welt = false;
        self.silhouette.back_seam = false;
        self.textile.pattern = PatternType::None;
        self.textile.pattern_color = None;
        self.textile.damage_runs = 0.0;
    }

    /// Synchronize optical `textile.denier` from the current industrial yarn specification.
    pub fn sync_denier_from_industrial(&mut self) {
        if let Some(d) = self.industrial.estimated_denier() {
            self.textile.denier = d;
            self.sanitize();
        }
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

        let tex = &mut self.textile;
        for color in [
            Some(&mut tex.base_color),
            tex.top_color.as_mut(),
            tex.pattern_color.as_mut(),
        ]
        .into_iter()
        .flatten()
        {
            *color = color.map(|c| c.clamp(0.0, 1.0));
        }
        tex.fiber_relief = tex.fiber_relief.clamp(0.0, 2.0);
        tex.yarn_variation = tex.yarn_variation.clamp(0.0, 1.0);
        tex.coat_weight_override = tex
            .coat_weight_override
            .filter(|weight| weight.is_finite())
            .map(|weight| weight.clamp(0.0, 1.0));
        tex.specular_roughness_override = tex
            .specular_roughness_override
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0));
        tex.specular_weight_override = tex
            .specular_weight_override
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0));
        tex.coat_roughness_override = tex
            .coat_roughness_override
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0));
        tex.anisotropy_override = tex
            .anisotropy_override
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0));
        tex.axis_rotation_override = tex
            .axis_rotation_override
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0));
        tex.micro_normal_override = tex
            .micro_normal_override
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0));
        tex.roughness_variation_override = tex
            .roughness_variation_override
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0));
        self.textile.denier = self.textile.denier.clamp(5.0, 180.0);
        self.textile.sheen = self.textile.sheen.clamp(0.0, 1.0);
        self.textile.oiliness = self.textile.oiliness.clamp(0.0, 1.0);
        self.textile.stretch_power = self.textile.stretch_power.clamp(0.2, 3.0);
        self.textile.pattern_scale = self.textile.pattern_scale.clamp(0.25, 4.0);
        self.textile.pattern_opacity = self.textile.pattern_opacity.clamp(0.0, 1.0);
        self.textile.damage_runs = self.textile.damage_runs.clamp(0.0, 1.0);

        self.style.npr_steps = self.style.npr_steps.clamp(2.0, 8.0);
        self.style.stylized_highlight_width = self.style.stylized_highlight_width.clamp(0.04, 0.6);
        self.style.rim_strength = self.style.rim_strength.clamp(0.0, 1.0);
        self.style.env_hdri_rotation_deg = if self.style.env_hdri_rotation_deg.is_finite() {
            self.style.env_hdri_rotation_deg.rem_euclid(360.0)
        } else {
            0.0
        };
        self.style.env_hdri_exposure = if self.style.env_hdri_exposure.is_finite() {
            self.style.env_hdri_exposure.clamp(0.1, 8.0)
        } else {
            1.0
        };

        self.export.macro_resolution = self.export.macro_resolution.clamp(256, 4096);
        self.export.micro_resolution = self.export.micro_resolution.clamp(64, 1024);

        self.pose.knee_bend = self.pose.knee_bend.clamp(0.0, 1.0);
        self.pose.hip_shift = self.pose.hip_shift.clamp(-1.0, 1.0);
        self.pose.heel_arch = self.pose.heel_arch.clamp(0.0, 1.0);
        self.pose.transition_duration = self.pose.transition_duration.clamp(0.0, 2.0);
        sanitize_accessories(&mut self.accessories);
    }

    /// Geometry-only cache key for the accessory stack so pure material tweaks
    /// update GPU uniforms without rebuilding meshes.
    pub fn accessories_geometry_key(&self) -> Vec<AccessoryGeometryKey> {
        self.accessories
            .iter()
            .map(AccessoryItem::geometry_key)
            .collect()
    }
}

#[cfg(test)]
mod tests;
