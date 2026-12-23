use std::f32::consts::{PI, TAU};

use glam::Vec3;
use reachin_core::BodySurfaceDomain;

use crate::{
    BodyProfile, LegSide, SurfaceSample,
    skeleton::{Skeleton, bones},
};

/// Procedural UE5/MetaHuman-compatible lower-body reference mannequin.
#[derive(Debug, Clone)]
pub struct ReferenceMannequin {
    skeleton: Skeleton,
}

impl Default for ReferenceMannequin {
    fn default() -> Self {
        Self::new()
    }
}

impl ReferenceMannequin {
    pub fn new() -> Self {
        Self {
            skeleton: Skeleton::ue5_lower_body_reference(),
        }
    }

    /// Evaluate the anatomical leg centerline `(x, y, z)` and cross-section radii `(rx, rz)`
    /// at normalized arc-length `s ∈ [0, 1]`.
    fn centerline_and_radii(&self, side: LegSide, s: f32) -> (Vec3, f32, f32) {
        let s = s.clamp(0.0, 1.0);
        let sx = side.sign();

        // Subtle standing stance: ankles slightly closer than hips.
        let center_x = sx * lerp(0.092, 0.102, smoothstep(0.16, 0.85, s));

        if s < 0.16 {
            // Foot region: s=0 toe tip (+Z forward) -> s=0.16 ankle pivot.
            let t = s / 0.16;
            let z = lerp(0.205, 0.0, smoothstep(0.0, 1.0, t));
            let y = lerp(0.022, 0.080, t.powf(2.0));
            let rx = lerp(0.022, 0.036, (t * PI).sin().powf(0.45).max(0.35));
            let rz = lerp(0.017, 0.042, t.powf(0.75));
            // Lift arch subtly toward heel.
            let y_arch = y + 0.012 * ((1.0 - t) * t * 4.0);
            return (Vec3::new(center_x, y_arch, z), rx, rz);
        }

        // Upright leg: s=0.16 (ankle, y=0.08) -> s=0.50 (knee, y=0.49) -> s=0.86 (upper thigh, y=0.89) -> s=1.0 (hip/waist, y=1.04).
        let u = (s - 0.16) / 0.84;
        let y = lerp(0.08, 1.04, u);

        // Natural S-curve in Z: slight backward sweep at calf, neutral at knee, gentle curve at thigh/hip.
        let calf_bump = gaussian(s, 0.34, 0.075);
        let knee_bump = gaussian(s, 0.50, 0.045);
        let thigh_curve = gaussian(s, 0.72, 0.13);
        let hip_flare = smoothstep(0.80, 1.0, s);

        let z = -0.016 * calf_bump + 0.008 * knee_bump + 0.006 * thigh_curve - 0.006 * hip_flare;

        // Lateral radius (X) and anterior-posterior radius (Z).
        let base_r = lerp(0.036, 0.088, smoothstep(0.16, 0.88, s));
        let rx = base_r + 0.020 * calf_bump + 0.005 * knee_bump + 0.013 * thigh_curve
            + 0.014 * hip_flare;
        let rz = base_r * 1.04 + 0.025 * calf_bump + 0.008 * knee_bump + 0.016 * thigh_curve
            + 0.016 * hip_flare;

        // Bring inner thigh subtly closer at upper pelvis so pantyhose feels continuous.
        let x_pull = -sx * 0.014 * smoothstep(0.86, 1.0, s);
        (Vec3::new(center_x + x_pull, y, z), rx, rz)
    }

    /// Evaluates raw surface position before squish offset.
    fn eval_pos(&self, side: LegSide, s: f32, theta: f32, squish_offset: f32) -> Vec3 {
        let s = s.clamp(0.0, 1.0);
        let (center, rx, rz) = self.centerline_and_radii(side, s);
        let sx = side.sign();

        // theta = 0 -> front (+Z), theta = ±π -> rear (-Z) so seam sits cleanly at rear.
        let sin_t = theta.sin();
        let cos_t = theta.cos();

        if s < 0.16 {
            // Closed rounded toe tip at s=0 blended into oval foot cross-section.
            let t = s / 0.16;
            let cap = (t * 4.5).clamp(0.0, 1.0).powf(0.45);
            let local_x = sin_t * rx * cap * sx;
            let local_y = cos_t * rz * cap;
            let mut p = center + Vec3::new(local_x, local_y, 0.0);
            // Flatten sole slightly so foot rests naturally near ground plane y >= 0.
            if p.y < 0.003 {
                p.y = 0.003 + (p.y - 0.003) * 0.15;
            }
            return p;
        }

        // Sculpt subtle posterior calf fullness and slight gluteal curve near waist.
        let calf_back = gaussian(s, 0.34, 0.08) * (-cos_t).max(0.0);
        let glute = smoothstep(0.76, 0.98, s) * (-cos_t).max(0.0);
        let patella = gaussian(s, 0.50, 0.036) * cos_t.max(0.0).powf(3.0);

        let r_mod = squish_offset;
        let x = (rx + r_mod) * sin_t * sx;
        let z = (rz + r_mod) * cos_t - 0.011 * calf_back - 0.022 * glute + 0.007 * patella;

        Vec3::new(center.x + x, center.y, center.z + z)
    }

