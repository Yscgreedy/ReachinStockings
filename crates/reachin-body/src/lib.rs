//! UE5 / MetaHuman-compatible body profile & anatomical `(s, theta)` manifold.
//!
//! No copyrighted Epic MetaHuman mesh assets are bundled in this crate.
//! Instead, we ship three CC0 1.0 female lower-body mannequins derived from
//! MakeHuman / MPFB2, sharing the canonical bone naming & hierarchy (`root`,
//! `pelvis`, `thigh_l/r`, `thigh_twist_01_l/r`, `calf_l/r`, `calf_twist_01_l/r`,
//! `foot_l/r`, `ball_l/r`).

mod alignment;
pub mod host_rig;
pub mod metahuman;
pub mod pose;
pub mod semantic;
pub mod skeleton;
mod source;

pub use alignment::{BodyAlignment, BodyNormalization, BodyPositionSpace, BodyScenePlacement};
pub use metahuman::{BodyLandmarks, ImportedBodyMesh};
pub use pose::{MAX_JOINTS, SkinPalette, evaluate_pose, evaluate_pose_blended};
pub use skeleton::{Joint, Skeleton};
pub use source::{BodySource, SharedBodyProfile};

use glam::Vec3;
use reachin_core::BodySurfaceDomain;

/// Which leg side of the bilateral manifold to sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

/// Compression band descriptor for multi-band thigh/leg squish deformation
/// (stocking welt plus any tight leg straps).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SquishBand {
    /// Target leg side (`None` applies bilaterally to both legs).
    pub side: Option<LegSide>,
    /// Normalized arc-length center `s ∈ [0, 1]`.
    pub s: f32,
    /// Normalized half-width of the indentation lobe.
    pub width: f32,
    /// Compression strength in `[0, 1]`.
    pub strength: f32,
}

impl SquishBand {
    pub fn matches(self, side: LegSide) -> bool {
        self.side.is_none_or(|s| s == side)
    }

    /// Evaluate radial surface displacement (negative = indent, positive = bulge) at `s`.
    pub fn displacement_at(self, s: f32) -> f32 {
        let strength = self.strength.clamp(0.0, 1.0);
        if strength <= 0.001 {
            return 0.0;
        }
        let w = self.width.max(0.008);
        let d = s - self.s;
        let indent = -0.0068 * (-0.5 * ((d + w * 0.55) / w).powi(2)).exp();
        let bulge = 0.0052 * (-0.5 * ((d - w * 1.25) / (w * 1.18)).powi(2)).exp();
        (indent + bulge) * strength
    }

    /// Sum radial displacements across all bands matching `side`, clamped to safe bounds.
    pub fn total_displacement(bands: &[SquishBand], side: LegSide, s: f32) -> f32 {
        let sum: f32 = bands
            .iter()
            .filter(|b| b.matches(side))
            .map(|b| b.displacement_at(s))
            .sum();
        sum.clamp(-0.011, 0.008)
    }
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

    /// Sample a unified 360-degree waist/pelvis ring at height `s ∈ [0.75, 1.0]`
    /// and circumferential angle `theta ∈ [-π, π]` (`0` = front `+Z`, `+π/2` = left `+X`,
    /// `±π` = back `-Z`). Used by waist belts, garter belts, and global waist chains.
    fn sample_waist(&self, s: f32, theta: f32) -> SurfaceSample {
        let s = s.clamp(0.75, 1.0);
        let left = self.sample_leg(LegSide::Left, s, theta.abs(), None, 0.0);
        if theta >= 0.0 {
            left
        } else {
            self.sample_leg(LegSide::Right, s, (-theta).abs(), None, 0.0)
        }
    }

    /// Multi-band variant of [`Self::sample_leg`] aggregating squish indentation
    /// from the stocking welt and any tight leg straps.
    fn sample_leg_with_squish_bands(
        &self,
        side: LegSide,
        s: f32,
        theta: f32,
        bands: &[SquishBand],
    ) -> SurfaceSample {
        let mut base = self.sample_leg(side, s, theta, None, 0.0);
        let disp = SquishBand::total_displacement(bands, side, s);
        if disp.abs() > 1e-6 {
            base.position += base.normal * disp;
        }
        base
    }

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

    /// Optional multi-band squish preview mesh override for high-res imported mannequins.
    #[allow(clippy::type_complexity)]
    fn preview_mesh_override_with_squish_bands(
        &self,
        bands: &[SquishBand],
    ) -> Option<(Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>)> {
        let primary = bands
            .iter()
            .max_by(|a, b| a.strength.partial_cmp(&b.strength).unwrap_or(std::cmp::Ordering::Equal));
        self.preview_mesh_override_with_squish(
            primary.map(|b| b.s),
            primary.map_or(0.0, |b| b.strength),
        )
    }
}
