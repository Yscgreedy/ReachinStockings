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
const ENV_IRRADIANCE_MIP: u32 = ENV_MIPS - 1;
const ENV_SPECULAR_MAX_MIP: u32 = ENV_IRRADIANCE_MIP - 1;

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

/// Vertical tall strip softbox emitter with crisp rectangular studio softbox rolloff.
fn strip_emitter(dir: Vec3, center: Vec3, az_sigma: f32, y_half: f32) -> f32 {
    let d_xz = Vec3::new(dir.x, 0.0, dir.z).normalize_or(Vec3::Z);
    let c_xz = Vec3::new(center.x, 0.0, center.z).normalize_or(Vec3::Z);
    let ang = d_xz.dot(c_xz).clamp(-1.0, 1.0).acos();
    // Super-Gaussian profile gives realistic studio strip box edges on glossy stockings.
    let horiz = (-0.5 * (ang / az_sigma).powf(2.6)).exp();
    let vert_d = (dir.y - center.y).abs();
    let vert = (1.0 - ((vert_d - y_half * 0.60) / (y_half * 0.55)).clamp(0.0, 1.0)).powi(2);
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

    // Subtle studio negative-fill V-flats flanking the side softboxes to sculpt cylinder contrast.
    let is_high_key = spec.sky[0] > 0.7 && spec.sky[1] > 0.7 && spec.sky[2] > 0.7;
    let side_band = (1.0 - d.y.abs().clamp(0.0, 1.0)).powi(2);
    let flank = (d.x.abs() - 0.52).max(0.0) * (1.0 - d.z.abs() * 0.65);
    let neg_strength = if is_high_key { 0.14 } else { 0.42 };
    let neg_fill_attenuation = 1.0 - (flank * side_band * neg_strength * 2.0).clamp(0.0, neg_strength);
    c[0] *= neg_fill_attenuation;
    c[1] *= neg_fill_attenuation;
    c[2] *= neg_fill_attenuation;

    // Dual vertical strip softboxes.
    add_scaled(&mut c, spec.sb_left_col, strip_emitter(d, spec.sb_left_dir, 0.15, 0.74));
    add_scaled(&mut c, spec.sb_right_col, strip_emitter(d, spec.sb_right_dir, 0.13, 0.72));

    // Overhead soft scrim + key bank + rim strip.
    let scrim = disc_emitter(d, Vec3::Y, 0.62) * 0.55;
    add_scaled(&mut c, spec.key_col, scrim);
    add_scaled(&mut c, spec.key_col, disc_emitter(d, spec.key_dir, 0.28) * 0.85);
    add_scaled(&mut c, spec.rim_col, strip_emitter(d, spec.rim_dir, 0.20, 0.60) * 0.75);
    c
}

#[inline]
fn radical_inverse_vdc(mut bits: u32) -> f32 {
    bits = (bits << 16) | (bits >> 16);
    bits = ((bits & 0x5555_5555) << 1) | ((bits & 0xAAAA_AAAA) >> 1);
    bits = ((bits & 0x3333_3333) << 2) | ((bits & 0xCCCC_CCCC) >> 2);
    bits = ((bits & 0x0F0F_0F0F) << 4) | ((bits & 0xF0F0_F0F0) >> 4);
    bits = ((bits & 0x00FF_00FF) << 8) | ((bits & 0xFF00_FF00) >> 8);
    (bits as f32) * 2.328_306_4e-10
}

#[inline]
fn hammersley(i: u32, n: u32) -> (f32, f32) {
    (i as f32 / n as f32, radical_inverse_vdc(i))
}

#[inline]
fn tangent_basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.z.abs() < 0.999 {
        Vec3::Z
    } else {
        Vec3::X
    };
    let t = up.cross(n).normalize_or(Vec3::X);
    let b = n.cross(t);
    (t, b)
}

fn sample_equirect_bilinear(src: &[[f32; 3]], w: usize, h: usize, dir: Vec3) -> [f32; 3] {
    let d = dir.normalize_or(Vec3::Y);
    let u = d.z.atan2(d.x) / TAU + 0.5;
    let v = d.y.clamp(-1.0, 1.0).acos() / PI;

    let fx = u * w as f32 - 0.5;
    let fy = v * h as f32 - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let ix0 = x0.rem_euclid(w as i32) as usize;
    let ix1 = (x0 + 1).rem_euclid(w as i32) as usize;
    let iy0 = y0.clamp(0, h as i32 - 1) as usize;
    let iy1 = (y0 + 1).clamp(0, h as i32 - 1) as usize;

    let p00 = src[iy0 * w + ix0];
    let p10 = src[iy0 * w + ix1];
    let p01 = src[iy1 * w + ix0];
    let p11 = src[iy1 * w + ix1];

    let top = lerp3(p00, p10, tx);
    let bot = lerp3(p01, p11, tx);
    lerp3(top, bot, ty)
}

