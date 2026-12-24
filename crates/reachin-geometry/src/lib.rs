//! Conformal all-quad garment mesher, adaptive joint loop distributor,
//! multi-LOD generator, physical stretch attribute writer, and squish morph builder.

mod conformal_cut;
pub mod contact;
pub mod mesher;
pub mod yarn;
pub mod strain;
pub mod style_topology;

pub use mesher::{
    GarmentVertex, GeneratedMesh, StockingAssetSet, generate_stocking_assets,
    generate_stocking_assets_for_body,
};
