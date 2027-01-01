//! Deterministic procedural Macro + Micro textile synthesizer & texture baker.

pub mod baker;
pub mod craft_regions;
pub mod optics;
pub mod welt;

pub use baker::{
    BakedImage, BakedOpticsV1, BakedTextureSet, MAX_OPTICS_V1_RESOLUTION, bake_textile_maps,
    bake_textile_maps_with_optics_v1, bake_textile_maps_with_stretch,
};

#[inline]
pub(crate) fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
