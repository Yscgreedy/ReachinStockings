//! Zero-UI-dependency domain core for ReachinStockings.
//!
//! Defines the declarative Recipe IR, built-in presets, and reusable
//! garment/domain traits for generalizing beyond stockings.
//! Coordinate contract: canonical right-handed Y-up meters (+X left, +Z forward);
//! owns pure domain types/parameters, not body IO, meshing, or UI.

pub mod accessory;
pub mod adaptive_refinement;
pub mod covered;
pub mod dynamics;
pub mod external_contact;
pub mod fabric;
pub mod industrial;
pub mod knit;
pub mod knit_structure;
pub mod layer_optics;
pub mod leg_override;
pub mod mass_ledger;
pub mod openpbr;
pub mod pattern_layer;
pub mod presets;
pub mod product;
pub mod product_compiler;
pub mod product_library;
pub mod recipe;
pub mod regional_strain;
pub mod render_budget;
pub mod sizing;
pub mod staple;
pub mod strain;
pub mod damage;
pub mod stitch_chart;
pub mod tension;
pub mod thickness;
pub mod wetness;
pub mod wetness_mechanics;
pub mod yarn_count;

pub mod wardrobe;
pub mod wardrobe_replay;

/// Current Recipe IR schema version.
pub const SCHEMA_VERSION: &str = "0.1.0";

pub use accessory::{
    ACCESSORY_KITS, AccessoryAnchor, AccessoryGeometryKey, AccessoryItem, AccessoryKind,
    AccessoryKit, AccessoryKitInfo, AccessoryMaterial, AccessoryMaterialPreset, CharmShape,
    HardwareShape, ParentSocket, StrapProfile, SymmetryMode, find_accessory_kit,
    sanitize_accessories,
};
pub use openpbr::{OpenPbrSurface, StockingOpticalExt};
pub use presets::{
    PRESETS, PresetCutDefaults, create_design, create_design_for_body,
    find_preset, find_preset_with_nominal_cut, preset_names,
};
pub use recipe::{
    BodyInputOrientation, BodyInputUnits, BuiltinMannequin, CutType, DebugViewMode,
    ExportFitBasis, ExportProfile, ExternalBodyInput, GarmentClass, LightingPreset,
    MannequinFinish, NormalConvention, PatternType, PoseParams, PosePreset, Recipe,
    StockingSilhouette, StyleParams, StyleProfile, TextileParams, WeaveType,
};

/// Abstract parametric surface domain on a human body.
/// Stockings use a `LimbTube` (plus pelvis blend for pantyhose); future sleeves,
/// gloves, bodysuits, and garter straps plug into the same abstraction.
pub trait BodySurfaceDomain {
    /// Human-readable identifier of this domain (e.g. `"leg_tube"`).
    fn domain_id(&self) -> &'static str;

    /// Valid normalized arc-length range `[s_min, s_max]`.
    fn arc_range(&self) -> (f32, f32);
}

/// Abstract cut template mapping a high-level recipe silhouette into parameter-space
/// bounds `(s_start, s_end)` and opening flags.
pub trait GarmentCutTemplate {
    /// Normalized start coordinate along the surface domain.
    fn s_start(&self) -> f32;
    /// Normalized end coordinate along the surface domain.
    fn s_end(&self) -> f32;
    /// Whether the garment includes a top welt / cuff band.
    fn has_welt(&self) -> bool;
}
