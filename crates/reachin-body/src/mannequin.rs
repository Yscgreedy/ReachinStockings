use std::f32::consts::{PI, TAU};

use glam::Vec3;
use reachin_core::BodySurfaceDomain;

use crate::{
    BodyProfile, LegSide, SquishBand, SurfaceSample,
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

        // Smooth C² stance: ankles gracefully narrow, thighs sweep softly outward into hips.
        let stance_x = sx * lerp(0.082, 0.094, smootherstep(0.18, 0.80, s));

        // Frame pitch angle rotates smoothly across the entire ankle/heel sweep (C² quintic).
        let alpha = smootherstep(0.095, 0.245, s) * (PI * 0.5);

        // Single continuous C² centerline from rounded toe box (s=0) -> arch -> heel -> leg (s=1).
        let toe_t = (s / 0.06).clamp(0.0, 1.0);
        let toe_phi = toe_t * (PI * 0.5);
        let toe_z_drop = 0.036 * (1.0 - toe_phi.cos());

        let arch_to_ankle_t = smootherstep(0.04, 0.23, s);
        let heel_sweep = -0.025 * gaussian(s, 0.155, 0.042);
        let foot_z = 0.214 - toe_z_drop - 0.190 * arch_to_ankle_t + heel_sweep;

        // Smooth leg height curve starting gently from ball/sole height into hip/waist.
        let upright_t = smootherstep(0.08, 0.24, s);
        let foot_y = 0.019 + 0.013 * smootherstep(0.02, 0.12, s) + 0.009 * gaussian(s, 0.115, 0.040);
        let leg_y = 0.094 + 0.956 * ((s - 0.16).max(0.0) / 0.84).powf(0.985);
        let leg_y_smooth = lerp(0.019, leg_y, smootherstep(0.10, 0.26, s));

        // Natural anatomical S-curve in Z:
        // slender Achilles hollow -> sculpted posterior calf -> delicate knee -> soft quad -> glutes/waist.
        let achilles_hollow = gaussian(s, 0.212, 0.035);
        let calf_bump = gaussian(s, 0.352, 0.078);
        let knee_bump = gaussian(s, 0.505, 0.046);
        let thigh_curve = gaussian(s, 0.715, 0.125);
        let hip_flare = smootherstep(0.79, 1.0, s);

        let leg_z = 0.007 * achilles_hollow
            - 0.016 * calf_bump
            + 0.009 * knee_bump
            + 0.008 * thigh_curve
            - 0.008 * hip_flare;

        let y = lerp(foot_y, leg_y_smooth, upright_t);
        let z = lerp(foot_z, leg_z, smootherstep(0.14, 0.28, s));

        // Sculpted anatomical foot cross-section:
        // rounded toe box -> wider metatarsal ball -> sculpted slim arch -> ankle pinch.
        let toe_ell = toe_phi.sin().powf(0.78);
        let ball_flare = gaussian(s, 0.068, 0.036);
        let midfoot_arch = gaussian(s, 0.118, 0.028);
        let instep_rise = gaussian(s, 0.128, 0.042);
        let ankle_pinch = gaussian(s, 0.212, 0.040);

        let foot_rx = (0.032 + 0.0155 * ball_flare - 0.0065 * midfoot_arch) * toe_ell;
        let foot_rz = (0.016 + 0.012 * smootherstep(0.03, 0.17, s) + 0.008 * instep_rise) * toe_ell;

        // Graceful 3A mannequin leg radii:
        // slim ankle -> sculpted gastrocnemius calf -> delicate knee -> plush tapered thigh -> hip.
        let base_r = lerp(0.0315, 0.085, smootherstep(0.18, 0.86, s));
        let leg_rx = base_r - 0.0032 * ankle_pinch
            + 0.0200 * calf_bump
            + 0.0028 * knee_bump
            + 0.0150 * thigh_curve
            + 0.015 * hip_flare;
        let leg_rz = base_r * 1.04 - 0.0018 * ankle_pinch
            + 0.0255 * calf_bump
            + 0.0070 * knee_bump
            + 0.0185 * thigh_curve
            + 0.018 * hip_flare;

        let blend_r = smootherstep(0.115, 0.245, s);
        let rx = lerp(foot_rx, leg_rx, blend_r);
        let rz = lerp(foot_rz, leg_rz, blend_r);

        (Vec3::new(stance_x, y, z), rx, rz, alpha)
    }

    /// Evaluates raw surface position before squish offset.
    fn eval_pos(&self, side: LegSide, s: f32, theta: f32, squish_offset: f32) -> Vec3 {
        let s = s.clamp(0.0, 1.0);
        let (center, rx, rz, alpha) = self.centerline_radii_alpha(side, s);
        let sx = side.sign();

        // theta = 0 -> front/dorsum, theta = ±π -> rear seam/sole.
        // sin_t > 0 is lateral (outer side), sin_t < 0 is medial (inner side toward x=0).
        let sin_t = theta.sin();
        let cos_t = theta.cos();
        let front = cos_t.max(0.0);
        let back = (-cos_t).max(0.0);
        let medial = (-sin_t).max(0.0);
        let lateral = sin_t.max(0.0);

        let foot_zone = 1.0 - smootherstep(0.115, 0.235, s);
        let toe_box_fade = smootherstep(0.0, 0.050, s);

        // --- Asymmetric Anatomical Foot Sculpting ---
        // Big-toe medial fullness vs gently tapered outer toes (NOT a symmetric pointed cone!)
        let forefoot_zone = foot_zone * toe_box_fade * (1.0 - smootherstep(0.09, 0.16, s));
        let big_toe_fullness = forefoot_zone * gaussian(s, 0.042, 0.032) * medial.powf(1.2) * front.powf(0.5);
        let outer_toe_taper = forefoot_zone * gaussian(s, 0.032, 0.028) * lateral.powf(1.1);
        let dorsal_instep = foot_zone * toe_box_fade * gaussian(s, 0.132, 0.040) * front.powf(1.5);
        let toe_top_flatten = foot_zone * toe_box_fade * gaussian(s, 0.045, 0.030) * front.powf(1.8);
        let arch_lift = gaussian(s, 0.106, 0.028) * back.powf(1.1) * medial.powf(1.1) * foot_zone * toe_box_fade;

        // --- Heel Pad, Achilles Tendon & Ankle Malleoli ---
        let heel_pad = toe_box_fade * gaussian(s, 0.155, 0.034) * back.powf(1.35);
        let achilles_tendon = gaussian(s, 0.214, 0.038) * back.powf(2.2);
        let achilles_hollow_med = gaussian(s, 0.210, 0.030) * back.powf(1.1) * medial.powf(1.4);
        let achilles_hollow_lat = gaussian(s, 0.210, 0.030) * back.powf(1.1) * lateral.powf(1.4);
        // Medial ankle bone (inner malleolus) sits slightly higher than lateral malleolus.
        let malleolus_medial = gaussian(s, 0.224, 0.019) * medial.powf(2.2) * (1.0 - 0.5 * back);
        let malleolus_lateral = gaussian(s, 0.208, 0.019) * lateral.powf(2.2) * (1.0 - 0.5 * back);

        // --- Asymmetric Sculpted Calf & Sleek Shin ---
        // Inner gastrocnemius head is slightly lower & fuller; outer head slightly higher & rounded.
        let calf_medial = gaussian(s, 0.335, 0.070) * back.powf(0.85) * medial;
        let calf_lateral = gaussian(s, 0.372, 0.074) * back.powf(0.85) * lateral;
        let calf_back = gaussian(s, 0.355, 0.082) * back.powf(1.2);
        // Subtle anterior tibial ridge slightly medial of center.
        let shin_ridge = gaussian(s, 0.350, 0.095) * (cos_t * 0.96 - sin_t * 0.28).max(0.0).powf(3.0);

        // --- Sculpted Knee ---
        let patella = gaussian(s, 0.505, 0.030) * front.powf(2.8);
        let vastus_medialis = gaussian(s, 0.560, 0.048) * medial.powf(1.4) * front.powf(0.9);
        let popliteal = gaussian(s, 0.505, 0.036) * back.powf(2.0);

        // --- Thigh & Hip ---
        let thigh_front = gaussian(s, 0.700, 0.125) * front.powf(1.1);
        let trochanter_hip = gaussian(s, 0.840, 0.080) * lateral.powf(1.2);
        let glute = smootherstep(0.75, 0.94, s) * (1.0 - 0.42 * smootherstep(0.94, 1.0, s)) * back;

        // Smooth inner-thigh medial clearance below crotch.
        let crotch_clearance =
            smootherstep(0.66, 0.80, s) * (1.0 - smootherstep(0.80, 0.90, s)) * medial;

        let squish_mask = 1.0 - foot_zone * 0.80;
        let local_rx = (rx + squish_offset * squish_mask).max(0.0);
        let local_rz = (rz + squish_offset * squish_mask).max(0.0);

        let local_x = local_rx * sin_t
            - 0.005 * crotch_clearance
            - 0.0055 * calf_medial
            + 0.0045 * calf_lateral
            - 0.0042 * malleolus_medial
            + 0.0042 * malleolus_lateral
            - 0.0048 * vastus_medialis
            + 0.0075 * trochanter_hip
            - 0.0065 * big_toe_fullness
            - 0.0085 * outer_toe_taper
            + 0.0038 * achilles_hollow_med
            - 0.0038 * achilles_hollow_lat
            + 0.003 * foot_zone * toe_box_fade * (sin_t - 0.35 * medial);

        let local_f = local_rz * cos_t
            - 0.016 * heel_pad
            + 0.0055 * achilles_tendon
            - 0.0035 * (achilles_hollow_med + achilles_hollow_lat)
            - 0.013 * calf_back
            - 0.0045 * calf_medial
            - 0.0035 * calf_lateral
            + 0.0038 * shin_ridge
            + 0.008 * patella
            - 0.0075 * popliteal
            + 0.0075 * thigh_front
            - 0.028 * glute
            + 0.0075 * dorsal_instep
            - 0.0045 * toe_top_flatten
            + 0.0055 * arch_lift;

        // Twist-free pitch frame rotating smoothly around X:
        // alpha=0 (foot): fwd=(0,1,0), side=(sx,0,0)
        // alpha=π/2 (leg): fwd=(0,0,1), side=(sx,0,0)
        let fwd = Vec3::new(0.0, alpha.cos(), alpha.sin());
        let side_dir = Vec3::new(sx, 0.0, 0.0);
        let mut p = center + side_dir * local_x + fwd * local_f;

        // Natural flat sole resting cleanly on the studio floor (y >= 0.002) with C² soft floor clamp.
        if s < 0.22 {
            let sole_blend = 1.0 - smootherstep(0.135, 0.22, s);
            let y_floor = 0.0025;
            let k = 0.0055;
            let soft_y =
                y_floor + 0.5 * ((p.y - y_floor) + ((p.y - y_floor).powi(2) + k * k).sqrt());
            p.y = lerp(p.y, soft_y, sole_blend * 0.96);
        }

        // Smooth, organic pelvis / hip / waist contour (s > 0.77) for pantyhose & leg queries.
        // Avoids sharp inverted-V pinch with a continuous rounded hip-to-waist ellipse and
        // smooth twin gluteal cheek fullness.
        if s > 0.77 {
            let pelvis_blend = smootherstep(0.77, 0.91, s);
            let waist_t = smootherstep(0.88, 1.0, s);

            // Hourglass lower-torso half-width (X) and front/back depths (Z).
            let hip_flare_bell = gaussian(s, 0.885, 0.068);
            let hip_rx = lerp(0.162, 0.128, waist_t) + 0.014 * hip_flare_bell;
            let hip_front_z = lerp(0.095, 0.084, waist_t) + 0.006 * gaussian(s, 0.915, 0.060);
            let hip_back_z = lerp(0.128, 0.096, waist_t) + 0.022 * gaussian(s, 0.885, 0.062);
            let hip_center_z = lerp(-0.004, -0.008, waist_t);

            // Smooth front-to-back radius transition with zero slope jump at cos_t = 0.
            let z_radius = lerp(hip_back_z, hip_front_z, smootherstep(-0.55, 0.55, cos_t));

            // Lateral half maps cleanly to outer hip ellipse; medial half converges smoothly
            // onto midline x = 0 with a soft rounded crotch transition.
            let pelvis_x = if sin_t >= 0.0 {
                sx * hip_rx * sin_t.powf(0.92)
            } else {
                0.0
            };

            // Gentle twin gluteal cheek fullness & subtle cleft.
            let cheek_bump = (1.0 - waist_t)
                * gaussian(s, 0.885, 0.058)
                * back.powf(1.2)
                * (sin_t.max(0.0) * 1.4).sin().max(0.0)
                * 0.016;
            let subtle_cleft = (1.0 - waist_t) * back.powf(2.0) * 0.008;
            let pelvis_z = hip_center_z + z_radius * cos_t - cheek_bump + subtle_cleft;

            // Rounded upward crotch arch so s=0.77..0.89 looks organic instead of sharp V.
            let midline_arch = smootherstep(0.77, 0.89, s)
                * (1.0 - smootherstep(0.89, 0.97, s))
                * medial
                * (1.0 - cos_t.abs() * 0.55)
                * 0.015;

            let target = Vec3::new(pelvis_x, center.y + midline_arch, pelvis_z);
            p = p.lerp(target, pelvis_blend);
        }

        p
    }

    /// Compute smooth, attractive thigh-squish radial displacement around `squish_s_end`:
    /// clear gentle inward elastic compression band right beneath `s_end` paired with
    /// a soft rounded skin bulge immediately above `s_end`.
    fn squish_displacement(s: f32, squish_s_end: Option<f32>, squish_strength: f32) -> f32 {
        let Some(s_end) = squish_s_end else {
            return 0.0;
        };
        if s_end >= 0.97 || squish_strength <= 0.001 {
            return 0.0;
        }
        let d = s - s_end;
        let indent = -0.0085 * gaussian(d, -0.008, 0.015);
        let bulge = 0.0072 * gaussian(d, 0.020, 0.021);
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
        if s > 0.85 && theta.sin().abs() < 0.18 {
            let seam_fade = (1.0 - theta.sin().abs() / 0.18) * smootherstep(0.85, 0.92, s);
            let target_n = Vec3::new(0.0, normal.y, theta.cos().signum()).normalize_or(Vec3::Z);
            normal = normal.lerp(target_n, seam_fade * 0.90).normalize_or(Vec3::Z);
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

    fn sample_waist(&self, s: f32, theta: f32) -> SurfaceSample {
        let s = s.clamp(0.75, 1.0);
        let t = ((s - 0.80) / 0.20).clamp(0.0, 1.0);
        let y_start = 0.78;
        let y_waist = 1.05;
        let eval_waist = |yy_t: f32, phi: f32| -> Vec3 {
            let y = lerp(y_start, y_waist, yy_t);
            let sin_p = phi.sin();
            let cos_p = phi.cos();
            let front = cos_p.max(0.0);
            let back = (-cos_p).max(0.0);
            let side_abs = sin_p.abs();
            let hip_bell = gaussian(yy_t, 0.30, 0.28);
            let iliac_soft = gaussian(yy_t, 0.66, 0.18);
            let waist_t = smootherstep(0.32, 1.0, yy_t);
            let rx = lerp(0.160, 0.128, waist_t) + 0.015 * hip_bell + 0.004 * iliac_soft;
            let front_z = lerp(0.095, 0.084, waist_t) + 0.008 * gaussian(yy_t, 0.42, 0.26);
            let back_z = lerp(0.108, 0.094, waist_t) + 0.018 * gaussian(yy_t, 0.32, 0.26);
            let lumbar_in = 0.012 * gaussian(yy_t, 0.88, 0.18);
            let z_radius = lerp(back_z - lumbar_in, front_z, smootherstep(-0.55, 0.55, cos_p));
            let center_z = lerp(-0.004, -0.008, waist_t);
            let lower_abdomen =
                0.007 * gaussian(yy_t, 0.50, 0.24) * front.powf(1.5) * (1.0 - 0.3 * side_abs);
            let cheek_lat = gaussian(side_abs, 0.46, 0.27);
            let cheek_vert = gaussian(yy_t, 0.30, 0.23);
            let glute_cheek = 0.029 * cheek_vert * back.powf(1.25) * cheek_lat;
            let cleft =
                0.011 * gaussian(side_abs, 0.0, 0.12) * gaussian(yy_t, 0.30, 0.24) * back.powf(1.6);
            let x = rx * sin_p * (1.0 + 0.03 * hip_bell * (1.0 - cos_p.abs()));
            let z = center_z + z_radius * cos_p + lower_abdomen - glute_cheek + cleft;
            Vec3::new(x, y, z)
        };

        let pos = eval_waist(t, theta);
        let p_t0 = eval_waist(t, theta - 0.02);
        let p_t1 = eval_waist(t, theta + 0.02);
        let p_y0 = eval_waist((t - 0.015).max(0.0), theta);
        let p_y1 = eval_waist((t + 0.015).min(1.0), theta);
        let dt = (p_t1 - p_t0).normalize_or(Vec3::X);
        let dy = (p_y1 - p_y0).normalize_or(Vec3::Y);
        let mut normal = dt.cross(dy).normalize_or_zero();
        let radial = Vec3::new(pos.x, 0.0, pos.z + 0.005).normalize_or(Vec3::Z);
        if normal.dot(radial) < 0.0 {
            normal = -normal;
        }
        if normal.length_squared() < 0.25 {
            normal = radial;
        }
        let tangent = (dt - normal * dt.dot(normal)).normalize_or(Vec3::X);

        let w_pelvis = smootherstep(0.78, 0.90, s);
        let w_rem = 1.0 - w_pelvis;
        let side_l = smootherstep(-0.07, 0.07, pos.x);
        let joints = [
            bones::PELVIS as u16,
            bones::THIGH_L as u16,
            bones::THIGH_R as u16,
            bones::PELVIS as u16,
        ];
        let weights = [w_pelvis, w_rem * side_l, w_rem * (1.0 - side_l), 0.0];

        SurfaceSample {
            position: pos,
            normal,
            tangent,
            circumference: 0.78,
            rest_circumference: 0.65,
            stretch: 1.2,
            joints,
            weights,
        }
    }

    fn sample_leg_with_squish_bands(
        &self,
        side: LegSide,
        s: f32,
        theta: f32,
        bands: &[SquishBand],
    ) -> SurfaceSample {
        if bands.is_empty() {
            return self.sample_leg(side, s, theta, None, 0.0);
        }
        if bands.len() == 1 && bands[0].side.is_none() {
            return self.sample_leg(side, s, theta, Some(bands[0].s), bands[0].strength);
        }
        let s = s.clamp(0.0, 1.0);
        let squish_off = SquishBand::total_displacement(bands, side, s);
        let pos = self.eval_pos(side, s, theta, squish_off);
        let mut sample = self.sample_leg(side, s, theta, None, 0.0);
        sample.position = pos;
        sample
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
fn smootherstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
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
        for i in 10..24 {
            let s0 = i as f32 * 0.01;
            let s1 = s0 + 0.005;
            for theta in [0.0, PI] {
                let prev = m.sample_leg(LegSide::Left, s0, theta, None, 0.0);
                let next = m.sample_leg(LegSide::Left, s1, theta, None, 0.0);
                assert!(
                    prev.position.distance(next.position) < 0.018,
                    "ankle transition discontinuity at s={s0}, theta={theta}: dist={}",
                    prev.position.distance(next.position)
                );
            }
        }
    }

    #[test]
    fn sole_stays_above_floor_and_thigh_squish_indents_then_bulges() {
        let m = ReferenceMannequin::new();
        for s in [0.03, 0.06, 0.10, 0.14] {
            let sole = m.sample_leg(LegSide::Left, s, PI, None, 0.0);
            assert!(
                sole.position.y >= 0.002,
                "sole dipped below floor at s={s}: y={}",
                sole.position.y
            );
        }

        let s_end = 0.78;
        let base_under = m.sample_leg(LegSide::Left, s_end - 0.008, 0.0, None, 0.0);
        let squished_under = m.sample_leg(LegSide::Left, s_end - 0.008, 0.0, Some(s_end), 1.0);
        assert!(
            squished_under.position.z < base_under.position.z - 0.004,
            "expected clear inward indent under welt band: {} vs {}",
            squished_under.position.z,
            base_under.position.z
        );

        let base_over = m.sample_leg(LegSide::Left, s_end + 0.020, 0.0, None, 0.0);
        let squished_over = m.sample_leg(LegSide::Left, s_end + 0.020, 0.0, Some(s_end), 1.0);
        assert!(
            squished_over.position.z > base_over.position.z + 0.003,
            "expected soft bulge above welt band: {} vs {}",
            squished_over.position.z,
            base_over.position.z
        );
    }

    #[test]
    fn sample_waist_forms_continuous_ring_and_multiband_squish_indents_both_bands() {
        let m = ReferenceMannequin::new();
        for i in 0..16 {
            let theta = -PI + (i as f32 / 16.0) * TAU;
            let s = m.sample_waist(0.88, theta);
            assert!(s.position.is_finite());
            assert!((s.normal.length() - 1.0).abs() < 1e-3);
            let wsum: f32 = s.weights.iter().sum();
            assert!((wsum - 1.0).abs() < 1e-5);
        }

        let bands = [
            SquishBand {
                side: None,
                s: 0.78,
                width: 0.022,
                strength: 0.8,
            },
            SquishBand {
                side: Some(LegSide::Left),
                s: 0.64,
                width: 0.018,
                strength: 0.9,
            },
        ];
        let base_l = m.sample_leg(LegSide::Left, 0.635, 0.0, None, 0.0);
        let sq_l = m.sample_leg_with_squish_bands(LegSide::Left, 0.635, 0.0, &bands);
        let base_r = m.sample_leg(LegSide::Right, 0.635, 0.0, None, 0.0);
        let sq_r = m.sample_leg_with_squish_bands(LegSide::Right, 0.635, 0.0, &bands);
        assert!(sq_l.position.z < base_l.position.z - 0.003);
        assert!((sq_r.position.z - base_r.position.z).abs() < 1e-4);
    }
}