fn dir_from_uv(u: f32, v: f32) -> Vec3 {
    let theta = v * PI;
    let sin_t = theta.sin();
    let cos_t = theta.cos();
    let phi = (u - 0.5) * TAU;
    Vec3::new(sin_t * phi.cos(), cos_t, sin_t * phi.sin())
}

fn prefilter_ggx_mip(
    src: &[[f32; 3]],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    roughness: f32,
    sample_count: u32,
) -> Vec<[f32; 3]> {
    let a = (roughness * roughness).max(0.002);
    let a2 = a * a;
    let mut dst = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        let v = (y as f32 + 0.5) / dh as f32;
        for x in 0..dw {
            let u = (x as f32 + 0.5) / dw as f32;
            let n = dir_from_uv(u, v);
            let (tangent, bitangent) = tangent_basis(n);
            let mut sum = [0.0f32; 3];
            let mut w_sum = 0.0f32;
            for i in 0..sample_count {
                let (xi1, xi2) = hammersley(i, sample_count);
                let phi = TAU * xi1;
                let cos_theta = ((1.0 - xi2) / (1.0 + (a2 - 1.0) * xi2)).max(0.0).sqrt();
                let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
                let h = (tangent * (phi.cos() * sin_theta)
                    + bitangent * (phi.sin() * sin_theta)
                    + n * cos_theta)
                    .normalize_or(n);
                let l = (h * (2.0 * n.dot(h)) - n).normalize_or(n);
                let ndotl = n.dot(l);
                if ndotl > 0.0 {
                    let s = sample_equirect_bilinear(src, sw, sh, l);
                    sum[0] += s[0] * ndotl;
                    sum[1] += s[1] * ndotl;
                    sum[2] += s[2] * ndotl;
                    w_sum += ndotl;
                }
            }
            if w_sum > 1e-5 {
                let inv = w_sum.recip();
                dst.push([sum[0] * inv, sum[1] * inv, sum[2] * inv]);
            } else {
                dst.push(sample_equirect_bilinear(src, sw, sh, n));
            }
        }
    }
    dst
}

