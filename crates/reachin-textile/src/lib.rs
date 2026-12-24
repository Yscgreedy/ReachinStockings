//! Deterministic procedural Macro + Micro textile synthesizer & texture baker.

pub mod baker;

pub use baker::{
    BakedImage, BakedOpticsV1, BakedTextureSet, MAX_OPTICS_V1_RESOLUTION, bake_textile_maps,
    bake_textile_maps_with_optics_v1, bake_textile_maps_with_stretch,
};
