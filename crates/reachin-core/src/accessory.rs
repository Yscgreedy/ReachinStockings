//! Free-form, preset-decoupled procedural accessory & trim data model.
//!
//! Accessories are stored as an independent stack on [`crate::Recipe::accessories`]
//! and can also be saved/loaded standalone via [`AccessoryKit`] (`.rsk-acc.json`).
//! Each item references the body surface manifold via [`AccessoryAnchor`]
//! (`Surface`, `TrackWelt`, or parent-child `AttachTo`) and compiles its material
//! directly to canonical ASWF OpenPBR 1.0 (`open_pbr_surface`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::recipe::SCHEMA_VERSION;

/// Bilateral placement / symmetry mode for an accessory item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SymmetryMode {
    #[default]
    BothMirrored,
    LeftOnly,
    RightOnly,
    WaistGlobal,
}

impl SymmetryMode {
    pub const ALL: [SymmetryMode; 4] = [
        SymmetryMode::BothMirrored,
        SymmetryMode::LeftOnly,
        SymmetryMode::RightOnly,
        SymmetryMode::WaistGlobal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SymmetryMode::BothMirrored => "Both",
            SymmetryMode::LeftOnly => "Left",
            SymmetryMode::RightOnly => "Right",
            SymmetryMode::WaistGlobal => "Waist",
        }
    }
}

/// Semantic attachment sockets exposed by parent accessories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ParentSocket {
    #[default]
    Front,
    Outer,
    Inner,
    Back,
    Bottom,
    ClipFront,
    ClipBack,
}

impl ParentSocket {
    pub const ALL: [ParentSocket; 7] = [
        ParentSocket::Front,
        ParentSocket::Outer,
        ParentSocket::Inner,
        ParentSocket::Back,
        ParentSocket::Bottom,
        ParentSocket::ClipFront,
        ParentSocket::ClipBack,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ParentSocket::Front => "Front",
            ParentSocket::Outer => "Outer",
            ParentSocket::Inner => "Inner",
            ParentSocket::Back => "Back",
            ParentSocket::Bottom => "Bottom",
            ParentSocket::ClipFront => "ClipFront",
            ParentSocket::ClipBack => "ClipBack",
        }
    }
}

/// Parametric anchoring mode binding an accessory to the body, stocking welt,
/// or another accessory's semantic socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AccessoryAnchor {
    /// Absolute surface coordinates `(s ∈ [0, 1], theta_deg ∈ [-180, 180])`.
    /// By convention `theta_deg = 0°` is front, `90°` is outer/lateral,
    /// `-90°` is inner/medial, and `±180°` is rear seam.
    Surface {
        s: f32,
        theta_deg: f32,
        #[serde(default)]
        normal_offset: f32,
    },
    /// Tracks the stocking's upper welt edge (`silhouette.s_end + offset_s`).
    TrackWelt {
        #[serde(default)]
        offset_s: f32,
        #[serde(default)]
        theta_deg: f32,
        #[serde(default)]
        normal_offset: f32,
    },
    /// Attaches to a semantic socket on another accessory item.
    AttachTo {
        parent_id: String,
        #[serde(default)]
        socket: ParentSocket,
        #[serde(default)]
        offset_s: f32,
        #[serde(default)]
        offset_theta_deg: f32,
        #[serde(default)]
        normal_offset: f32,
    },
}

impl Default for AccessoryAnchor {
    fn default() -> Self {
        Self::TrackWelt {
            offset_s: -0.02,
            theta_deg: 0.0,
            normal_offset: 0.0,
        }
    }
}

/// Cross-section profile for circumferential straps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StrapProfile {
    #[default]
    Flat,
    Rolled,
    Piped,
}

impl StrapProfile {
    pub const ALL: [StrapProfile; 3] = [StrapProfile::Flat, StrapProfile::Rolled, StrapProfile::Piped];

    pub fn label(self) -> &'static str {
        match self {
            StrapProfile::Flat => "Flat",
            StrapProfile::Rolled => "Rolled",
            StrapProfile::Piped => "Piped",
        }
    }
}

/// Metallic hardware primitive shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HardwareShape {
    #[default]
    ORing,
    DRing,
    HeartRing,
    PinBuckle,
    RivetStud,
}

impl HardwareShape {
    pub const ALL: [HardwareShape; 5] = [
        HardwareShape::ORing,
        HardwareShape::DRing,
        HardwareShape::HeartRing,
        HardwareShape::PinBuckle,
        HardwareShape::RivetStud,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HardwareShape::ORing => "O-Ring",
            HardwareShape::DRing => "D-Ring",
            HardwareShape::HeartRing => "Heart",
            HardwareShape::PinBuckle => "Buckle",
            HardwareShape::RivetStud => "Rivet",
        }
    }
}

/// Hanging pendant / charm shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CharmShape {
    #[default]
    PearlDrop,
    Heart,
    Cross,
    Bell,
    Star,
    Diamond,
}

