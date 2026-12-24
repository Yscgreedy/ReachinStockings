//! Deterministic procedural Macro + Micro textile synthesizer & texture baker.

pub mod baker;

pub use baker::{BakedImage, BakedTextureSet, bake_textile_maps, bake_textile_maps_with_stretch};
