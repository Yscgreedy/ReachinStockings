//! Conformal all-quad garment mesher, adaptive joint loop distributor,
//! multi-LOD generator, physical stretch attribute writer, and squish morph builder.
//!
//! Coordinate contract: canonical right-handed Y-up meters (+X left, +Z forward).
//! Ownership boundary: owns mesh generation, contact/rig transfer, and LOD topology;
//! depends on domain IR/body geometry without file export, FFI, or UI coupling.

pub mod accessories;
pub mod adaptive_subdivision;
pub mod attribute_consistency;
pub mod compression_coupon;
mod conformal_clearance;
mod conformal_cut;
mod toe_box;
pub mod toe_closure;
pub mod toe_contact;
pub mod toe_contact_audit;
pub mod contact;
pub mod continuous_contact;
pub mod dynamics;
pub mod external_contact;
pub mod foot_frame;
pub mod foot_subregions;
pub mod material_field;
pub mod quad_control;
mod mesh_types;
pub mod mesher;
pub mod periodic_wrinkle;
pub mod reference_shell;
pub mod render_binding;
pub mod render_subdivision;
pub mod rig_transfer;
mod skin_palette;
pub mod yarn;
pub mod strain;
pub mod stitch_tracking;
pub mod style_topology;

pub use accessories::{
    AccessoryLod, AccessoryPartMesh, collect_squish_bands, generate_accessories_for_body,
};
pub use mesh_types::{
    FaceRetention, GarmentVertex, GeneratedMesh, LodSimplificationMap, LodVertexDestination,
    RetainedLodReference, SingleLegSource, SourceFaceReference,
};
pub use mesher::{
    AssetProvenance, StockingAssetSet, generate_single_leg_assets,
    generate_single_leg_assets_with_reference,
    generate_single_leg_assets_with_retained_reference, generate_stocking_assets,
    generate_stocking_assets_for_body, generate_stocking_assets_with_provenance,
    generate_stocking_assets_with_toe_closure_diagnostic,
};
pub mod envelope;
pub mod static_layers;
pub mod wardrobe_cache;
