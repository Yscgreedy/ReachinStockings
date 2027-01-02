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
const MAX_HDRI_PIXELS: usize = 4096 * 2048;
const MAX_HDRI_BYTES: u64 = 128 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;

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
    bits = bits.rotate_right(16);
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
    sample_equirect_uv(src, w, h, u, v)
}

fn sample_equirect_uv(src: &[[f32; 3]], w: usize, h: usize, u: f32, v: f32) -> [f32; 3] {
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

/// Prefilters a linear HDR equirectangular buffer (`w0 x h0`) into `ENV_MIPS` `Rgba16Float` mips.
fn prefilter_equirect_mips(base: &[[f32; 3]], w0: usize, h0: usize) -> Vec<Vec<u8>> {
    let mut mips = Vec::with_capacity(ENV_MIPS as usize);
    mips.push(pack_rgba16f(base));
    let sample_counts: [u32; ENV_SPECULAR_MAX_MIP as usize] = [32, 48, 64, 64];
    for mip in 1..ENV_MIPS {
        let mw = (ENV_WIDTH >> mip).max(1) as usize;
        let mh = (ENV_HEIGHT >> mip).max(1) as usize;
        let filtered = if mip == ENV_IRRADIANCE_MIP {
            prefilter_irradiance_mip(base, w0, h0, mw, mh, 96)
        } else {
            let roughness = mip as f32 / ENV_SPECULAR_MAX_MIP as f32;
            prefilter_ggx_mip(
                base,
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

fn read_ascii_line<'a>(bytes: &'a [u8], cursor: &mut usize) -> Option<&'a str> {
    let remainder = bytes.get(*cursor..)?;
    let len = remainder.iter().take(8193).position(|&b| b == b'\n')?;
    let line = remainder.get(..len)?;
    *cursor += len + 1;
    if *cursor > MAX_HEADER_BYTES {
        return None;
    }
    std::str::from_utf8(line.strip_suffix(b"\r").unwrap_or(line)).ok()
}

fn checked_pixels(w: usize, h: usize) -> Result<usize, String> {
    w.checked_mul(h)
        .filter(|n| (1..=16384).contains(&w) && (1..=8192).contains(&h) && *n <= MAX_HDRI_PIXELS)
        .ok_or_else(|| "HDRI exceeds the supported 8-megapixel preview limit".to_owned())
}

fn decode_radiance_scanline(
    bytes: &[u8],
    cursor: &mut usize,
    width: usize,
    dst: &mut [[u8; 4]],
) -> Result<(), String> {
    if *cursor + 4 > bytes.len() {
        return Err("Unexpected EOF in Radiance HDR scanline".to_owned());
    }
    let b0 = bytes[*cursor];
    let b1 = bytes[*cursor + 1];
    let b2 = bytes[*cursor + 2];
    let b3 = bytes[*cursor + 3];
    let rle_width = ((b2 as usize) << 8) | b3 as usize;
    if b0 == 2 && b1 == 2 && (b2 & 0x80) == 0 && rle_width == width && (8..=32767).contains(&width)
    {
        *cursor += 4;
        for ch in 0..4 {
            let mut x = 0usize;
            while x < width {
                if *cursor >= bytes.len() {
                    return Err("Unexpected EOF in Radiance HDR RLE channel".to_owned());
                }
                let code = bytes[*cursor];
                *cursor += 1;
                if code > 128 {
                    let count = (code - 128) as usize;
                    if x + count > width || *cursor >= bytes.len() {
                        return Err("Malformed Radiance HDR RLE run".to_owned());
                    }
                    let val = bytes[*cursor];
                    *cursor += 1;
                    for px in &mut dst[x..x + count] {
                        px[ch] = val;
                    }
                    x += count;
                } else {
                    let count = code as usize;
                    if count == 0 || x + count > width || *cursor + count > bytes.len() {
                        return Err("Malformed Radiance HDR literal run".to_owned());
                    }
                    for i in 0..count {
                        dst[x + i][ch] = bytes[*cursor + i];
                    }
                    *cursor += count;
                    x += count;
                }
            }
        }
        Ok(())
    } else {
        let need = width * 4;
        if *cursor + need > bytes.len() {
            return Err("Unexpected EOF in uncompressed Radiance HDR scanline".to_owned());
        }
        for (i, px) in dst.iter_mut().enumerate().take(width) {
            let base = *cursor + i * 4;
            *px = [bytes[base], bytes[base + 1], bytes[base + 2], bytes[base + 3]];
        }
        *cursor += need;
        Ok(())
    }
}

/// Decodes a Radiance RGBE (`.hdr`) image buffer into linear RGB float pixels.
fn decode_radiance_hdr(bytes: &[u8]) -> Result<(usize, usize, Vec<[f32; 3]>), String> {
    let mut cursor = 0usize;
    let magic = read_ascii_line(bytes, &mut cursor)
        .ok_or_else(|| "Missing Radiance HDR header".to_owned())?;
    if !matches!(magic, "#?RADIANCE" | "#?RGBE") {
        return Err("Unsupported Radiance HDR signature".to_owned());
    }
    let mut header_exposure = 1.0f64;
    let mut rgbe_format = false;
    loop {
        let line = read_ascii_line(bytes, &mut cursor)
            .ok_or_else(|| "Unterminated Radiance HDR header".to_owned())?;
        if line.is_empty() {
            break;
        }
        if let Some(format) = line.strip_prefix("FORMAT=") {
            if format.trim() != "32-bit_rle_rgbe" {
                return Err("Only the Radiance RGBE format is supported".to_owned());
            }
            rgbe_format = true;
        }
        if let Some(rest) = line.strip_prefix("EXPOSURE=") {
            let val = rest.trim().parse::<f64>()
                .map_err(|_| "Invalid HDRI exposure".to_owned())?;
            header_exposure *= val;
            if !header_exposure.is_finite() || header_exposure <= 0.0 {
                return Err("Invalid HDRI exposure".to_owned());
            }
        }
    }
    if !rgbe_format {
        return Err("Missing Radiance RGBE format".to_owned());
    }
    let res = read_ascii_line(bytes, &mut cursor)
        .ok_or_else(|| "Missing Radiance HDR resolution line".to_owned())?;
    let parts: Vec<&str> = res.split_whitespace().collect();
    if parts.len() != 4 {
        return Err("Invalid Radiance HDR resolution".to_owned());
    }
    let flip_y = match parts[0] {
        "-Y" => false,
        "+Y" => true,
        _ => return Err("Unsupported Radiance HDR Y axis".to_owned()),
    };
    let h: usize = parts[1]
        .parse()
        .map_err(|_| "Invalid Radiance HDR height".to_owned())?;
    let flip_x = match parts[2] {
        "+X" => false,
        "-X" => true,
        _ => return Err("Unsupported Radiance HDR X axis".to_owned()),
    };
    let w: usize = parts[3]
        .parse()
        .map_err(|_| "Invalid Radiance HDR width".to_owned())?;
    let count = checked_pixels(w, h)?;
    if w > 32767 {
        return Err("Unsupported Radiance HDR scanline width".to_owned());
    }
    let inv_exp = header_exposure.recip();
    if !inv_exp.is_finite() {
        return Err("Invalid HDRI exposure".to_owned());
    }
    let mut scanline = vec![[0u8; 4]; w];
    let mut pixels = vec![[0.0f32; 3]; count];
    for sy in 0..h {
        decode_radiance_scanline(bytes, &mut cursor, w, &mut scanline)?;
        let dy = if flip_y { h - 1 - sy } else { sy };
        for (sx, &[r, g, b, e]) in scanline.iter().enumerate().take(w) {
            let dx = if flip_x { w - 1 - sx } else { sx };
            let rgb = if e == 0 {
                [0.0, 0.0, 0.0]
            } else {
                let scale = 2.0f64.powi(e as i32 - 136) * inv_exp;
                let channel = |c: u8| if c == 0 { 0.0 } else {
                    (f64::from(c) * scale).clamp(0.0, 500.0) as f32
                };
                [channel(r), channel(g), channel(b)]
            };
            pixels[dy * w + dx] = rgb;
        }
    }
    Ok((w, h, pixels))
}

/// Decodes a color Portable FloatMap (`.pfm`, magic `PF`) image buffer into linear RGB float pixels.
fn decode_pfm(bytes: &[u8]) -> Result<(usize, usize, Vec<[f32; 3]>), String> {
    let mut cursor = 0usize;
    let magic = read_ascii_line(bytes, &mut cursor)
        .ok_or_else(|| "Missing PFM magic".to_owned())?;
    if magic.trim() != "PF" {
        return Err("Only color PF .pfm files are supported".to_owned());
    }
    let dims = read_ascii_line(bytes, &mut cursor)
        .ok_or_else(|| "Missing PFM dimensions".to_owned())?;
    let mut it = dims.split_whitespace();
    let w: usize = it
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "Invalid PFM width".to_owned())?;
    let h: usize = it
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| "Invalid PFM height".to_owned())?;
    if it.next().is_some() {
        return Err("Invalid PFM resolution".to_owned());
    }
    let count = checked_pixels(w, h)?;
    let scale_line = read_ascii_line(bytes, &mut cursor)
        .ok_or_else(|| "Missing PFM scale line".to_owned())?;
    let scale_val: f32 = scale_line
        .trim()
        .parse()
        .map_err(|_| "Invalid PFM scale".to_owned())?;
    if !scale_val.is_finite() || scale_val == 0.0 {
        return Err(format!("Invalid PFM scale value: {scale_val}"));
    }
    let little_endian = scale_val < 0.0;
    let scale = scale_val.abs();
    let expected_bytes = count * 12;
    if cursor + expected_bytes > bytes.len() {
        return Err("Unexpected EOF in PFM pixel data".to_owned());
    }
    let mut pixels = vec![[0.0f32; 3]; count];
    for sy in 0..h {
        // PFM stores scanlines bottom-to-top; equirectangular expects zenith at y = 0.
        let dy = h - 1 - sy;
        for sx in 0..w {
            let off = cursor + (sy * w + sx) * 12;
            let read_f = |o: usize| -> f32 {
                let arr = [bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]];
                let v = if little_endian {
                    f32::from_le_bytes(arr)
                } else {
                    f32::from_be_bytes(arr)
                };
                if v.is_finite() {
                    (v * scale).clamp(0.0, 500.0)
                } else {
                    0.0
                }
            };
            pixels[dy * w + sx] = [read_f(off), read_f(off + 4), read_f(off + 8)];
        }
    }
    Ok((w, h, pixels))
}

