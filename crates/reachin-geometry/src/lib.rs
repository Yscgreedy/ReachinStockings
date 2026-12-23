//! Conformal all-quad garment mesher, adaptive joint loop distributor,
//! multi-LOD generator, physical stretch attribute writer, and squish morph builder.

pub mod mesher;

pub use mesher::{
    GarmentVertex, GeneratedMesh, StockingAssetSet, generate_stocking_assets,
    generate_stocking_assets_for_body,
};