impl CharmShape {
    pub const ALL: [CharmShape; 6] = [
        CharmShape::PearlDrop,
        CharmShape::Heart,
        CharmShape::Cross,
        CharmShape::Bell,
        CharmShape::Star,
        CharmShape::Diamond,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CharmShape::PearlDrop => "Pearl",
            CharmShape::Heart => "Heart",
            CharmShape::Cross => "Cross",
            CharmShape::Bell => "Bell",
            CharmShape::Star => "Star",
            CharmShape::Diamond => "Diamond",
        }
    }
}

/// Procedural geometry primitive type and parameters for an accessory item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AccessoryKind {
    LegStrap {
        width: f32,
        thickness: f32,
        layers: u8,
        layer_gap: f32,
        profile: StrapProfile,
        squish: f32,
    },
    GarterBelt {
        waist_s: f32,
        belt_width: f32,
        strap_count: u8,
        strap_width: f32,
        track_welt: bool,
        target_s: f32,
        include_hardware: bool,
    },
    CrossLacing {
        s_start: f32,
        s_end: f32,
        span_deg: f32,
        crossings: u8,
        ribbon_width: f32,
        thickness: f32,
        include_eyelets: bool,
    },
    BowRibbon {
        loop_width: f32,
        loop_puff: f32,
        double_layer: bool,
        tail_length: f32,
        tail_spread_deg: f32,
        knot_size: f32,
        tilt_deg: f32,
    },
    Hardware {
        shape: HardwareShape,
        radius: f32,
        tube_radius: f32,
        tilt_deg: f32,
    },
    ChainDrape {
        end_s_offset: f32,
        end_theta_offset_deg: f32,
        full_wrap: bool,
        link_count: u16,
        sag: f32,
        thickness: f32,
    },
    LaceFrill {
        width: f32,
        pleats: u16,
        flare_deg: f32,
        layers: u8,
        scallop: f32,
    },
    Charm {
        shape: CharmShape,
        size: f32,
        drop_length: f32,
    },
}

impl AccessoryKind {
    pub fn kind_id(&self) -> &'static str {
        match self {
            AccessoryKind::LegStrap { .. } => "leg_strap",
            AccessoryKind::GarterBelt { .. } => "garter_belt",
            AccessoryKind::CrossLacing { .. } => "cross_lacing",
            AccessoryKind::BowRibbon { .. } => "bow_ribbon",
            AccessoryKind::Hardware { .. } => "hardware",
            AccessoryKind::ChainDrape { .. } => "chain_drape",
            AccessoryKind::LaceFrill { .. } => "lace_frill",
            AccessoryKind::Charm { .. } => "charm",
        }
    }

    pub fn is_compound(&self) -> bool {
        matches!(
            self,
            AccessoryKind::GarterBelt {
                include_hardware: true,
                ..
            } | AccessoryKind::CrossLacing {
                include_eyelets: true,
                ..
            }
        )
    }

    pub fn default_leg_strap() -> Self {
        Self::LegStrap {
            width: 0.018,
            thickness: 0.0028,
            layers: 1,
            layer_gap: 0.024,
            profile: StrapProfile::Flat,
            squish: 0.25,
        }
    }

    pub fn default_garter_belt() -> Self {
        Self::GarterBelt {
            waist_s: 0.87,
            belt_width: 0.024,
            strap_count: 4,
            strap_width: 0.011,
            track_welt: true,
            target_s: 0.66,
            include_hardware: true,
        }
    }

    pub fn default_cross_lacing() -> Self {
        Self::CrossLacing {
            s_start: 0.42,
            s_end: 0.62,
            span_deg: 58.0,
            crossings: 5,
            ribbon_width: 0.009,
            thickness: 0.0018,
            include_eyelets: true,
        }
    }

    pub fn default_bow_ribbon() -> Self {
        Self::BowRibbon {
            loop_width: 0.028,
            loop_puff: 0.013,
            double_layer: false,
            tail_length: 0.048,
            tail_spread_deg: 24.0,
            knot_size: 0.0085,
            tilt_deg: 0.0,
        }
    }

    pub fn default_hardware() -> Self {
        Self::Hardware {
            shape: HardwareShape::HeartRing,
            radius: 0.015,
            tube_radius: 0.0024,
            tilt_deg: 0.0,
        }
    }

    pub fn default_chain_drape() -> Self {
        Self::ChainDrape {
            end_s_offset: 0.0,
            end_theta_offset_deg: 110.0,
            full_wrap: false,
            link_count: 20,
            sag: 0.032,
            thickness: 0.0017,
        }
    }

    pub fn default_lace_frill() -> Self {
        Self::LaceFrill {
            width: 0.034,
            pleats: 18,
            flare_deg: 28.0,
            layers: 1,
            scallop: 0.35,
        }
    }

    pub fn default_charm() -> Self {
        Self::Charm {
            shape: CharmShape::PearlDrop,
            size: 0.011,
            drop_length: 0.018,
        }
    }
}