/// Source texels overlapping each destination axis interval. Integer endpoints
/// keep even non-divisible grids exact. Latitude weights integrate solid angle.
fn axis_coverage(src_size: usize, dst_size: usize, latitude: bool) -> Vec<Vec<(usize, f64)>> {
    let extent = (src_size * dst_size) as f64;
    (0..dst_size).map(|dst| {
        let start = dst * src_size;
        let end = (dst + 1) * src_size;
        let mut span: Vec<_> = (start / dst_size..end.div_ceil(dst_size))
            .map(|src| {
                let lo = start.max(src * dst_size);
                let hi = end.min((src + 1) * dst_size);
                let weight = if latitude {
                    let theta = |p: usize| std::f64::consts::PI * p as f64 / extent;
                    theta(lo).cos() - theta(hi).cos()
                } else {
                    (hi - lo) as f64
                };
                (src, weight)
            })
            .collect();
        let total: f64 = span.iter().map(|(_, weight)| weight).sum();
        for (_, weight) in &mut span {
            *weight /= total;
        }
        span
    }).collect()
}

/// Integrate piecewise-constant lat-long radiance over destination texel solid
/// angles before any point sampling. At most four destination footprints can
/// overlap a source texel. Do not enlarge small source images during decode.
fn downsample_equirect(
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
) -> (usize, usize, Vec<[f32; 3]>) {
    let w = width.min(ENV_WIDTH as usize);
    let h = height.min(ENV_HEIGHT as usize);
    if (w, h) == (width, height) {
        return (width, height, pixels);
    }
    let x_coverage = axis_coverage(width, w, false);
    let y_coverage = axis_coverage(height, h, true);
    let mut dst = Vec::with_capacity(w * h);
    for y_span in &y_coverage {
        for x_span in &x_coverage {
            let mut sum = [0.0f64; 3];
            for &(sy, wy) in y_span {
                for &(sx, wx) in x_span {
                    let p = pixels[sy * width + sx];
                    let weight = wx * wy;
                    for ch in 0..3 {
                        sum[ch] += f64::from(p[ch]) * weight;
                    }
                }
            }
            dst.push(sum.map(|v| v as f32));
        }
    }
    (w, h, dst)
}

