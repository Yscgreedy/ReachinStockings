//! Procedural prefiltered Studio HDR equirectangular IBL generator.
//!
//! Builds a 6-mip `256x128` `Rgba16Float` environment map in pure Rust (zero
//! extra dependencies) matching each [`LightingPreset`] studio softbox rig.

use std::f32::consts::{PI, TAU};

use glam::Vec3;
use reachin_core::LightingPreset;

pub const ENV_WIDTH: u32 = 256;
pub const ENV_HEIGHT: u32 = 128;
pub const ENV_MIPS: u32 = 6;

/// Pure-Rust IEEE-754 binary32 -> binary16 conversion (round-to-nearest-even-ish, flush subnormals cleanly).
#[inline]
fn f32_to_f16(v: f32) -> u16 {
    if !v.is_finite() {
        return if v.is_nan() {
            0x7e00
        } else if v.is_sign_negative() {
            0xfc00
        } else {
            0x7c00
        };
    }
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;

    if exp == 0 {
        return sign;
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        // Clamp overflow to max finite f16 (65504.0) to avoid Inf bleeding into IBL mips.
        return sign | 0x7bff;
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (14 - new_exp);
        return sign | (m as u16);
    }
    let half_mant = (mant + 0x0000_1000) >> 13;
    if half_mant >= 0x0400 {
        if new_exp + 1 >= 31 {
            return sign | 0x7bff;
        }
        return sign | (((new_exp + 1) as u16) << 10);
    }
    sign | ((new_exp as u16) << 10) | (half_mant as u16)
}

#[derive(Clone, Copy)]
struct StudioEnvSpec {
    sky: [f32; 3],
    horizon: [f32; 3],
    ground: [f32; 3],
    sb_left_dir: Vec3,
    sb_left_col: [f32; 3],
    sb_right_dir: Vec3,
    sb_right_col: [f32; 3],
    key_dir: Vec3,
    key_col: [f32; 3],
    rim_dir: Vec3,
    rim_col: [f32; 3],
}