/// Curated OpenPBR 1.0 material preset families for accessories and trims.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AccessoryMaterialPreset {
    #[default]
    SilkSatin,
    Velvet,
    MatteLeather,
    PatentLeather,
    LaceRibbon,
    Gold,
    Silver,
    RoseGold,
    Gunmetal,
    PearlGem,
}

impl AccessoryMaterialPreset {
    pub const ALL: [AccessoryMaterialPreset; 10] = [
        AccessoryMaterialPreset::SilkSatin,
        AccessoryMaterialPreset::Velvet,
        AccessoryMaterialPreset::MatteLeather,
        AccessoryMaterialPreset::PatentLeather,
        AccessoryMaterialPreset::LaceRibbon,
        AccessoryMaterialPreset::Gold,
        AccessoryMaterialPreset::Silver,
        AccessoryMaterialPreset::RoseGold,
        AccessoryMaterialPreset::Gunmetal,
        AccessoryMaterialPreset::PearlGem,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AccessoryMaterialPreset::SilkSatin => "Silk",
            AccessoryMaterialPreset::Velvet => "Velvet",
            AccessoryMaterialPreset::MatteLeather => "Leather",
            AccessoryMaterialPreset::PatentLeather => "Patent",
            AccessoryMaterialPreset::LaceRibbon => "Lace",
            AccessoryMaterialPreset::Gold => "Gold",
            AccessoryMaterialPreset::Silver => "Silver",
            AccessoryMaterialPreset::RoseGold => "RoseGold",
            AccessoryMaterialPreset::Gunmetal => "Gunmetal",
            AccessoryMaterialPreset::PearlGem => "Pearl",
        }
    }
}

fn default_opacity() -> f32 {
    1.0
}

/// Independent OpenPBR-backed material slot for an accessory part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessoryMaterial {
    #[serde(default)]
    pub preset: AccessoryMaterialPreset,
    pub base_color: [f32; 3],
    pub metalness: f32,
    pub roughness: f32,
    #[serde(default)]
    pub coat_weight: f32,
    #[serde(default)]
    pub fuzz_weight: f32,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
}

impl Default for AccessoryMaterial {
    fn default() -> Self {
        Self::from_preset(AccessoryMaterialPreset::SilkSatin)
    }
}