/// Decoded local IBL preview. The renderer never stores a path or opens a file.
/// Supplements environment reflections and diffuse IBL; the studio's direct
/// lights, their shadow maps and the visible backdrop remain built-in.
pub struct ExternalHdri {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 3]>,
}

impl ExternalHdri {
    /// Explicit host/chooser action only. Limit input and decoded image to a
    /// 128 MiB file and 8 MP color image. Errors contain no local path.
    /// Supports Y-major Radiance RGBE (raw or adaptive RLE) and RGB PFM.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        use std::io::Read;
        let meta = std::fs::metadata(path)
            .map_err(|_| "Could not read selected HDRI".to_owned())?;
        if !meta.is_file() || meta.len() > MAX_HDRI_BYTES {
            return Err("Select a regular HDRI file no larger than 128 MiB".to_owned());
        }
        let file = std::fs::File::open(path)
            .map_err(|_| "Could not open selected HDRI".to_owned())?;
        let opened = file.metadata()
            .map_err(|_| "Could not inspect selected HDRI".to_owned())?;
        if !opened.is_file() || opened.len() > MAX_HDRI_BYTES {
            return Err("Select a regular HDRI file no larger than 128 MiB".to_owned());
        }
        let mut bytes = Vec::new();
        file.take(MAX_HDRI_BYTES + 1).read_to_end(&mut bytes)
            .map_err(|_| "Could not read selected HDRI".to_owned())?;
        if bytes.len() as u64 > MAX_HDRI_BYTES {
            return Err("HDRI file exceeds the 128 MiB preview limit".to_owned());
        }
        let (width, height, pixels) = if bytes.starts_with(b"#?") {
            decode_radiance_hdr(&bytes)?
        } else if bytes.starts_with(b"PF") {
            decode_pfm(&bytes)?
        } else {
            return Err("Unsupported HDRI format (expected Radiance RGBE or color PFM)".to_owned());
        };
        drop(bytes);
        // Preserve narrow highlights from the selected image once, rather than
        // point-sampling high-resolution input on every preview update.
        let (width, height, pixels) = downsample_equirect(width, height, pixels);
        Ok(Self { width, height, pixels })
    }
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
    prefilter_equirect_mips(&base, w0, h0)
}