    /// Compute smooth thigh-squish radial displacement right around `squish_s_end`.
    fn squish_displacement(s: f32, squish_s_end: Option<f32>, squish_strength: f32) -> f32 {
        let Some(s_end) = squish_s_end else {
            return 0.0;
        };
        if s_end >= 0.97 || squish_strength <= 0.001 {
            return 0.0;
        }
        let d = s - s_end;
        // Indent right under the elastic welt band (-0.022), slight soft skin bulge just above (+0.026).
        let indent = -0.0068 * gaussian(d, -0.012, 0.022);
        let bulge = 0.0052 * gaussian(d, 0.028, 0.026);
        (indent + bulge) * squish_strength.clamp(0.0, 1.0)
    }

    /// Compute normalized 4-bone skin weights along `s` for UE5/MetaHuman bones.
    fn skin_weights(side: LegSide, s: f32) -> ([u16; 4], [f32; 4]) {
        let (pelvis, thigh, thigh_tw, calf, calf_tw, foot, ball) = match side {
            LegSide::Left => (
                bones::PELVIS as u16,
                bones::THIGH_L as u16,
                bones::THIGH_TWIST_01_L as u16,
                bones::CALF_L as u16,
                bones::CALF_TWIST_01_L as u16,
                bones::FOOT_L as u16,
                bones::BALL_L as u16,
            ),
            LegSide::Right => (
                bones::PELVIS as u16,
                bones::THIGH_R as u16,
                bones::THIGH_TWIST_01_R as u16,
                bones::CALF_R as u16,
                bones::CALF_TWIST_01_R as u16,
                bones::FOOT_R as u16,
                bones::BALL_R as u16,
            ),
        };

        let mut pairs: Vec<(u16, f32)> = Vec::with_capacity(5);
        if s < 0.10 {
            let t = smoothstep(0.02, 0.10, s);
            pairs.push((ball, 1.0 - t));
            pairs.push((foot, t));
        } else if s < 0.24 {
            let t = smoothstep(0.10, 0.24, s);
            pairs.push((foot, 1.0 - t));
            pairs.push((calf_tw, t));
        } else if s < 0.44 {
            let t = smoothstep(0.24, 0.44, s);
            pairs.push((calf_tw, 1.0 - t));
            pairs.push((calf, t));
        } else if s < 0.56 {
            let t = smoothstep(0.44, 0.56, s);
            pairs.push((calf, 1.0 - t));
            pairs.push((thigh_tw, t));
        } else if s < 0.78 {
            let t = smoothstep(0.56, 0.78, s);
            pairs.push((thigh_tw, 1.0 - t));
            pairs.push((thigh, t));
        } else {
            let t = smoothstep(0.78, 0.96, s);
            pairs.push((thigh, 1.0 - t));
            pairs.push((pelvis, t));
        }

        let mut joints = [pelvis, thigh, calf, foot];
        let mut weights = [0.0f32; 4];
        let mut sum = 0.0f32;
        for (i, (j, w)) in pairs.into_iter().take(4).enumerate() {
            joints[i] = j;
            weights[i] = w.max(0.0);
            sum += weights[i];
        }
        if sum > 1e-6 {
            for w in &mut weights {
                *w /= sum;
            }
        } else {
            weights[0] = 1.0;
        }
        (joints, weights)
    }
}

impl BodySurfaceDomain for ReferenceMannequin {
    fn domain_id(&self) -> &'static str {
        "ue5_reference_leg_tube"
    }

    fn arc_range(&self) -> (f32, f32) {
        (0.0, 1.0)
    }
}