fn studio_env_spec(lighting: LightingPreset) -> StudioEnvSpec {
    match lighting {
        LightingPreset::WarmRim => StudioEnvSpec {
            sky: [0.16, 0.13, 0.12],
            horizon: [0.22, 0.17, 0.14],
            ground: [0.09, 0.07, 0.06],
            sb_left_dir: Vec3::new(-0.56, 0.14, 0.82).normalize(),
            sb_left_col: [3.8, 2.8, 2.0],
            sb_right_dir: Vec3::new(0.76, 0.16, -0.62).normalize(),
            sb_right_col: [4.6, 2.7, 1.5],
            key_dir: Vec3::new(0.48, 0.72, 0.64).normalize(),
            key_col: [3.2, 2.6, 2.0],
            rim_dir: Vec3::new(-0.30, 0.55, -0.82).normalize(),
            rim_col: [3.6, 2.2, 1.3],
        },
        LightingPreset::HighKey => StudioEnvSpec {
            sky: [0.84, 0.84, 0.86],
            horizon: [0.92, 0.91, 0.93],
            ground: [0.70, 0.69, 0.70],
            sb_left_dir: Vec3::new(-0.48, 0.18, 0.86).normalize(),
            sb_left_col: [2.4, 2.4, 2.5],
            sb_right_dir: Vec3::new(0.72, 0.22, -0.66).normalize(),
            sb_right_col: [2.1, 2.2, 2.3],
            key_dir: Vec3::new(0.44, 0.78, 0.74).normalize(),
            key_col: [2.2, 2.2, 2.2],
            rim_dir: Vec3::new(-0.18, 0.62, -0.78).normalize(),
            rim_col: [1.8, 1.8, 1.9],
        },
        LightingPreset::DramaticDark => StudioEnvSpec {
            sky: [0.06, 0.07, 0.10],
            horizon: [0.09, 0.10, 0.14],
            ground: [0.03, 0.03, 0.04],
            sb_left_dir: Vec3::new(-0.62, 0.12, 0.77).normalize(),
            sb_left_col: [4.4, 4.3, 4.8],
            sb_right_dir: Vec3::new(0.78, 0.18, -0.60).normalize(),
            sb_right_col: [4.0, 4.2, 5.0],
            key_dir: Vec3::new(0.74, 0.60, 0.48).normalize(),
            key_col: [3.4, 3.3, 3.6],
            rim_dir: Vec3::new(-0.32, 0.62, -0.78).normalize(),
            rim_col: [3.8, 4.0, 5.0],
        },
        LightingPreset::AnimeKey => StudioEnvSpec {
            sky: [0.28, 0.30, 0.44],
            horizon: [0.36, 0.38, 0.52],
            ground: [0.16, 0.15, 0.22],
            sb_left_dir: Vec3::new(-0.46, 0.16, 0.87).normalize(),
            sb_left_col: [3.5, 3.4, 4.1],
            sb_right_dir: Vec3::new(0.68, 0.22, -0.70).normalize(),
            sb_right_col: [3.0, 2.9, 3.9],
            key_dir: Vec3::new(0.45, 0.80, 0.72).normalize(),
            key_col: [2.8, 2.7, 3.0],
            rim_dir: Vec3::new(-0.18, 0.65, -0.82).normalize(),
            rim_col: [3.0, 2.8, 3.8],
        },
        LightingPreset::StudioCobalt => StudioEnvSpec {
            sky: [0.14, 0.20, 0.44],
            horizon: [0.20, 0.28, 0.58],
            ground: [0.46, 0.48, 0.54],
            sb_left_dir: Vec3::new(-0.46, 0.14, 0.88).normalize(),
            sb_left_col: [3.8, 3.8, 4.2],
            sb_right_dir: Vec3::new(0.68, 0.18, -0.71).normalize(),
            sb_right_col: [3.0, 3.2, 4.0],
            key_dir: Vec3::new(0.42, 0.72, 0.78).normalize(),
            key_col: [3.2, 3.1, 3.3],
            rim_dir: Vec3::new(-0.18, 0.60, -0.82).normalize(),
            rim_col: [2.4, 2.7, 3.5],
        },
        LightingPreset::FashionSoftbox => StudioEnvSpec {
            sky: [0.19, 0.21, 0.26],
            horizon: [0.26, 0.28, 0.34],
            ground: [0.10, 0.10, 0.12],
            sb_left_dir: Vec3::new(-0.52, 0.16, 0.84).normalize(),
            sb_left_col: [4.0, 3.9, 4.3],
            sb_right_dir: Vec3::new(0.72, 0.20, -0.66).normalize(),
            sb_right_col: [3.4, 3.5, 4.0],
            key_dir: Vec3::new(0.55, 0.80, 0.72).normalize(),
            key_col: [3.0, 2.9, 3.0],
            rim_dir: Vec3::new(-0.15, 0.65, -0.85).normalize(),
            rim_col: [2.8, 2.9, 3.2],
        },
    }
}

#[inline]
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn add_scaled(dst: &mut [f32; 3], col: [f32; 3], w: f32) {
    dst[0] += col[0] * w;
    dst[1] += col[1] * w;
    dst[2] += col[2] * w;
}

/// Vertical tall strip softbox emitter for realistic cylindrical leg reflections.
fn strip_emitter(dir: Vec3, center: Vec3, az_sigma: f32, y_half: f32) -> f32 {
    let d_xz = Vec3::new(dir.x, 0.0, dir.z).normalize_or(Vec3::Z);
    let c_xz = Vec3::new(center.x, 0.0, center.z).normalize_or(Vec3::Z);
    let ang = d_xz.dot(c_xz).clamp(-1.0, 1.0).acos();
    let horiz = (-0.5 * (ang / az_sigma).powi(2)).exp();
    let vert_d = (dir.y - center.y).abs();
    let vert = (1.0 - ((vert_d - y_half * 0.55) / (y_half * 0.65)).clamp(0.0, 1.0)).powi(2);
    horiz * vert
}