impl AccessoryMaterial {
    pub fn from_preset(preset: AccessoryMaterialPreset) -> Self {
        match preset {
            AccessoryMaterialPreset::SilkSatin => Self {
                preset,
                base_color: [0.065, 0.055, 0.072],
                metalness: 0.0,
                roughness: 0.24,
                coat_weight: 0.32,
                fuzz_weight: 0.28,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::Velvet => Self {
                preset,
                base_color: [0.16, 0.032, 0.058],
                metalness: 0.0,
                roughness: 0.68,
                coat_weight: 0.0,
                fuzz_weight: 0.85,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::MatteLeather => Self {
                preset,
                base_color: [0.045, 0.042, 0.046],
                metalness: 0.0,
                roughness: 0.44,
                coat_weight: 0.22,
                fuzz_weight: 0.06,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::PatentLeather => Self {
                preset,
                base_color: [0.032, 0.030, 0.035],
                metalness: 0.0,
                roughness: 0.14,
                coat_weight: 0.95,
                fuzz_weight: 0.0,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::LaceRibbon => Self {
                preset,
                base_color: [0.88, 0.86, 0.89],
                metalness: 0.0,
                roughness: 0.56,
                coat_weight: 0.0,
                fuzz_weight: 0.42,
                opacity: 0.92,
            },
            AccessoryMaterialPreset::Gold => Self {
                preset,
                base_color: [0.94, 0.72, 0.34],
                metalness: 1.0,
                roughness: 0.18,
                coat_weight: 0.15,
                fuzz_weight: 0.0,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::Silver => Self {
                preset,
                base_color: [0.88, 0.89, 0.92],
                metalness: 1.0,
                roughness: 0.14,
                coat_weight: 0.12,
                fuzz_weight: 0.0,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::RoseGold => Self {
                preset,
                base_color: [0.92, 0.62, 0.52],
                metalness: 1.0,
                roughness: 0.18,
                coat_weight: 0.12,
                fuzz_weight: 0.0,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::Gunmetal => Self {
                preset,
                base_color: [0.28, 0.30, 0.34],
                metalness: 0.94,
                roughness: 0.26,
                coat_weight: 0.10,
                fuzz_weight: 0.0,
                opacity: 1.0,
            },
            AccessoryMaterialPreset::PearlGem => Self {
                preset,
                base_color: [0.94, 0.91, 0.89],
                metalness: 0.05,
                roughness: 0.16,
                coat_weight: 0.92,
                fuzz_weight: 0.14,
                opacity: 1.0,
            },
        }
    }

    pub fn sanitize(&mut self) {
        self.base_color = self.base_color.map(|c| {
            if c.is_finite() {
                c.clamp(0.0, 1.0)
            } else {
                0.5
            }
        });
        self.metalness = sanitize_unit(self.metalness, 0.0);
        self.roughness = sanitize_range(self.roughness, 0.04, 1.0, 0.35);
        self.coat_weight = sanitize_unit(self.coat_weight, 0.0);
        self.fuzz_weight = sanitize_unit(self.fuzz_weight, 0.0);
        self.opacity = sanitize_range(self.opacity, 0.05, 1.0, 1.0);
    }

    /// True when the fragment shader should evaluate procedural lace cutout alpha.
    pub fn is_lace(&self) -> bool {
        self.preset == AccessoryMaterialPreset::LaceRibbon
    }
}

fn default_true() -> bool {
    true
}

/// A single user-authored accessory node in `Recipe::accessories`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessoryItem {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub symmetry: SymmetryMode,
    #[serde(default)]
    pub anchor: AccessoryAnchor,
    pub kind: AccessoryKind,
    #[serde(default)]
    pub material: AccessoryMaterial,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_material: Option<AccessoryMaterial>,
}

/// Geometry-only signature used by the renderer cache so pure material tweaks
/// (color, metallic, roughness, coat, fuzz) update uniforms with zero mesh rebuild.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessoryGeometryKey {
    pub id: String,
    pub enabled: bool,
    pub symmetry: SymmetryMode,
    pub anchor: AccessoryAnchor,
    pub kind: AccessoryKind,
}

impl AccessoryItem {
    pub fn new(id: impl Into<String>, name: impl Into<String>, kind: AccessoryKind) -> Self {
        let symmetry = match kind {
            AccessoryKind::GarterBelt { .. } => SymmetryMode::WaistGlobal,
            _ => SymmetryMode::BothMirrored,
        };
        let (material, hardware_material) = match kind {
            AccessoryKind::LegStrap { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::MatteLeather),
                None,
            ),
            AccessoryKind::GarterBelt { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::SilkSatin),
                Some(AccessoryMaterial::from_preset(AccessoryMaterialPreset::Gold)),
            ),
            AccessoryKind::CrossLacing { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::SilkSatin),
                Some(AccessoryMaterial::from_preset(
                    AccessoryMaterialPreset::Silver,
                )),
            ),
            AccessoryKind::BowRibbon { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::SilkSatin),
                None,
            ),
            AccessoryKind::Hardware { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::Silver),
                None,
            ),
            AccessoryKind::ChainDrape { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::Silver),
                None,
            ),
            AccessoryKind::LaceFrill { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::LaceRibbon),
                None,
            ),
            AccessoryKind::Charm { .. } => (
                AccessoryMaterial::from_preset(AccessoryMaterialPreset::PearlGem),
                None,
            ),
        };
        let anchor = match &kind {
            AccessoryKind::LegStrap { .. } => AccessoryAnchor::TrackWelt {
                offset_s: -0.055,
                theta_deg: 0.0,
                normal_offset: 0.0,
            },
            AccessoryKind::GarterBelt { waist_s, .. } => AccessoryAnchor::Surface {
                s: *waist_s,
                theta_deg: 0.0,
                normal_offset: 0.0,
            },
            AccessoryKind::CrossLacing { s_start, s_end, .. } => AccessoryAnchor::Surface {
                s: (s_start + s_end) * 0.5,
                theta_deg: 90.0,
                normal_offset: 0.0,
            },
            AccessoryKind::BowRibbon { .. } => AccessoryAnchor::TrackWelt {
                offset_s: -0.025,
                theta_deg: 90.0,
                normal_offset: 0.0,
            },
            AccessoryKind::Hardware { .. } => AccessoryAnchor::TrackWelt {
                offset_s: -0.055,
                theta_deg: 0.0,
                normal_offset: 0.0,
            },
            AccessoryKind::ChainDrape { .. } => AccessoryAnchor::TrackWelt {
                offset_s: -0.055,
                theta_deg: 0.0,
                normal_offset: 0.0,
            },
            AccessoryKind::LaceFrill { .. } => AccessoryAnchor::TrackWelt {
                offset_s: -0.008,
                theta_deg: 0.0,
                normal_offset: 0.0,
            },
            AccessoryKind::Charm { .. } => AccessoryAnchor::TrackWelt {
                offset_s: -0.055,
                theta_deg: 0.0,
                normal_offset: 0.0,
            },
        };
        Self {
            id: id.into(),
            name: name.into(),
            enabled: true,
            symmetry,
            anchor,
            kind,
            material,
            hardware_material,
        }
    }

    pub fn effective_hardware_material(&self) -> AccessoryMaterial {
        self.hardware_material
            .clone()
            .unwrap_or_else(|| AccessoryMaterial::from_preset(AccessoryMaterialPreset::Gold))
    }

    pub fn geometry_key(&self) -> AccessoryGeometryKey {
        AccessoryGeometryKey {
            id: self.id.clone(),
            enabled: self.enabled,
            symmetry: self.symmetry,
            anchor: self.anchor.clone(),
            kind: self.kind.clone(),
        }
    }

    pub fn sanitize(&mut self) {
        self.material.sanitize();
        if let Some(hw) = self.hardware_material.as_mut() {
            hw.sanitize();
        }
        match &mut self.anchor {
            AccessoryAnchor::Surface {
                s,
                theta_deg,
                normal_offset,
            } => {
                *s = sanitize_range(*s, 0.03, 0.96, 0.55);
                *theta_deg = sanitize_range(*theta_deg, -180.0, 180.0, 0.0);
                *normal_offset = sanitize_range(*normal_offset, -0.006, 0.025, 0.0);
            }
            AccessoryAnchor::TrackWelt {
                offset_s,
                theta_deg,
                normal_offset,
            } => {
                *offset_s = sanitize_range(*offset_s, -0.35, 0.25, -0.02);
                *theta_deg = sanitize_range(*theta_deg, -180.0, 180.0, 0.0);
                *normal_offset = sanitize_range(*normal_offset, -0.006, 0.025, 0.0);
            }
            AccessoryAnchor::AttachTo {
                offset_s,
                offset_theta_deg,
                normal_offset,
                ..
            } => {
                *offset_s = sanitize_range(*offset_s, -0.25, 0.25, 0.0);
                *offset_theta_deg = sanitize_range(*offset_theta_deg, -180.0, 180.0, 0.0);
                *normal_offset = sanitize_range(*normal_offset, -0.006, 0.025, 0.0);
            }
        }
        match &mut self.kind {
            AccessoryKind::LegStrap {
                width,
                thickness,
                layers,
                layer_gap,
                squish,
                ..
            } => {
                *width = sanitize_range(*width, 0.005, 0.065, 0.018);
                *thickness = sanitize_range(*thickness, 0.0008, 0.009, 0.0028);
                *layers = (*layers).clamp(1, 3);
                *layer_gap = sanitize_range(*layer_gap, 0.006, 0.08, 0.024);
                *squish = sanitize_unit(*squish, 0.25);
            }
            AccessoryKind::GarterBelt {
                waist_s,
                belt_width,
                strap_count,
                strap_width,
                target_s,
                ..
            } => {
                *waist_s = sanitize_range(*waist_s, 0.78, 0.96, 0.87);
                *belt_width = sanitize_range(*belt_width, 0.010, 0.055, 0.024);
                *strap_count = match *strap_count {
                    0..=3 => 2,
                    4..=5 => 4,
                    _ => 6,
                };
                *strap_width = sanitize_range(*strap_width, 0.005, 0.028, 0.011);
                *target_s = sanitize_range(*target_s, 0.30, (*waist_s - 0.06).max(0.32), 0.64);
            }
            AccessoryKind::CrossLacing {
                s_start,
                s_end,
                span_deg,
                crossings,
                ribbon_width,
                thickness,
                ..
            } => {
                *s_start = sanitize_range(*s_start, 0.08, 0.88, 0.42);
                *s_end = sanitize_range(*s_end, (*s_start + 0.05).min(0.95), 0.95, 0.62);
                *span_deg = sanitize_range(*span_deg, 18.0, 140.0, 58.0);
                *crossings = (*crossings).clamp(2, 10);
                *ribbon_width = sanitize_range(*ribbon_width, 0.003, 0.024, 0.009);
                *thickness = sanitize_range(*thickness, 0.0008, 0.005, 0.0018);
            }
            AccessoryKind::BowRibbon {
                loop_width,
                loop_puff,
                tail_length,
                tail_spread_deg,
                knot_size,
                tilt_deg,
                ..
            } => {
                *loop_width = sanitize_range(*loop_width, 0.010, 0.075, 0.028);
                *loop_puff = sanitize_range(*loop_puff, 0.004, 0.032, 0.013);
                *tail_length = sanitize_range(*tail_length, 0.0, 0.14, 0.048);
                *tail_spread_deg = sanitize_range(*tail_spread_deg, 4.0, 60.0, 24.0);
                *knot_size = sanitize_range(*knot_size, 0.004, 0.022, 0.0085);
                *tilt_deg = sanitize_range(*tilt_deg, -90.0, 90.0, 0.0);
            }
            AccessoryKind::Hardware {
                radius,
                tube_radius,
                tilt_deg,
                ..
            } => {
                *radius = sanitize_range(*radius, 0.005, 0.042, 0.015);
                *tube_radius = sanitize_range(*tube_radius, 0.001, 0.008, 0.0024);
                *tilt_deg = sanitize_range(*tilt_deg, -90.0, 90.0, 0.0);
            }
            AccessoryKind::ChainDrape {
                end_s_offset,
                end_theta_offset_deg,
                link_count,
                sag,
                thickness,
                ..
            } => {
                *end_s_offset = sanitize_range(*end_s_offset, -0.25, 0.25, 0.0);
                *end_theta_offset_deg = sanitize_range(*end_theta_offset_deg, -180.0, 180.0, 110.0);
                *link_count = (*link_count).clamp(6, 56);
                *sag = sanitize_range(*sag, 0.0, 0.12, 0.032);
                *thickness = sanitize_range(*thickness, 0.0008, 0.005, 0.0017);
            }
            AccessoryKind::LaceFrill {
                width,
                pleats,
                flare_deg,
                layers,
                scallop,
            } => {
                *width = sanitize_range(*width, 0.012, 0.095, 0.034);
                *pleats = (*pleats).clamp(6, 40);
                *flare_deg = sanitize_range(*flare_deg, 0.0, 65.0, 28.0);
                *layers = (*layers).clamp(1, 2);
                *scallop = sanitize_unit(*scallop, 0.35);
            }
            AccessoryKind::Charm {
                size, drop_length, ..
            } => {
                *size = sanitize_range(*size, 0.004, 0.032, 0.011);
                *drop_length = sanitize_range(*drop_length, 0.004, 0.065, 0.018);
            }
        }
    }
}