/// Prefilter a selected decoded preview image without further file reads.
pub fn build_hdri_ibl_mips(
    image: &ExternalHdri,
    rotation_deg: f32,
    exposure: f32,
) -> Vec<Vec<u8>> {
    let (src_w, src_h, src) = (image.width, image.height, &image.pixels);
    let w0 = ENV_WIDTH as usize;
    let h0 = ENV_HEIGHT as usize;
    let rot_u = if rotation_deg.is_finite() {
        rotation_deg.rem_euclid(360.0) / 360.0
    } else {
        0.0
    };
    let exp_mul = if exposure.is_finite() {
        exposure.clamp(0.1, 8.0)
    } else {
        1.0
    };
    let mut base = Vec::with_capacity(w0 * h0);
    for y in 0..h0 {
        let v = (y as f32 + 0.5) / h0 as f32;
        for x in 0..w0 {
            let u = ((x as f32 + 0.5) / w0 as f32 + rot_u).rem_euclid(1.0);
            // Rotation is a periodic azimuth shift. Sample in UV directly so
            // canonical texel centers remain exact, including the polar rows.
            let s = sample_equirect_uv(src, src_w, src_h, u, v);
            base.push([
                (s[0] * exp_mul).clamp(0.0, 120.0),
                (s[1] * exp_mul).clamp(0.0, 120.0),
                (s[2] * exp_mul).clamp(0.0, 120.0),
            ]);
        }
    }
    prefilter_equirect_mips(&base, w0, h0)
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

    fn write_rle_channel(out: &mut Vec<u8>, vals: &[u8]) {
        let mut i = 0;
        while i < vals.len() {
            let chunk = (vals.len() - i).min(127);
            out.push(chunk as u8);
            out.extend_from_slice(&vals[i..i + chunk]);
            i += chunk;
        }
    }

    fn encode_rgbe(rgb: [f32; 3]) -> [u8; 4] {
        let v = rgb[0].max(rgb[1]).max(rgb[2]);
        if v < 1e-32 {
            return [0, 0, 0, 0];
        }
        let exp = v.log2().floor() as i32 + 1;
        let scale = 2.0f32.powi(-exp) * 256.0;
        [
            (rgb[0] * scale).clamp(0.0, 255.0) as u8,
            (rgb[1] * scale).clamp(0.0, 255.0) as u8,
            (rgb[2] * scale).clamp(0.0, 255.0) as u8,
            (exp + 128).clamp(0, 255) as u8,
        ]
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
                for px in bytes.as_chunks::<8>().0 {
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
    fn decodes_uncompressed_and_rle_radiance_hdr_and_prefilters() {
        let (w, h) = (16usize, 8usize);
        let mut raw = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
        let mut rle = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
        for y in 0..h {
            let mut ch = [vec![0u8; w], vec![0u8; w], vec![0u8; w], vec![0u8; w]];
            for x in 0..w {
                let rgb = if x < w / 2 { [2.0, 1.0, 0.5] } else { [0.2, 0.4, 1.5] };
                let p = encode_rgbe(rgb);
                raw.extend_from_slice(&p);
                for (channel, &value) in ch.iter_mut().zip(&p) {
                    channel[x] = value;
                }
                let _ = y;
            }
            rle.extend_from_slice(&[2, 2, (w >> 8) as u8, (w & 0xff) as u8]);
            for channel in &ch {
                write_rle_channel(&mut rle, channel);
            }
        }
        let (rw, rh, rp) = decode_radiance_hdr(&raw).unwrap();
        let (ew, eh, ep) = decode_radiance_hdr(&rle).unwrap();
        assert_eq!((rw, rh), (w, h));
        assert_eq!((ew, eh), (w, h));
        for (a, b) in rp.iter().zip(&ep) {
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 1e-4);
            }
        }
        assert!(rp[0][0] > 1.8 && rp[w - 1][2] > 1.3);

        let tmp = std::env::temp_dir().join(format!("reachin_test_studio_rle_{}.hdr", std::process::id()));
        std::fs::write(&tmp, &rle).unwrap();
        let image = ExternalHdri::load(&tmp).unwrap();
        let m0 = build_hdri_ibl_mips(&image, 0.0, 1.0);
        let m180 = build_hdri_ibl_mips(&image, 180.0, 1.0);
        let m2x = build_hdri_ibl_mips(&image, 0.0, 2.0);
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(m0.len(), ENV_MIPS as usize);
        assert_ne!(m0[0], m180[0], "180 deg rotation should shift environment map");
        assert_ne!(m0[0], m2x[0], "exposure multiplier should alter environment map");
    }

    #[test]
    fn decodes_pfm_hdri_and_falls_back_on_missing_file() {
        let mut pfm = b"PF\n4 2\n-1.0\n".to_vec();
        for y in 0..2 {
            for _x in 0..4 {
                let rgb = if y == 0 { [0.2f32, 0.3, 0.4] } else { [3.0f32, 2.5, 2.0] };
                for c in rgb {
                    pfm.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        let (w, h, px) = decode_pfm(&pfm).unwrap();
        assert_eq!((w, h), (4, 2));
        // Bottom row (y=1 in PFM) flips to zenith (row 0 in equirect).
        assert!(px[0][0] > 2.5 && px[w][0] < 0.5);

        // Missing selection is a load failure, handled by the host's local
        // selection state; the renderer itself does not read files.
        let missing = std::env::temp_dir().join(format!("reachin_missing_hdri_{}.pfm", std::process::id()));
        assert!(ExternalHdri::load(&missing).is_err());
    }


    fn energy(pixels: &[[f32; 3]], w: usize, h: usize) -> [f64; 3] {
        let mut sum = [0.0; 3];
        for (y, row) in pixels.chunks_exact(w).enumerate() {
            let theta = |i: usize| std::f64::consts::PI * i as f64 / h as f64;
            let weight = (theta(y).cos() - theta(y + 1).cos()) / w as f64;
            for p in row {
                for ch in 0..3 {
                    sum[ch] += f64::from(p[ch]) * weight;
                }
            }
        }
        sum
    }

    fn assert_energy_close(actual: [f64; 3], expected: [f64; 3], relative: f64) {
        for ch in 0..3 {
            let tolerance = expected[ch].abs() * relative + 1e-12;
            assert!((actual[ch] - expected[ch]).abs() <= tolerance,
                "channel {ch}: energy {:?}, expected {:?}", actual, expected);
        }
    }

    fn unpack_base(mips: &[Vec<u8>]) -> Vec<[f32; 3]> {
        mips[0].as_chunks::<8>().0.iter().map(|px| {
            std::array::from_fn(|i| f16_to_f32(u16::from_le_bytes([px[2*i], px[2*i+1]])))
        }).collect()
    }

    #[test]
    fn downsampling_preserves_constant_and_energy_for_odd_grids() {
        let (w, h) = (1031usize, 517usize);
        let constant = [0.125, 0.5, 2.0];
        let (dw, dh, uniform) = downsample_equirect(w, h, vec![constant; w*h]);
        assert_eq!((dw, dh), (ENV_WIDTH as usize, ENV_HEIGHT as usize));
        assert!(uniform.iter().all(|p| *p == constant));

        let mut sparse = vec![[0.0; 3]; w*h];
        for (x, y, rgb) in [(17, 13, [64., 32., 16.]), (18, 13, [13., 27., 4.]),
                             (882, 511, [8., 12., 51.]), (1030, 516, [2., 64., 17.])] {
            sparse[y*w+x] = rgb;
        }
        let original = energy(&sparse, w, h);
        let (_, _, filtered) = downsample_equirect(w, h, sparse);
        assert_energy_close(energy(&filtered, dw, dh), original, 1e-6);
        assert!(filtered.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));

        let small = [[4., 1., 0.], [0.; 3], [0.; 3], [0.; 3]].repeat(2);
        let (sw, sh, retained) = downsample_equirect(4, 2, small.clone());
        assert_eq!((sw, sh, retained.clone()), (4, 2, small));
        let image = ExternalHdri { width: sw, height: sh, pixels: retained };
        let smooth = unpack_base(&build_hdri_ibl_mips(&image, 0., 1.));
        assert!(smooth.iter().any(|p| p[0] > 0.0 && p[0] < 4.0));
        assert!(smooth.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));
    }

    #[test]
    fn tiny_valid_hdr_highlights_survive_preview_and_rotation() {
        let (w, h) = (1024usize, 512usize);
        let mut file = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
        let start = file.len();
        file.resize(start + w*h*4, 0);
        // Tiny lights on either side of a target-cell boundary and at both
        // poles. All lie between the former target-center samples.
        for (x, y, rgb) in [(0, 0, [64., 32., 16.]), (3, 256, [64., 16., 8.]),
                             (4, 259, [16., 64., 32.]), (1023, 511, [32., 8., 64.])] {
            let offset = start + (y*w+x)*4;
            file[offset..offset+4].copy_from_slice(&encode_rgbe(rgb));
        }
        let (_, _, original) = decode_radiance_hdr(&file).unwrap();
        let (dw, dh) = (ENV_WIDTH as usize, ENV_HEIGHT as usize);
        let old_peak = (0..dh).flat_map(|y| (0..dw).map(move |x| (x,y)))
            .flat_map(|(x,y)| {
                let dir = dir_from_uv((x as f32 + 0.5)/dw as f32, (y as f32 + 0.5)/dh as f32);
                sample_equirect_bilinear(&original, w, h, dir)
            })
            .fold(0.0f32, f32::max);
        assert_eq!(old_peak, 0.0, "former point sampling misses every light");

        let path = std::env::temp_dir().join(format!("reachin_tiny_valid_hdr_{}.hdr", std::process::id()));
        std::fs::write(&path, &file).unwrap();
        let image = ExternalHdri::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!((image.width, image.height), (dw, dh));
        let source_energy = energy(&original, w, h);
        let reduced_energy = energy(&image.pixels, dw, dh);
        assert_energy_close(reduced_energy, source_energy, 1e-6);
        let supported = image.pixels.iter().filter(|p| p.iter().any(|v| *v > 0.0)).count();
        assert_eq!(supported, 4);

        let normal = build_hdri_ibl_mips(&image, 0., 1.);
        let rotated = build_hdri_ibl_mips(&image, 180., 1.);
        let fractional = build_hdri_ibl_mips(&image, 37.25, 1.);
        let exposed = build_hdri_ibl_mips(&image, 0., 2.);
        let normal_px = unpack_base(&normal);
        let rotated_px = unpack_base(&rotated);
        let fractional_px = unpack_base(&fractional);
        let exposed_px = unpack_base(&exposed);
        for y in 0..dh {
            for x in 0..dw {
                assert_eq!(rotated_px[y*dw+x], normal_px[y*dw+(x+dw/2)%dw]);
            }
        }
        assert_energy_close(energy(&normal_px, dw, dh), source_energy, 0.002);
        assert_energy_close(energy(&fractional_px, dw, dh), source_energy, 0.002);
        assert_energy_close(energy(&exposed_px, dw, dh), source_energy.map(|v| v*2.), 0.002);
        for p in fractional_px.iter().chain(&exposed_px) {
            assert!(p.iter().all(|v| v.is_finite() && *v >= 0.0));
        }
        println!("former peak {old_peak}, supported texels {supported}, solid-angle RGB energy {source_energy:?} -> {reduced_energy:?}");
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