/// Soft round studio scrim emitter (overhead fill / key / rim).
fn disc_emitter(dir: Vec3, center: Vec3, sigma_rad: f32) -> f32 {
    let ang = dir.dot(center).clamp(-1.0, 1.0).acos();
    (-0.5 * (ang / sigma_rad).powi(2)).exp()
}

fn eval_studio_env(dir: Vec3, spec: StudioEnvSpec) -> [f32; 3] {
    let d = dir.normalize_or(Vec3::Y);
    let mut c = if d.y >= 0.0 {
        lerp3(spec.horizon, spec.sky, d.y.powf(0.65))
    } else {
        lerp3(spec.horizon, spec.ground, (-d.y).powf(0.55))
    };

    // Dual vertical strip softboxes.
    add_scaled(&mut c, spec.sb_left_col, strip_emitter(d, spec.sb_left_dir, 0.16, 0.72));
    add_scaled(&mut c, spec.sb_right_col, strip_emitter(d, spec.sb_right_dir, 0.14, 0.70));

    // Overhead soft scrim + key bank + rim strip.
    let scrim = disc_emitter(d, Vec3::Y, 0.62) * 0.55;
    add_scaled(&mut c, spec.key_col, scrim);
    add_scaled(&mut c, spec.key_col, disc_emitter(d, spec.key_dir, 0.28) * 0.85);
    add_scaled(&mut c, spec.rim_col, strip_emitter(d, spec.rim_dir, 0.22, 0.58) * 0.75);
    c
}

/// Equirectangular blur in linear HDR approximating GGX/irradiance prefiltering.
fn blur_equirect(src: &[[f32; 3]], sw: usize, sh: usize, dw: usize, dh: usize, radius: i32) -> Vec<[f32; 3]> {
    let mut tmp = vec![[0.0f32; 3]; dw * dh];
    let mut dst = vec![[0.0f32; 3]; dw * dh];

    // Horizontal wrap-around pass with latitude-adjusted kernel width.
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) / dh as f32 * sh as f32) as usize;
        let sy = sy.min(sh - 1);
        let theta = ((y as f32 + 0.5) / dh as f32) * PI;
        let sin_t = theta.sin().max(0.18);
        let rx = ((radius as f32 / sin_t).round() as i32).clamp(1, (sw as i32 / 2).max(1));
        for x in 0..dw {
            let sx0 = ((x as f32 + 0.5) / dw as f32 * sw as f32) as i32;
            let mut sum = [0.0f32; 3];
            let mut w_sum = 0.0f32;
            let sigma = (rx as f32 * 0.5).max(0.6);
            for dx in -rx..=rx {
                let sx = (sx0 + dx).rem_euclid(sw as i32) as usize;
                let w = (-0.5 * (dx as f32 / sigma).powi(2)).exp();
                let p = src[sy * sw + sx];
                sum[0] += p[0] * w;
                sum[1] += p[1] * w;
                sum[2] += p[2] * w;
                w_sum += w;
            }
            let inv = w_sum.recip();
            tmp[y * dw + x] = [sum[0] * inv, sum[1] * inv, sum[2] * inv];
        }
    }

    // Vertical clamped pass.
    let ry = radius.max(1);
    let sigma = (ry as f32 * 0.5).max(0.6);
    for y in 0..dh {
        for x in 0..dw {
            let mut sum = [0.0f32; 3];
            let mut w_sum = 0.0f32;
            for dy in -ry..=ry {
                let yy = (y as i32 + dy).clamp(0, dh as i32 - 1) as usize;
                let w = (-0.5 * (dy as f32 / sigma).powi(2)).exp();
                let p = tmp[yy * dw + x];
                sum[0] += p[0] * w;
                sum[1] += p[1] * w;
                sum[2] += p[2] * w;
                w_sum += w;
            }
            let inv = w_sum.recip();
            dst[y * dw + x] = [sum[0] * inv, sum[1] * inv, sum[2] * inv];
        }
    }
    dst
}