/// Sanitize a list of accessories: ensure unique non-empty IDs, clamp all fields,
/// and break dangling or cyclic `AttachTo` parent references into safe `TrackWelt`.
pub fn sanitize_accessories(items: &mut [AccessoryItem]) {
    let mut used = HashSet::with_capacity(items.len());
    for (idx, item) in items.iter_mut().enumerate() {
        if item.id.trim().is_empty() || used.contains(&item.id) {
            let mut n = idx + 1;
            loop {
                let candidate = format!("acc_{n}");
                if !used.contains(&candidate) {
                    item.id = candidate;
                    break;
                }
                n += 1;
            }
        }
        used.insert(item.id.clone());
        item.sanitize();
    }

    let parent_of: HashMap<String, String> = items
        .iter()
        .filter_map(|item| match &item.anchor {
            AccessoryAnchor::AttachTo { parent_id, .. } => {
                Some((item.id.clone(), parent_id.clone()))
            }
            _ => None,
        })
        .collect();

    let mut invalid_ids = Vec::new();
    for item in items.iter() {
        if let AccessoryAnchor::AttachTo { parent_id, .. } = &item.anchor {
            if !used.contains(parent_id) || parent_id == &item.id {
                invalid_ids.push(item.id.clone());
                continue;
            }
            // Detect cycle by walking parent chain.
            let mut visited = HashSet::new();
            visited.insert(item.id.as_str());
            let mut cur = Some(parent_id.as_str());
            while let Some(pid) = cur {
                if !visited.insert(pid) {
                    invalid_ids.push(item.id.clone());
                    break;
                }
                cur = parent_of.get(pid).map(String::as_str);
            }
        }
    }

    for item in items.iter_mut() {
        if invalid_ids.contains(&item.id) {
            let (theta_deg, normal_offset) = match &item.anchor {
                AccessoryAnchor::AttachTo {
                    offset_theta_deg,
                    normal_offset,
                    ..
                } => (*offset_theta_deg, *normal_offset),
                _ => (0.0, 0.0),
            };
            item.anchor = AccessoryAnchor::TrackWelt {
                offset_s: -0.03,
                theta_deg,
                normal_offset,
            };
        }
    }
}

