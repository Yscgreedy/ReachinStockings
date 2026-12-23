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

    /// Evaluate the anatomical leg centerline `(x, y, z)`, cross-section radii `(rx, rz)`,
    /// and pitch angle `alpha` (`0` = horizontal foot tube along -Z, `π/2` = vertical leg tube along +Y)
    /// at normalized arc-length `s ∈ [0, 1]`.
    fn centerline_radii_alpha(&self, side: LegSide, s: f32) -> (Vec3, f32, f32, f32) {
        let s = s.clamp(0.0, 1.0);
        let sx = side.sign();

        // Smooth stance: ankles slightly closer than thighs/hips.
        let stance_x = sx * lerp(0.090, 0.096, smoothstep(0.18, 0.78, s));

        // Frame pitch angle rotates smoothly around the ankle/heel bend (no 90° snap).
        let alpha = smoothstep(0.105, 0.215, s) * (PI * 0.5);

        // Foot portion blends smoothly into upright leg around s = 0.14..0.22.
        let foot_t = (s / 0.16).clamp(0.0, 1.0);
        let foot_z = lerp(0.205, -0.012, foot_t) - 0.022 * gaussian(s, 0.145, 0.032);
        let foot_y = lerp(0.019, 0.088, smoothstep(0.0, 1.0, foot_t))
            + 0.008 * gaussian(s, 0.095, 0.038);

        let u = ((s - 0.16) / 0.84).clamp(0.0, 1.0);
        let leg_y = lerp(0.088, 1.04, u);

        // Natural S-curve in Z: gentle Achilles hollow, posterior calf curve,
        // neutral knee, soft quadriceps curve, subtle pelvis tilt.
        let calf_bump = gaussian(s, 0.35, 0.078);
        let knee_bump = gaussian(s, 0.50, 0.045);
        let thigh_curve = gaussian(s, 0.72, 0.13);
        let hip_flare = smoothstep(0.80, 1.0, s);

        let leg_z = -0.016 * calf_bump + 0.008 * knee_bump + 0.007 * thigh_curve - 0.008 * hip_flare;

        let blend_upright = smoothstep(0.11, 0.21, s);
        let y = lerp(foot_y, leg_y, blend_upright);
        let z = lerp(foot_z, leg_z, blend_upright);

        // Foot radii: sculpted rounded toe dome -> wide ball of foot -> slim midfoot -> heel/instep.
        let toe_dome = (s / 0.055).clamp(0.0, 1.0);
        let toe_profile = (1.0 - (1.0 - toe_dome).powi(2)).sqrt();
        let ball_flare = gaussian(s, 0.062, 0.036);
        let midfoot_pinch = gaussian(s, 0.105, 0.025);
        let ankle_pinch = gaussian(s, 0.20, 0.040);

        let foot_rx = (0.030 + 0.013 * ball_flare - 0.005 * midfoot_pinch) * toe_profile;
        let foot_rz = (0.024 + 0.011 * smoothstep(0.03, 0.15, s) + 0.006 * ball_flare) * toe_profile;

        // Upright leg radii: slim ankle -> sculpted calf apex -> tapered knee -> plush thigh -> hip/waist.
        let base_r = lerp(0.034, 0.088, smoothstep(0.18, 0.86, s));
        let leg_rx = base_r - 0.004 * ankle_pinch
            + 0.019 * calf_bump
            + 0.004 * knee_bump
            + 0.014 * thigh_curve
            + 0.016 * hip_flare;
        let leg_rz = base_r * 1.04 - 0.002 * ankle_pinch
            + 0.025 * calf_bump
            + 0.008 * knee_bump
            + 0.018 * thigh_curve
            + 0.018 * hip_flare;

        let rx = lerp(foot_rx, leg_rx, blend_upright);
        let rz = lerp(foot_rz, leg_rz, blend_upright);

        (Vec3::new(stance_x, y, z), rx, rz, alpha)
    }

    /// Evaluates raw surface position before squish offset.
    fn eval_pos(&self, side: LegSide, s: f32, theta: f32, squish_offset: f32) -> Vec3 {
        let s = s.clamp(0.0, 1.0);
        let (center, rx, rz, alpha) = self.centerline_radii_alpha(side, s);
        let sx = side.sign();

        // theta = 0 -> front/dorsum, theta = ±π -> rear seam/sole.
        let sin_t = theta.sin();
        let cos_t = theta.cos();

        // Subtle anatomical cross-section sculpting:
        // - Foot ball asymmetry (slight medial fullness)
        // - Heel calcaneus curve at back of ankle
        // - Calf gastrocnemius fullness posteriorly
        // - Knee patella plateau anteriorly + gentle popliteal hollow behind
        // - Gluteal curve near hip/waist
        let foot_zone = 1.0 - smoothstep(0.12, 0.22, s);
        let heel_back = gaussian(s, 0.145, 0.032) * (-cos_t).max(0.0);
        let calf_back = gaussian(s, 0.35, 0.082) * (-cos_t).max(0.0);
        let achilles_taper = gaussian(s, 0.21, 0.042) * (-cos_t).max(0.0);
        let patella = gaussian(s, 0.50, 0.036) * cos_t.max(0.0).powf(2.5);
        let popliteal = gaussian(s, 0.50, 0.038) * (-cos_t).max(0.0).powf(2.0);
        let glute = smoothstep(0.75, 0.96, s) * (1.0 - 0.35 * smoothstep(0.95, 1.0, s)) * (-cos_t).max(0.0);
        let thigh_front = gaussian(s, 0.70, 0.12) * cos_t.max(0.0);

        // Smooth inner-thigh medial flattening so legs don't intersect harshly below crotch.
        let medial = (-sin_t).max(0.0);
        let crotch_clearance = smoothstep(0.68, 0.84, s) * (1.0 - smoothstep(0.84, 0.90, s)) * medial;

        let local_rx = (rx + squish_offset * (1.0 - foot_zone * 0.75)).max(0.0);
        let local_rz = (rz + squish_offset * (1.0 - foot_zone * 0.75)).max(0.0);

        let toe_pinch_fade = smoothstep(0.0, 0.055, s);
        let local_x = local_rx * sin_t - 0.008 * crotch_clearance + 0.004 * foot_zone * toe_pinch_fade * sin_t;
        let local_f = local_rz * cos_t
            - 0.014 * heel_back
            - 0.012 * calf_back
            + 0.004 * achilles_taper
            + 0.008 * patella
            - 0.006 * popliteal
            - 0.028 * glute
            + 0.007 * thigh_front;

        // Apply twist-free Bishop frame pitch rotation around X:
        // alpha=0 (foot): fwd=(0,1,0), side=(sx,0,0)
        // alpha=π/2 (leg): fwd=(0,0,1), side=(sx,0,0)
        let fwd = Vec3::new(0.0, alpha.cos(), alpha.sin());
        let side_dir = Vec3::new(sx, 0.0, 0.0);
        let mut p = center + side_dir * local_x + fwd * local_f;

        // Flatten sole smoothly near y = 0.002 so the foot rests naturally on the studio floor.
        if s < 0.19 {
            let sole_blend = 1.0 - smoothstep(0.12, 0.19, s);
            if p.y < 0.004 {
                let target_y = 0.002 + (p.y - 0.002) * 0.10;
                p.y = lerp(p.y, target_y.max(0.001), sole_blend);
            }
            // Subtle toe-box rounding in Z at s -> 0 so closed toe forms a soft dome
            // that converges to a single exact apex at s = 0.
            if s < 0.045 {
                let tip_t = (s / 0.045).clamp(0.0, 1.0);
                let dome = 1.0 - tip_t * tip_t;
                p.z += 0.014 * dome * (1.0 - cos_t * cos_t * 0.20 * tip_t);
            }
        }

        // Seamless pelvis / waist blend for upper hip & pantyhose continuity (s > 0.80).
        // Each leg half-shell smoothly bridges its medial side (`sin_t <= 0`) to the midline x = 0
        // and its lateral side (`sin_t >= 0`) to a single cohesive hip/waist ellipse.
        if s > 0.80 {
            let pelvis_blend = smoothstep(0.80, 0.90, s);
            let waist_t = smoothstep(0.88, 1.0, s);

            // Unified lower-torso ellipse half-width (X) and half-depth (Z).
            let hip_rx = lerp(0.172, 0.136, waist_t);
            let hip_front_z = lerp(0.102, 0.090, waist_t);
            let hip_back_z = lerp(0.136, 0.104, waist_t);
            let hip_center_z = lerp(-0.004, -0.008, waist_t);

            // Map each leg's full circle theta in [0, 2π] onto the half-ellipse of its side:
            // sin_t >= 0 (outer/lateral) covers x in [0, ±hip_rx]
            // sin_t < 0 (inner/medial) collapses cleanly onto the midline x = 0!
            let pelvis_x = if sin_t >= 0.0 {
                // Smooth lateral arc from midline (front/back) to outer hip peak.
                sx * hip_rx * sin_t.powf(0.88)
            } else {
                0.0
            };

            let z_radius = if cos_t >= 0.0 { hip_front_z } else { hip_back_z };
            let pelvis_z = if sin_t >= 0.0 {
                hip_center_z + z_radius * cos_t
            } else {
                // Smooth midline anterior/posterior seam matching cos_t sign so left and right
                // meet flush along x = 0 with zero gap!
                let midline_z = hip_center_z + z_radius * cos_t.signum() * cos_t.abs().powf(0.72);
                // Keep subtle gluteal cleft indentation posteriorly below waist.
                let cleft = (1.0 - waist_t) * (-cos_t).max(0.0) * 0.012;
                midline_z + cleft
            };

            // Add subtle vertical rise toward waist so upper rim sits level across pelvis.
            let target = Vec3::new(pelvis_x, center.y, pelvis_z);
            p = p.lerp(target, pelvis_blend);
        }

        p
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
        // Indent right under the elastic welt band (-0.012), soft skin bulge just above (+0.028).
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
            let t = smoothstep(0.78, 0.94, s);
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
        let (center, rx, rz, _) = self.centerline_radii_alpha(side, s);

        let radial = if s > 0.85 {
            // In pelvis region, outward radial is measured from the torso center x = 0.
            let torso_center = Vec3::new(0.0, center.y, -0.005);
            (pos - torso_center).normalize_or_zero()
        } else {
            (pos - center).normalize_or_zero()
        };

        if normal.dot(radial) < 0.0 {
            normal = -normal;
        }
        if s < 0.005 {
            // Toe apex points cleanly forward (+Z).
            normal = Vec3::Z;
        } else if normal.length_squared() < 0.25 {
            normal = if radial.length_squared() > 0.25 {
                radial
            } else {
                Vec3::Z
            };
        }

        // Smooth pelvis midline normal so left and right halves shade as one continuous surface.
        if s > 0.86 && theta.sin().abs() < 0.12 {
            let seam_fade = (1.0 - theta.sin().abs() / 0.12) * smoothstep(0.86, 0.92, s);
            let target_n = Vec3::new(0.0, normal.y, theta.cos().signum()).normalize_or(Vec3::Z);
            normal = normal.lerp(target_n, seam_fade * 0.85).normalize_or(Vec3::Z);
        }

        let tangent = (d_t - normal * d_t.dot(normal)).normalize_or_zero();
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

        // Rest circumference of unstretched stocking tube tapers gently (much narrower than upper thigh).
        let rest_circumference = lerp(0.19, 0.295, s.powf(0.85));
        let curvature_factor = 1.0
            + 0.14 * theta.cos().max(0.0) * gaussian(s, 0.50, 0.055)
            + 0.08 * (-theta.cos()).max(0.0) * gaussian(s, 0.35, 0.08);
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

/// Convenience helper mapping `[0, 1]` UV `u` to `theta ∈ [0, 2π]` (with `u = 0.5` at rear seam).
pub fn u_to_theta(u: f32) -> f32 {
    u * TAU
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_are_normalized_and_thigh_stretches_more_than_ankle() {
        let m = ReferenceMannequin::new();
        for s in [0.0, 0.02, 0.16, 0.34, 0.50, 0.72, 0.92, 1.0] {
            let sample = m.sample_leg(LegSide::Left, s, 0.0, Some(0.78), 0.4);
            let sum: f32 = sample.weights.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "weights must sum to 1 at s={s}");
            assert!(sample.position.is_finite());
            assert!(sample.normal.is_finite());
            assert!((sample.normal.length() - 1.0).abs() < 1e-3);
        }

        let ankle = m.sample_leg(LegSide::Left, 0.19, 0.0, None, 0.0);
        let thigh = m.sample_leg(LegSide::Left, 0.75, 0.0, None, 0.0);
        assert!(
            thigh.stretch > ankle.stretch,
            "thigh stretch ({}) should exceed ankle stretch ({})",
            thigh.stretch,
            ankle.stretch
        );
    }

    #[test]
    fn closed_toe_collapses_to_single_point_without_pinhole() {
        let m = ReferenceMannequin::new();
        let ref_pos = m.sample_leg(LegSide::Left, 0.0, 0.0, None, 0.0).position;
        for i in 1..8 {
            let theta = i as f32 * (TAU / 8.0);
            let sample = m.sample_leg(LegSide::Left, 0.0, theta, None, 0.0);
            assert!(
                sample.position.distance(ref_pos) < 1e-4,
                "closed toe vertices at s=0 must converge to apex (dist={})",
                sample.position.distance(ref_pos)
            );
            assert!(sample.normal.z > 0.9, "toe apex normal should point forward");
        }
    }

    #[test]
    fn pantyhose_pelvis_left_and_right_meet_flush_at_midline() {
        let m = ReferenceMannequin::new();
        for s in [0.91, 0.96, 1.0] {
            for theta in [0.0, PI] {
                let l = m.sample_leg(LegSide::Left, s, theta, None, 0.0);
                let r = m.sample_leg(LegSide::Right, s, theta, None, 0.0);
                assert!(
                    l.position.distance(r.position) < 1e-4,
                    "pelvis midline gap at s={s}, theta={theta}: L={:?}, R={:?}",
                    l.position,
                    r.position
                );
            }
        }
    }

    #[test]
    fn ankle_transition_is_continuous_without_step_pinch() {
        let m = ReferenceMannequin::new();
        let prev = m.sample_leg(LegSide::Left, 0.155, 0.0, None, 0.0);
        let next = m.sample_leg(LegSide::Left, 0.165, 0.0, None, 0.0);
        assert!(
            prev.position.distance(next.position) < 0.025,
            "ankle transition discontinuity: dist={}",
            prev.position.distance(next.position)
        );
    }
}