fn pack_rgba16f(pixels: &[[f32; 3]]) -> Vec<u8> {
    let one = f32_to_f16(1.0).to_le_bytes();
    let mut out = Vec::with_capacity(pixels.len() * 8);
    for p in pixels {
        out.extend_from_slice(&f32_to_f16(p[0].max(0.0)).to_le_bytes());
        out.extend_from_slice(&f32_to_f16(p[1].max(0.0)).to_le_bytes());
        out.extend_from_slice(&f32_to_f16(p[2].max(0.0)).to_le_bytes());
        out.extend_from_slice(&one);
    }
    out
}

/// Generates `ENV_MIPS` prefiltered linear HDR equirectangular mip levels packed as `Rgba16Float`.
pub fn build_studio_ibl_mips(lighting: LightingPreset) -> Vec<Vec<u8>> {
    let spec = studio_env_spec(lighting);
    let w0 = ENV_WIDTH as usize;
    let h0 = ENV_HEIGHT as usize;
    let mut base = Vec::with_capacity(w0 * h0);
    for y in 0..h0 {
        // v = 0 -> zenith (+Y), v = 1 -> nadir (-Y), matching stocking.wgsl `acos(d.y) / PI`.
        let v = (y as f32 + 0.5) / h0 as f32;
        let theta = v * PI;
        let sin_t = theta.sin();
        let cos_t = theta.cos();
        for x in 0..w0 {
            let u = (x as f32 + 0.5) / w0 as f32;
            let phi = (u - 0.5) * TAU;
            let dir = Vec3::new(sin_t * phi.cos(), cos_t, sin_t * phi.sin());
            base.push(eval_studio_env(dir, spec));
        }
    }

    let mut mips = Vec::with_capacity(ENV_MIPS as usize);
    mips.push(pack_rgba16f(&base));
    let mut prev = base;
    let mut pw = w0;
    let mut ph = h0;
    let radii = [3, 4, 5, 6, 8];
    for mip in 1..ENV_MIPS {
        let mw = (ENV_WIDTH >> mip).max(1) as usize;
        let mh = (ENV_HEIGHT >> mip).max(1) as usize;
        let r = radii[(mip - 1) as usize];
        let next = blur_equirect(&prev, pw, ph, mw, mh, r);
        mips.push(pack_rgba16f(&next));
        prev = next;
        pw = mw;
        ph = mh;
    }
    mips
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_lighting_presets_generate_valid_hdr_ibl_mips() {
        for preset in LightingPreset::ALL {
            let mips = build_studio_ibl_mips(preset);
            assert_eq!(mips.len(), ENV_MIPS as usize);
            for (mip, bytes) in mips.iter().enumerate() {
                let w = (ENV_WIDTH >> mip).max(1) as usize;
                let h = (ENV_HEIGHT >> mip).max(1) as usize;
                assert_eq!(bytes.len(), w * h * 8, "{preset:?} mip {mip}");
                // At least one non-zero HDR byte per mip.
                assert!(bytes.iter().any(|&b| b != 0), "{preset:?} mip {mip} empty");
            }
        }
    }

    #[test]
    fn f16_conversion_handles_common_values() {
        assert_eq!(f32_to_f16(0.0), 0x0000);
        assert_eq!(f32_to_f16(1.0), 0x3c00);
        assert_eq!(f32_to_f16(2.0), 0x4000);
        assert_eq!(f32_to_f16(1e9), 0x7bff); // clamped max finite
        assert_eq!(f32_to_f16(f32::NAN), 0x7e00);
    }
}