/// Standalone saveable/loadable accessory kit (`.rsk-acc.json`), completely decoupled
/// from stocking presets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessoryKit {
    pub schema_version: String,
    pub name: String,
    pub accessories: Vec<AccessoryItem>,
}

impl AccessoryKit {
    pub fn new(name: impl Into<String>, mut accessories: Vec<AccessoryItem>) -> Self {
        sanitize_accessories(&mut accessories);
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            name: name.into(),
            accessories,
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }
}

/// Metadata entry for built-in non-bound accessory starter kits.
#[derive(Debug, Clone, Copy)]
pub struct AccessoryKitInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const ACCESSORY_KITS: &[AccessoryKitInfo] = &[
    AccessoryKitInfo {
        id: "french_garter",
        name: "French Garter",
        description: "4-strap satin garter belt with gold clasps and outer bows",
    },
    AccessoryKitInfo {
        id: "tech_harness_chain",
        name: "Harness & Chain",
        description: "Double leather thigh strap, O-ring, draped chain, and cross charm",
    },
    AccessoryKitInfo {
        id: "lolita_frill_bow",
        name: "Lace Frill & Bow",
        description: "Double-layer ivory lace ruffle with satin bow and pearl drop",
    },
    AccessoryKitInfo {
        id: "ballet_lacing",
        name: "Ballet Lacing",
        description: "Outer-leg satin cross-lacing with silver eyelets and top bow",
    },
];

