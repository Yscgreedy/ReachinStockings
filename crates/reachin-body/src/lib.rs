//! UE5 / MetaHuman-compatible body profile & anatomical `(s, theta)` manifold.
//!
//! No copyrighted Epic MetaHuman mesh assets are bundled in this crate.
//! Instead, we ship a clean procedural UE5-compatible reference mannequin
//! sharing the canonical bone naming & hierarchy (`root`, `pelvis`, `thigh_l/r`,
//! `thigh_twist_01_l/r`, `calf_l/r`, `calf_twist_01_l/r`, `foot_l/r`, `ball_l/r`).

mod alignment;
pub mod mannequin;
pub mod metahuman;
pub mod pose;
pub mod skeleton;
mod source;

pub use alignment::{BodyAlignment, BodyNormalization, BodyPositionSpace, BodyScenePlacement};
pub use mannequin::ReferenceMannequin;
pub use metahuman::{BodyLandmarks, ImportedBodyMesh};
pub use pose::{MAX_JOINTS, SkinPalette, evaluate_pose, evaluate_pose_blended};
pub use skeleton::{Joint, Skeleton};
pub use source::{BodySource, SharedBodyProfile};

use glam::Vec3;
use reachin_core::BodySurfaceDomain;

/// Which leg side of the bilateral manifold to sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegSide {
    Left,
    Right,
}

impl LegSide {
    /// X sign convention in right-handed Y-up space (+X is character's left).
    pub fn sign(self) -> f32 {
        match self {
            LegSide::Left => 1.0,
            LegSide::Right => -1.0,
        }
    }
}

/// Sampled point on the anatomical body surface manifold `(s, theta)`.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceSample {
    pub position: Vec3,
    pub normal: Vec3,
    pub tangent: Vec3,
    pub circumference: f32,
    pub rest_circumference: f32,
    /// Local physical stretch ratio `lambda = C_body / C_rest * curvature_factor`.
    pub stretch: f32,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Trait implemented by both the built-in procedural reference mannequin and
/// future local MetaHuman FBX/GLB importers.
pub trait BodyProfile: BodySurfaceDomain {
    fn skeleton(&self) -> &Skeleton;

    /// Applied position normalization and optional placement of an imported body file.
    fn source_alignment(&self) -> Option<&BodyAlignment> {
        None
    }

    /// Sample the leg surface at normalized arc-length `s ∈ [0, 1]`
    /// (toe tip → foot → ankle → calf → knee → thigh → hip/waist)
    /// and circumferential angle `theta ∈ [-π, π]` (`theta = π` at rear seam).
    fn sample_leg(
        &self,
        side: LegSide,
        s: f32,
        theta: f32,
        squish_s_end: Option<f32>,
        squish_strength: f32,
    ) -> SurfaceSample;

    /// Optional high-resolution body preview mesh override `(positions, normals, indices, joints, weights)`.
    /// Used by imported external body meshes (e.g. MetaHuman / Blender `.obj` or `.glb`) so the
    /// viewport renders the original mesh instead of resampling it into a procedural tube.
    #[allow(clippy::type_complexity)]
    fn preview_mesh_override(
        &self,
    ) -> Option<(Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>)> {
        None
    }

    /// Optional thigh-squish-aware preview mesh override for high-res imported mannequins.
    #[allow(clippy::type_complexity)]
    fn preview_mesh_override_with_squish(
        &self,
        _squish_s_end: Option<f32>,
        _squish_strength: f32,
    ) -> Option<(Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>)> {
        self.preview_mesh_override()
    }
}