fn prefilter_irradiance_mip(
    src: &[[f32; 3]],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    sample_count: u32,
) -> Vec<[f32; 3]> {
    let mut dst = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        let v = (y as f32 + 0.5) / dh as f32;
        for x in 0..dw {
            let u = (x as f32 + 0.5) / dw as f32;
            let n = dir_from_uv(u, v);
            let (tangent, bitangent) = tangent_basis(n);
            let mut sum = [0.0f32; 3];
            for i in 0..sample_count {
                let (xi1, xi2) = hammersley(i, sample_count);
                let phi = TAU * xi1;
                let sin_theta = xi2.sqrt();
                let cos_theta = (1.0 - xi2).max(0.0).sqrt();
                let l = (tangent * (phi.cos() * sin_theta)
                    + bitangent * (phi.sin() * sin_theta)
                    + n * cos_theta)
                    .normalize_or(n);
                let s = sample_equirect_bilinear(src, sw, sh, l);
                sum[0] += s[0];
                sum[1] += s[1];
                sum[2] += s[2];
            }
            let inv = (sample_count as f32).recip();
            dst.push([sum[0] * inv, sum[1] * inv, sum[2] * inv]);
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
        for x in 0..w0 {
            let u = (x as f32 + 0.5) / w0 as f32;
            let dir = dir_from_uv(u, v);
            base.push(eval_studio_env(dir, spec));
        }
    }

    let mut mips = Vec::with_capacity(ENV_MIPS as usize);
    mips.push(pack_rgba16f(&base));
    let sample_counts: [u32; ENV_SPECULAR_MAX_MIP as usize] = [32, 48, 64, 64];
    for mip in 1..ENV_MIPS {
        let mw = (ENV_WIDTH >> mip).max(1) as usize;
        let mh = (ENV_HEIGHT >> mip).max(1) as usize;
        let filtered = if mip == ENV_IRRADIANCE_MIP {
            prefilter_irradiance_mip(&base, w0, h0, mw, mh, 96)
        } else {
            let roughness = mip as f32 / ENV_SPECULAR_MAX_MIP as f32;
            prefilter_ggx_mip(
                &base,
                w0,
                h0,
                mw,
                mh,
                roughness,
                sample_counts[(mip - 1) as usize],
            )
        };
        mips.push(pack_rgba16f(&filtered));
    }
    mips
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f16_to_f32(h: u16) -> f32 {
        let sign = ((h >> 15) & 1) as u32;
        let exp = ((h >> 10) & 0x1f) as i32;
        let mant = (h & 0x3ff) as u32;
        if exp == 0 {
            if mant == 0 {
                return f32::from_bits(sign << 31);
            }
            let mut m = mant;
            let mut e = -14;
            while (m & 0x400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x3ff;
            return f32::from_bits((sign << 31) | (((e + 127) as u32) << 23) | (m << 13));
        }
        if exp == 31 {
            return if mant == 0 {
                f32::from_bits((sign << 31) | 0x7f80_0000)
            } else {
                f32::NAN
            };
        }
        f32::from_bits((sign << 31) | (((exp - 15 + 127) as u32) << 23) | (mant << 13))
    }

    #[test]
    fn prefiltered_reflection_chain_ends_at_full_ggx_roughness() {
        let preset = LightingPreset::StudioCobalt;
        let spec = studio_env_spec(preset);
        let (w, h) = (ENV_WIDTH as usize, ENV_HEIGHT as usize);
        let base: Vec<_> = (0..h)
            .flat_map(|y| {
                (0..w).map(move |x| {
                    let u = (x as f32 + 0.5) / w as f32;
                    let v = (y as f32 + 0.5) / h as f32;
                    eval_studio_env(dir_from_uv(u, v), spec)
                })
            })
            .collect();
        let (rw, rh) = (w >> ENV_SPECULAR_MAX_MIP, h >> ENV_SPECULAR_MAX_MIP);
        let (dw, dh) = (w >> ENV_IRRADIANCE_MIP, h >> ENV_IRRADIANCE_MIP);
        let mips = build_studio_ibl_mips(preset);

        let full_roughness = pack_rgba16f(&prefilter_ggx_mip(&base, w, h, rw, rh, 1.0, 64));
        let former_endpoint = pack_rgba16f(&prefilter_ggx_mip(&base, w, h, rw, rh, 0.8, 64));
        assert_eq!(mips[ENV_SPECULAR_MAX_MIP as usize], full_roughness);
        assert_ne!(mips[ENV_SPECULAR_MAX_MIP as usize], former_endpoint);
        assert_eq!(
            mips[ENV_IRRADIANCE_MIP as usize],
            pack_rgba16f(&prefilter_irradiance_mip(&base, w, h, dw, dh, 96))
        );
    }

    #[test]
    fn all_lighting_presets_generate_valid_hdr_ibl_mips() {
        for preset in LightingPreset::ALL {
            let mips = build_studio_ibl_mips(preset);
            assert_eq!(mips.len(), ENV_MIPS as usize);
            let mut peak_luma = Vec::with_capacity(mips.len());
            for (mip, bytes) in mips.iter().enumerate() {
                let w = (ENV_WIDTH >> mip).max(1) as usize;
                let h = (ENV_HEIGHT >> mip).max(1) as usize;
                assert_eq!(bytes.len(), w * h * 8, "{preset:?} mip {mip}");
                let mut max_l = 0.0f32;
                for px in bytes.chunks_exact(8) {
                    let r = f16_to_f32(u16::from_le_bytes([px[0], px[1]]));
                    let g = f16_to_f32(u16::from_le_bytes([px[2], px[3]]));
                    let b = f16_to_f32(u16::from_le_bytes([px[4], px[5]]));
                    assert!(r.is_finite() && g.is_finite() && b.is_finite(), "{preset:?} mip {mip} non-finite");
                    assert!(r >= 0.0 && g >= 0.0 && b >= 0.0, "{preset:?} mip {mip} negative");
                    max_l = max_l.max(0.2126 * r + 0.7152 * g + 0.0722 * b);
                }
                assert!(max_l > 0.0, "{preset:?} mip {mip} empty");
                peak_luma.push(max_l);
            }
            assert!(
                peak_luma[0] > peak_luma[ENV_MIPS as usize - 1],
                "{preset:?} mip 0 peak ({}) should exceed irradiance mip peak ({})",
                peak_luma[0],
                peak_luma[ENV_MIPS as usize - 1]
            );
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