/// Construct a built-in starter accessory kit decoupled from stocking presets.
pub fn find_accessory_kit(id: &str) -> Option<AccessoryKit> {
    match id {
        "french_garter" => {
            let mut belt = AccessoryItem::new(
                "kit_garter_belt",
                "吊袜带",
                AccessoryKind::GarterBelt {
                    waist_s: 0.87,
                    belt_width: 0.024,
                    strap_count: 4,
                    strap_width: 0.011,
                    track_welt: true,
                    target_s: 0.66,
                    include_hardware: true,
                },
            );
            belt.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::SilkSatin);
            belt.hardware_material =
                Some(AccessoryMaterial::from_preset(AccessoryMaterialPreset::Gold));

            let mut bow = AccessoryItem::new(
                "kit_garter_bow",
                "袜夹蝴蝶结",
                AccessoryKind::BowRibbon {
                    loop_width: 0.024,
                    loop_puff: 0.011,
                    double_layer: false,
                    tail_length: 0.042,
                    tail_spread_deg: 22.0,
                    knot_size: 0.0075,
                    tilt_deg: 0.0,
                },
            );
            bow.anchor = AccessoryAnchor::AttachTo {
                parent_id: "kit_garter_belt".to_string(),
                socket: ParentSocket::ClipFront,
                offset_s: 0.005,
                offset_theta_deg: 0.0,
                normal_offset: 0.002,
            };
            bow.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::SilkSatin);
            Some(AccessoryKit::new("French Garter", vec![belt, bow]))
        }
        "tech_harness_chain" => {
            let mut strap = AccessoryItem::new(
                "kit_harness_strap",
                "双层腿环",
                AccessoryKind::LegStrap {
                    width: 0.017,
                    thickness: 0.0032,
                    layers: 2,
                    layer_gap: 0.032,
                    profile: StrapProfile::Piped,
                    squish: 0.36,
                },
            );
            strap.symmetry = SymmetryMode::LeftOnly;
            strap.anchor = AccessoryAnchor::TrackWelt {
                offset_s: -0.055,
                theta_deg: 0.0,
                normal_offset: 0.0,
            };
            strap.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::MatteLeather);

            let mut ring = AccessoryItem::new(
                "kit_harness_ring",
                "心形扣环",
                AccessoryKind::Hardware {
                    shape: HardwareShape::HeartRing,
                    radius: 0.017,
                    tube_radius: 0.0026,
                    tilt_deg: 0.0,
                },
            );
            ring.symmetry = SymmetryMode::LeftOnly;
            ring.anchor = AccessoryAnchor::AttachTo {
                parent_id: "kit_harness_strap".to_string(),
                socket: ParentSocket::Front,
                offset_s: 0.0,
                offset_theta_deg: 0.0,
                normal_offset: 0.002,
            };
            ring.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::Silver);

            let mut chain = AccessoryItem::new(
                "kit_harness_chain",
                "垂坠链条",
                AccessoryKind::ChainDrape {
                    end_s_offset: 0.0,
                    end_theta_offset_deg: 115.0,
                    full_wrap: false,
                    link_count: 22,
                    sag: 0.038,
                    thickness: 0.0018,
                },
            );
            chain.symmetry = SymmetryMode::LeftOnly;
            chain.anchor = AccessoryAnchor::AttachTo {
                parent_id: "kit_harness_ring".to_string(),
                socket: ParentSocket::Bottom,
                offset_s: 0.0,
                offset_theta_deg: 0.0,
                normal_offset: 0.001,
            };
            chain.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::Silver);

            let mut charm = AccessoryItem::new(
                "kit_harness_charm",
                "十字挂坠",
                AccessoryKind::Charm {
                    shape: CharmShape::Cross,
                    size: 0.014,
                    drop_length: 0.022,
                },
            );
            charm.symmetry = SymmetryMode::LeftOnly;
            charm.anchor = AccessoryAnchor::AttachTo {
                parent_id: "kit_harness_ring".to_string(),
                socket: ParentSocket::Bottom,
                offset_s: 0.0,
                offset_theta_deg: 0.0,
                normal_offset: 0.001,
            };
            charm.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::Silver);

            Some(AccessoryKit::new(
                "Harness & Chain",
                vec![strap, ring, chain, charm],
            ))
        }
        "lolita_frill_bow" => {
            let mut frill = AccessoryItem::new(
                "kit_lolita_frill",
                "双层荷叶边",
                AccessoryKind::LaceFrill {
                    width: 0.036,
                    pleats: 22,
                    flare_deg: 30.0,
                    layers: 2,
                    scallop: 0.45,
                },
            );
            frill.anchor = AccessoryAnchor::TrackWelt {
                offset_s: -0.006,
                theta_deg: 0.0,
                normal_offset: 0.0,
            };
            frill.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::LaceRibbon);

            let mut bow = AccessoryItem::new(
                "kit_lolita_bow",
                "丝缎蝴蝶结",
                AccessoryKind::BowRibbon {
                    loop_width: 0.030,
                    loop_puff: 0.015,
                    double_layer: true,
                    tail_length: 0.056,
                    tail_spread_deg: 26.0,
                    knot_size: 0.009,
                    tilt_deg: 0.0,
                },
            );
            bow.anchor = AccessoryAnchor::AttachTo {
                parent_id: "kit_lolita_frill".to_string(),
                socket: ParentSocket::Outer,
                offset_s: 0.0,
                offset_theta_deg: 0.0,
                normal_offset: 0.003,
            };
            let mut ribbon = AccessoryMaterial::from_preset(AccessoryMaterialPreset::SilkSatin);
            ribbon.base_color = [0.88, 0.84, 0.88];
            bow.material = ribbon;

            let mut charm = AccessoryItem::new(
                "kit_lolita_pearl",
                "珍珠挂坠",
                AccessoryKind::Charm {
                    shape: CharmShape::PearlDrop,
                    size: 0.011,
                    drop_length: 0.018,
                },
            );
            charm.anchor = AccessoryAnchor::AttachTo {
                parent_id: "kit_lolita_bow".to_string(),
                socket: ParentSocket::Bottom,
                offset_s: 0.0,
                offset_theta_deg: 0.0,
                normal_offset: 0.002,
            };
            charm.material = AccessoryMaterial::from_preset(AccessoryMaterialPreset::PearlGem);

            Some(AccessoryKit::new(
                "Lace Frill & Bow",
                vec![frill, bow, charm],
            ))
        }
        "ballet_lacing" => {
            let mut lacing = AccessoryItem::new(
                "kit_ballet_lacing",
                "交叉系带",
                AccessoryKind::CrossLacing {
                    s_start: 0.36,
                    s_end: 0.62,
                    span_deg: 62.0,
                    crossings: 6,
                    ribbon_width: 0.009,
                    thickness: 0.002,
                    include_eyelets: true,
                },
            );
            lacing.anchor = AccessoryAnchor::Surface {
                s: 0.49,
                theta_deg: 90.0,
                normal_offset: 0.0,
            };
            let mut satin = AccessoryMaterial::from_preset(AccessoryMaterialPreset::SilkSatin);
            satin.base_color = [0.48, 0.14, 0.22];
            lacing.material = satin.clone();
            lacing.hardware_material =
                Some(AccessoryMaterial::from_preset(AccessoryMaterialPreset::Silver));

            let mut bow = AccessoryItem::new(
                "kit_ballet_bow",
                "系带顶结",
                AccessoryKind::BowRibbon {
                    loop_width: 0.026,
                    loop_puff: 0.012,
                    double_layer: false,
                    tail_length: 0.064,
                    tail_spread_deg: 24.0,
                    knot_size: 0.008,
                    tilt_deg: 0.0,
                },
            );
            bow.anchor = AccessoryAnchor::Surface {
                s: 0.625,
                theta_deg: 90.0,
                normal_offset: 0.002,
            };
            bow.material = satin;
            Some(AccessoryKit::new("Ballet Lacing", vec![lacing, bow]))
        }
        _ => None,
    }
}