impl BodyProfile for ReferenceMannequin {
    fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    fn sample_leg(
        &self,
        side: LegSide,
        s: f32,
        theta: f32,
        squish_s_end: Option<f32>,
        squish_strength: f32,
    ) -> SurfaceSample {
        let s = s.clamp(0.0, 1.0);
        let squish_off = Self::squish_displacement(s, squish_s_end, squish_strength);

        let pos = self.eval_pos(side, s, theta, squish_off);

        let ds = 0.004f32;
        let dth = 0.02f32;
        let s0 = (s - ds).max(0.0);
        let s1 = (s + ds).min(1.0);
        let p_s0 = self.eval_pos(
            side,
            s0,
            theta,
            Self::squish_displacement(s0, squish_s_end, squish_strength),
        );
        let p_s1 = self.eval_pos(
            side,
            s1,
            theta,
            Self::squish_displacement(s1, squish_s_end, squish_strength),
        );
        let p_t0 = self.eval_pos(side, s, theta - dth, squish_off);
        let p_t1 = self.eval_pos(side, s, theta + dth, squish_off);

        let d_s = (p_s1 - p_s0).normalize_or_zero();
        let d_t = (p_t1 - p_t0).normalize_or_zero();

        // Ensure outward normal regardless of leg handedness.
        let mut normal = match side {
            LegSide::Left => d_t.cross(d_s),
            LegSide::Right => d_s.cross(d_t),
        }
        .normalize_or_zero();
        let (center, rx, rz) = self.centerline_and_radii(side, s);
        let radial = (pos - center).normalize_or_zero();
        if normal.dot(radial) < 0.0 {
            normal = -normal;
        }
        if normal.length_squared() < 0.25 {
            normal = if radial.length_squared() > 0.25 {
                radial
            } else {
                Vec3::Z
            };
        }

        let tangent = (d_t - normal * d_t.dot(normal))
            .normalize_or_zero();
        let tangent = if tangent.length_squared() > 0.25 {
            tangent
        } else {
            Vec3::X
        };

        // Ramanujan ellipse circumference approximation.
        let a = rx.max(0.015);
        let b = rz.max(0.015);
        let h = ((a - b) * (a - b)) / ((a + b) * (a + b));
        let circumference = PI * (a + b) * (1.0 + (3.0 * h) / (10.0 + (4.0 - 3.0 * h).sqrt()));

        // Rest circumference of unstretched stocking tube tapers gently (much narrower than upper thigh!).
        let rest_circumference = lerp(0.19, 0.295, s.powf(0.85));
        let curvature_factor = 1.0 + 0.14 * theta.cos().max(0.0) * gaussian(s, 0.50, 0.055)
            + 0.08 * (-theta.cos()).max(0.0) * gaussian(s, 0.34, 0.08);
        let stretch = ((circumference / rest_circumference) * curvature_factor).clamp(0.95, 2.4);

        let (joints, weights) = Self::skin_weights(side, s);

        SurfaceSample {
            position: pos,
            normal,
            tangent,
            circumference,
            rest_circumference,
            stretch,
            joints,
            weights,
        }
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn gaussian(x: f32, mu: f32, sigma: f32) -> f32 {
    let z = (x - mu) / sigma;
    (-0.5 * z * z).exp()
}

/// Convenience helper mapping `[0, 1]` UV `u` to `theta ∈ [-π, π]` (with `u = 0.5` at rear seam).
pub fn u_to_theta(u: f32) -> f32 {
    // u=0 -> theta=0 (front), u=0.5 -> theta=π (rear seam), u=1 -> theta=2π (front)
    u * TAU
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_are_normalized_and_thigh_stretches_more_than_ankle() {
        let m = ReferenceMannequin::new();
        for s in [0.02, 0.16, 0.34, 0.50, 0.72, 0.92] {
            let sample = m.sample_leg(LegSide::Left, s, 0.0, Some(0.78), 0.4);
            let sum: f32 = sample.weights.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "weights must sum to 1 at s={s}");
            assert!(sample.position.is_finite());
            assert!(sample.normal.is_finite());
            assert!((sample.normal.length() - 1.0).abs() < 1e-3);
        }

        let ankle = m.sample_leg(LegSide::Left, 0.18, 0.0, None, 0.0);
        let thigh = m.sample_leg(LegSide::Left, 0.75, 0.0, None, 0.0);
        assert!(
            thigh.stretch > ankle.stretch,
            "thigh stretch ({}) should exceed ankle stretch ({})",
            thigh.stretch,
            ankle.stretch
        );
    }
}