#[inline]
fn sanitize_unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

#[inline]
fn sanitize_range(v: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Recipe;

    #[test]
    fn all_accessory_kinds_and_kits_roundtrip_json() {
        for kit_info in ACCESSORY_KITS {
            let kit = find_accessory_kit(kit_info.id).expect("kit exists");
            let json = kit.to_json_pretty().expect("serialize kit");
            let back = AccessoryKit::from_json(&json).expect("deserialize kit");
            assert_eq!(kit, back);
        }

        let kinds = vec![
            AccessoryKind::default_leg_strap(),
            AccessoryKind::default_garter_belt(),
            AccessoryKind::default_cross_lacing(),
            AccessoryKind::default_bow_ribbon(),
            AccessoryKind::default_hardware(),
            AccessoryKind::default_chain_drape(),
            AccessoryKind::default_lace_frill(),
            AccessoryKind::default_charm(),
        ];
        let items: Vec<_> = kinds
            .into_iter()
            .enumerate()
            .map(|(i, k)| AccessoryItem::new(format!("a_{i}"), k.kind_id(), k))
            .collect();
        let kit = AccessoryKit::new("All Kinds", items);
        let back = AccessoryKit::from_json(&kit.to_json_pretty().unwrap()).unwrap();
        assert_eq!(kit, back);
    }

    #[test]
    fn sanitize_breaks_parent_cycles_and_deduplicates_ids() {
        let mut a = AccessoryItem::new("dup", "A", AccessoryKind::default_leg_strap());
        let mut b = AccessoryItem::new("dup", "B", AccessoryKind::default_bow_ribbon());
        a.anchor = AccessoryAnchor::AttachTo {
            parent_id: "acc_2".into(),
            socket: ParentSocket::Front,
            offset_s: 0.0,
            offset_theta_deg: 0.0,
            normal_offset: 0.0,
        };
        b.anchor = AccessoryAnchor::AttachTo {
            parent_id: "dup".into(),
            socket: ParentSocket::Bottom,
            offset_s: 0.0,
            offset_theta_deg: 0.0,
            normal_offset: 0.0,
        };
        let mut items = vec![a, b];
        sanitize_accessories(&mut items);
        assert_ne!(items[0].id, items[1].id);
        assert!(matches!(items[0].anchor, AccessoryAnchor::TrackWelt { .. }));
        assert!(matches!(items[1].anchor, AccessoryAnchor::TrackWelt { .. }));
    }

    #[test]
    fn empty_accessories_omitted_from_legacy_recipe_json() {
        let r = Recipe::default();
        let json = r.to_json_pretty().unwrap();
        assert!(!json.contains("accessories"));
        assert_eq!(Recipe::from_json(&json).unwrap().accessories.len(), 0);
    }
}
