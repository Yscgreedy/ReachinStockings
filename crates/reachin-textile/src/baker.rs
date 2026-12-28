use std::f32::consts::TAU;

use reachin_core::strain::{Reference, Strain};

use crate::craft_regions::reinforcement_weights;
use reachin_core::{
    GarmentCutTemplate, NormalConvention, OpenPbrSurface, PatternType, Recipe, WeaveType,
};

/// Raw RGBA8 baked texture image.
#[derive(Debug, Clone)]
pub struct BakedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Maximum side length of the optional RGB8 optical footprint (3 MiB raw).
pub const MAX_OPTICS_V1_RESOLUTION: u32 = 1024;

/// RGB8 linear optical footprint: dynamic coverage, covered transmission, static-only opacity.
#[derive(Debug, Clone)]
pub struct BakedOpticsV1 {
    pub width: u32,
    pub height: u32,
    pub pixels_rgb: Vec<u8>,
}

/// Complete Macro + Micro PBR/NPR baked texture set.
#[derive(Debug, Clone)]
pub struct BakedTextureSet {
    pub base_color: BakedImage,
    pub normal: BakedImage,
    pub orm: BakedImage,
    pub denier_stretch_alpha: BakedImage,
    pub micro_detail_normal: BakedImage,
    /// Linear RG8 double-angle moment, B atlas coverage, A opaque. Same UV as micro normals.
    pub micro_knit_axis: Option<BakedImage>,
    /// 8-bit RGBA skin-culling mask (R=G=B=occlusion coverage, A=255).
    pub body_occlusion_mask: BakedImage,
    /// 16-bit grayscale height/displacement buffer (`displacement_width * displacement_height`).
    pub displacement_u16: Vec<u16>,
    pub displacement_width: u32,
    pub displacement_height: u32,
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn to_u16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}

#[inline]
fn linear_to_srgb(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
pub(crate) fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Periodic dye and twist variation in garment UVs. Integer circumferential
/// frequencies keep the front join continuous even at fractional weave scales.
fn yarn_grain(u: f32, v: f32) -> f32 {
    let drift = (TAU * (3.0 * u + 2.0 * v)).sin();
    0.5 * (TAU * (17.0 * u + v) + drift).sin()
        + 0.3 * (TAU * (41.0 * u - 5.0 * v) + 1.7 * drift).sin()
        + 0.2 * (TAU * (2.0 * u + 67.0 * v) + drift).sin()
}

#[derive(Clone, Copy)]
struct Fit {
    stretch: f32,
    local: Option<(Reference, Strain)>,
    response: Option<[f32; 2]>,
    winding:[f32;4],
}

#[cfg(test)]
impl Fit {
    fn legacy(stretch: f32) -> Self {
        Self {
            stretch,
            local: None,
            response: None,
            winding:[0.;4],
        }
    }
}

/// Tangent slopes, optical mass per covered area, coverage, displacement and loop moment.
fn eval_micro_weave(
    weave: WeaveType,
    u: f32,
    v: f32,
    tile_scale: f32,
    fit: Fit,
    resolution: u32,
    grain: f32,
) -> (f32, f32, f32, f32, f32, [f32; 3]) {
    let stretch = fit.stretch;
    match weave {
        WeaveType::PlainSheerNylon | WeaveType::MicroRib => {
            let ribbed = weave == WeaveType::MicroRib;
            let base_cols = (tile_scale * if ribbed { 0.85 } else { 1.0 }).round() * 5.0;
            let base_rows = (tile_scale * 12.0).round();
            let ([columns, rows], opening) = fit
                .local
                .map_or(([base_cols, base_rows], stretch), |(reference, s)| {
                    let opening = fit.response.map_or_else(|| s.opening(), |[_, bias]| {
                        (s.area.sqrt() * s.hoop / s.axial * (1. + 0.25 * bias)).clamp(0.75, 2.75)
                    });
                    (reference.frequency, opening)
                });
            let load=fit.response.map_or(0.,|r|r[0]);
            let stitch = reachin_core::knit::atlas().sample_loaded(
                [u * columns + 0.32 * grain, v * rows - 0.21 * grain],
                opening,
                rows.max(columns) / resolution as f32,
                load,
            );
            let rib = if ribbed {
                if fit.local.is_some() {
                    (u * (columns / 5.).round() * TAU).sin_cos()
                } else {
                    (u * (tile_scale * 0.85).round() * TAU).sin_cos()
                }
            } else {
                (0.0, 0.0)
            };
            let relief = 0.58 / stretch.sqrt();
            let mut coverage=stitch.coverage;
            if fit.winding[0]>0. {
                let mean=reachin_core::knit::atlas().sample_loaded([0.5;2],opening,1.,load).coverage;
                coverage=(coverage*(-(-fit.winding[0]/stretch).exp_m1())/mean).min(1.);
            }
            let slopes = [
                relief * stitch.normal[0] + 0.25 * rib.0,
                relief * stitch.normal[1],
            ];
            let [nx, ny] = fit.local.map_or(slopes, |(_, s)| {
                let (sn,cs)=fit.winding[2].sin_cos();
                let [x,y]=slopes;
                s.slope([cs*x-sn*y,sn*x+cs*y])
            });
            (
                nx,
                ny,
                stitch.mass / coverage.max(0.01),
                coverage,
                relief * 0.6 * stitch.height + 0.07 * rib.1,
                [stitch.axis2[0], stitch.axis2[1], stitch.coverage],
            )
        }
        WeaveType::Fishnet => {
            // Use industrial diamond repeat frequency directly; thin cords with local stretch.
            let [sx, sy] = fit
                .local
                .map_or([tile_scale.round().max(4.0), tile_scale.round().max(4.0)], |(r, _)| {
                    [r.frequency[0].round().max(4.0), r.frequency[1].round().max(4.0)]
                });
            let x = u * sx;
            let y = v * sy;
            let a = (x + y).rem_euclid(1.0) - 0.5;
            let b = (x - y).rem_euclid(1.0) - 0.5;
            let width = if fit.winding[0] > 0.0 {
                let phys_cover = (1.0 - (-fit.winding[0] / stretch).exp()).clamp(0.10, 0.85);
                (0.082 * (0.65 + (1.65 - 0.65) * phys_cover) / stretch.clamp(0.75, 2.8).sqrt())
                    .clamp(0.035, 0.22)
            } else {
                0.082 / stretch.clamp(0.75, 2.8).sqrt()
            };
            let cord = |d: f32| 1.0 - smoothstep(width - 0.018, width + 0.018, d.abs());
            let (ra, rb) = (cord(a), cord(b));
            let rope = ra.max(rb);
            let knot = 1.0 - smoothstep(0.085, 0.135, (a * a + b * b).sqrt());
            let sa = (a / width).clamp(-1.0, 1.0) * ra;
            let sb = (b / width).clamp(-1.0, 1.0) * rb;
            let raw_slopes = [
                0.44 * (sa + sb) + 2.0 * (a + b) * knot,
                0.44 * (sa - sb) + 2.0 * (a - b) * knot,
            ];
            let [nx, ny] = fit.local.map_or(raw_slopes, |(_, s)| s.slope(raw_slopes));
            let radius = (a.abs().min(b.abs()) / width).min(1.0);
            let height = 0.24 * rope * (1.0 - 0.6 * radius * radius) + 0.16 * knot;
            (nx, ny, 1.0, rope.max(knot), height, [0.0; 3])
        }
        WeaveType::OpaqueVelvet => {
            let [fx, fy] = fit
                .local
                .map_or([tile_scale.round().max(16.0), tile_scale.round().max(16.0)], |(r, _)| {
                    [r.frequency[0].round().max(16.0), r.frequency[1].round().max(16.0)]
                });
            let (sx, cx) = (u * fx * TAU).sin_cos();
            let (sy, cy) = (v * fy * TAU).sin_cos();
            (0.10 * sx, 0.10 * sy, 1.0, 1.0, 0.03 * (cx + cy), [0.0; 3])
        }
    }
}

/// Evaluates scalloped lace alpha mask and floral relief inside the top welt band (matches stocking.wgsl).
fn eval_lace_mask(u: f32, v: f32, s_end: f32, welt_height: f32) -> (f32, f32) {
    let dist_from_top = s_end - v;
    if dist_from_top < 0.0 || dist_from_top > welt_height {
        return (0.0, 0.0);
    }
    let t = dist_from_top / welt_height.max(0.001); // 0 = top edge, 1 = bottom of welt
    let scallops = (u * 14.0 * TAU).sin().abs();
    let floral = ((u * 28.0 * TAU).sin() * (t * 6.0 * TAU).cos()).abs();
    let picot = (u * 56.0 * TAU).sin().abs() * (1.0 - smoothstep(0.0, 0.14, t));
    let eyelet = smoothstep(0.28, 0.48, floral);
    let edge_cut = 1.0 - smoothstep(0.82 - 0.12 * scallops, 0.96 - 0.08 * scallops, t);
    let solid_band = 1.0 - smoothstep(0.22, 0.34, t);
    let alpha = (solid_band + edge_cut * (0.45 + 0.55 * eyelet)).clamp(0.0, 1.0);
    let relief = (floral * 0.72 + picot * 0.28) * alpha;
    (alpha, relief)
}

#[inline]
fn hash11(p: f32) -> f32 {
    let s = (p * 127.1).sin() * 43_758.547;
    s - s.floor()
}

/// Coverage only on a normalized design plane with unit cuff and scale.
pub fn builtin_design_mask(pattern: PatternType, [u, v]: [f64; 2]) -> f32 {
    eval_pattern(pattern, u as f32, v as f32, 1.0, 1.0).0
}

/// Returns (coverage mask, relief height) in [0, 1].
fn eval_pattern(pattern: PatternType, u: f32, v: f32, s_end: f32, scale: f32) -> (f32, f32) {
    let sc = scale.clamp(0.25, 4.0);
    match pattern {
        PatternType::None => (0.0, 0.0),
        PatternType::TopStripes => {
            // Crisp athletic/JK horizontal stripes near the top cuff.
            let dist = s_end - v;
            let band_top = 0.045 / sc.max(0.5);
            let band_step = 0.032 / sc.max(0.5);
            let band_half = 0.0085 / sc.max(0.5);
            let mut m = 0.0f32;
            for k in 0..3 {
                let center = band_top + k as f32 * band_step;
                let d = (dist - center).abs();
                let s = 1.0 - smoothstep(band_half * 0.75, band_half, d);
                m = m.max(s);
            }
            (m, m * 0.85)
        }
        PatternType::PolkaDot => {
            // Staggered anti-aliased polka dot grid with seamless U wrap.
            let cols = (10.0 * sc).round().max(3.0);
            let rows = (14.0 * sc).round().max(4.0);
            let ry = v * rows;
            let row_idx = ry.floor();
            let stagger = if (row_idx as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let rx = u * cols + stagger;
            let fx = rx.fract() - 0.5;
            let fy = ry.fract() - 0.5;
            let dist = (fx * fx + fy * fy).sqrt();
            let dot = 1.0 - smoothstep(0.16, 0.21, dist);
            (dot, dot * 0.65)
        }
        PatternType::Argyle => {
            // Woven diamond blocks + fine contrasting diagonal stitch lines.
            let cols = (6.0 * sc).round().max(2.0);
            let rows = (9.0 * sc).round().max(3.0);
            let fx = (u * cols).fract() - 0.5;
            let fy = (v * rows).fract() - 0.5;
            let manhattan = fx.abs() + fy.abs();
            let diamond = 1.0 - smoothstep(0.46, 0.50, manhattan);
            let stitch_d = ((fx.abs() + fy.abs()) - 0.48).abs();
            let stitch = 1.0 - smoothstep(0.015, 0.045, stitch_d);
            let mask = (diamond * 0.60 + stitch * 0.90).clamp(0.0, 1.0);
            let relief = (diamond * 0.35 + stitch * 0.85).clamp(0.0, 1.0);
            (mask, relief)
        }
        PatternType::HeartMotif => {
            // Micro jacquard heart motif tiled seamlessly around U.
            let cols = (8.0 * sc).round().max(3.0);
            let rows = (12.0 * sc).round().max(4.0);
            let fx = ((u * cols).fract() - 0.5) * 2.8;
            let fy = ((v * rows).fract() - 0.5) * 2.8 + 0.15;
            // Classic implicit heart curve: (x^2 + y^2 - 1)^3 - x^2 * y^3 <= 0
            let q = fx * fx + fy * fy - 1.0;
            let val = q * q * q - fx * fx * fy * fy * fy;
            let heart = 1.0 - smoothstep(-0.08, 0.08, val);
            (heart, heart * 0.85)
        }
        PatternType::DiamondJacquard => {
            // Tone-on-tone diagonal diamond-dot micro-jacquard lattice (Ref 1).
            let macro_cols = (7.0 * sc).round().max(2.0);
            let macro_rows = (15.0 * sc).round().max(4.0);
            let d1 = ((u * macro_cols + v * macro_rows).fract() - 0.5).abs();
            let d2 = ((u * macro_cols - v * macro_rows).fract() - 0.5).abs();
            let diamond_zone = smoothstep(0.16, 0.28, d1.min(d2));
            let micro_cols = macro_cols * 6.0;
            let micro_rows = macro_rows * 6.0;
            let ry = v * micro_rows;
            let stagger = if (ry.floor() as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let fx = (u * micro_cols + stagger).fract() - 0.5;
            let fy = ry.fract() - 0.5;
            let dot = 1.0 - smoothstep(0.24, 0.38, (fx * fx + fy * fy).sqrt());
            let mask = (diamond_zone * (0.28 + 0.72 * dot)).clamp(0.0, 1.0);
            let relief = (diamond_zone * dot * 0.90).clamp(0.0, 1.0);
            (mask, relief)
        }
        PatternType::EyeletLace => {
            // Fine full-leg openwork eyelet lace with ribs, floral medallions & gossamer bridges (Ref 2).
            let cols = (22.0 * sc).round().max(6.0);
            let rows = (48.0 * sc).round().max(12.0);
            let gx = u * cols;
            let gy = v * rows;
            let stagger = if (gy.floor() as i32) % 2 == 0 { 0.0 } else { 0.5 };
            let fx = (gx + stagger).fract() - 0.5;
            let fy = gy.fract() - 0.5;

            let wave_u = (v * rows * TAU + (u * cols * 0.5 * TAU).sin() * 0.85).sin() * 0.07;
            let rib_d = ((gx + wave_u).fract() - 0.5).abs();
            let main_rib = 1.0 - smoothstep(0.055, 0.145, rib_d);

            let c1 = ((gx + gy).fract() - 0.5).abs();
            let c2 = ((gx - gy).fract() - 0.5).abs();
            let diag_mesh = (1.0 - smoothstep(0.045, 0.115, c1.min(c2))) * 0.85;

            let r = (fx * fx + fy * fy).sqrt();
            let ang = fy.atan2(fx);
            let petal = 0.25 + 0.05 * (ang * 6.0).cos();
            let ring = 1.0 - smoothstep(0.035, 0.088, (r - petal).abs());
            let bud = 1.0 - smoothstep(0.040, 0.085, r);
            let eyelet_void = 1.0 - smoothstep(0.10, 0.18, r);

            let threads = (main_rib * 0.92 + diag_mesh + ring * 0.88 + bud * 0.62).clamp(0.0, 1.0);
            let coverage = (threads * (1.0 - 0.84 * eyelet_void * (1.0 - bud))).clamp(0.0, 1.0);
            let relief = (main_rib * 0.78 + ring * 0.92 + bud * 0.85 + diag_mesh * 0.42).clamp(0.0, 1.0);
            (coverage, relief)
        }
    }
}

/// Evaluates deterministic vertical snapped-wale runs / ladders.
/// Returns `(ladder_open, rung_mask, edge_gather, nx_offset)`.
fn eval_damage_runs(
    u: f32,
    v: f32,
    s_start: f32,
    s_end: f32,
    intensity: f32,
    seed: u32,
) -> (f32, f32, f32, f32) {
    if intensity <= 0.001 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let count = (1.0 + intensity * 5.0).round() as usize;
    let seed_f = seed as f32;
    let mut ladder_open = 0.0f32;
    let mut rung_mask = 0.0f32;
    let mut edge_gather = 0.0f32;
    let mut nx_offset = 0.0f32;

    for k in 0..count {
        let kf = k as f32;
        let u0 = hash11(kf * 13.7 + seed_f * 3.17);
        let span_min = s_start + 0.03;
        let span_max = (s_end - 0.03).max(span_min + 0.05);
        let total_span = span_max - span_min;
        let run_len = total_span * (0.28 + 0.56 * hash11(kf * 7.3 + seed_f * 5.1) * (0.5 + 0.5 * intensity));
        let v_center = span_min + total_span * (0.15 + 0.70 * hash11(kf * 19.1 + seed_f * 1.9));
        let v0 = (v_center - run_len * 0.5).max(span_min);
        let v1 = (v_center + run_len * 0.5).min(span_max);
        if v < v0 || v > v1 {
            continue;
        }

        let tip_in = smoothstep(v0, v0 + 0.035, v);
        let tip_out = 1.0 - smoothstep(v1 - 0.035, v1, v);
        let tip_taper = (tip_in * tip_out).max(0.0);

        let mut du = (u - u0 + 0.5).rem_euclid(1.0) - 0.5;
        // Slight organic wobble along the run.
        du += (v * 37.0 + kf * 2.1 + seed_f).sin() * 0.0022;
        let abs_du = du.abs();
        let half_w = (0.004 + 0.011 * intensity) * (0.35 + 0.65 * tip_taper);
        let open = (1.0 - smoothstep(half_w * 0.55, half_w, abs_du)) * tip_taper;
        let gather = (smoothstep(half_w * 0.5, half_w * 1.05, abs_du)
            * (1.0 - smoothstep(half_w * 1.05, half_w * 2.4, abs_du)))
            * tip_taper;

        if open > ladder_open {
            ladder_open = open;
            let rung_wave = ((v * 230.0 + kf * 1.7 + seed_f * 0.3).sin() * 0.5 + 0.5).powi(3);
            rung_mask = open * rung_wave;
        }
        if gather > edge_gather {
            edge_gather = gather;
            nx_offset = (if du < 0.0 { -1.0 } else { 1.0 }) * gather * 0.32;
        }
    }

    (ladder_open, rung_mask, edge_gather, nx_offset)
}

/// Bake deterministic Macro (1K–4K) and seamless Micro (256–512) texture maps matching `Recipe`.
pub fn bake_textile_maps(recipe: &Recipe) -> BakedTextureSet {
    bake_textile_maps_with_stretch(recipe, |v| 1.08 + 0.72 * smoothstep(0.18, 0.80, v))
}

/// The supplied stretch profile is the garment at rest, before the fit adjustment.
pub fn bake_textile_maps_with_stretch(
    recipe: &Recipe,
    stretch_at: impl Fn(f32) -> f32,
) -> BakedTextureSet {
    bake_textile_maps_inner::<false>(recipe, stretch_at, &mut [], |_, _| {}, reinforcement_weights, None, None, None)
}

/// CPU coupon: the entire covered rectangle represents one relaxed chart.
/// This explicit mapping must not be inferred for arbitrary garment UVs.
pub fn bake_damage_swatch(
    recipe: &Recipe,
    stretch_at: impl Fn(f32) -> f32,
    field: &reachin_core::damage::Field<'_>,
) -> Result<(BakedTextureSet, BakedOpticsV1), String> {
    let size = recipe.export.macro_resolution.max(256);
    if size > MAX_OPTICS_V1_RESOLUTION {
        return Err("damage swatch exceeds Optics V1 resolution".into());
    }
    let mut pixels_rgb = vec![0; (size * size * 3) as usize];
    let maps = bake_textile_maps_inner::<true>(
        recipe, stretch_at, &mut pixels_rgb, |_, _| {}, reinforcement_weights, None, Some(field), None,
    );
    Ok((maps, BakedOpticsV1 { width: size, height: size, pixels_rgb }))
}

/// Bake the legacy maps and an optional downstream optical footprint from the same texel samples.
pub fn bake_textile_maps_with_optics_v1(
    recipe: &Recipe,
    stretch_at: impl Fn(f32) -> f32,
) -> Result<(BakedTextureSet, BakedOpticsV1), String> {
    bake_with_field(recipe, stretch_at, |_, _| {}, true)
        .map(|(maps, optics)| (maps, optics.unwrap()))
}

/// Row zero corresponds to V=1. Zero area denotes a missing material chart.
pub fn bake_with_field(
    recipe: &Recipe,
    stretch_at: impl Fn(f32) -> f32,
    row: impl Fn(usize, &mut [Strain]),
    optics: bool,
) -> Result<(BakedTextureSet, Option<BakedOpticsV1>), String> {
    bake_with_field_and_dye(recipe, stretch_at, row, optics, None)
}

/// Premultiplied linear Rec.709 dye and its independent blend weight, in
/// production macro texture row order. It is not garment opacity.
pub struct DyeRaster {
    size: u32,
    pixels: Vec<[f64; 4]>,
}

impl DyeRaster {
    pub fn new(size: u32, pixels: Vec<[f64; 4]>) -> Result<Self, String> {
        if !(256..=1024).contains(&size) || pixels.len() != (size * size) as usize
            || pixels.iter().any(|&[r, g, b, a]| {
                !(0.0..=1.0).contains(&a)
                    || [r, g, b].into_iter().any(|v| !(0.0..=a + 8.0 * f64::EPSILON).contains(&v))
            })
        {
            return Err("invalid premultiplied linear dye raster".into());
        }
        Ok(Self { size, pixels })
    }
}

/// Apply dye on the yarn's linear color immediately before sRGB encoding.
/// Alpha, optical footprint, normal, ORM and geometry follow the old path.
pub fn bake_with_field_and_dye(
    recipe: &Recipe,
    stretch_at: impl Fn(f32) -> f32,
    row: impl Fn(usize, &mut [Strain]),
    optics: bool,
    dye: Option<&DyeRaster>,
) -> Result<(BakedTextureSet, Option<BakedOpticsV1>), String> {
    if dye.is_some_and(|raster| raster.size != recipe.export.macro_resolution.clamp(256, 4096)) {
        return Err("dye raster does not match the production macro grid".into());
    }
    if !optics {
        return Ok((
            bake_textile_maps_inner::<false>(recipe, stretch_at, &mut [], row, reinforcement_weights, dye, None, None),
            None,
        ));
    }
    if recipe.export.macro_resolution > MAX_OPTICS_V1_RESOLUTION {
        return Err(format!(
            "Optics V1 requires a macro resolution <= {MAX_OPTICS_V1_RESOLUTION}"
        ));
    }
    let size = recipe.export.macro_resolution.max(256);
    let mut pixels_rgb = vec![0; (size * size * 3) as usize];
    let maps = bake_textile_maps_inner::<true>(recipe, stretch_at, &mut pixels_rgb, row, reinforcement_weights, dye, None, None);
    Ok((
        maps,
        Some(BakedOpticsV1 {
            width: size,
            height: size,
            pixels_rgb,
        }),
    ))
}

/// Chart-resolved edit of one production macro texel. Values are the
/// existing nominal CPU damage proxies; normal delta is evaluated on the
/// same authored chart in production texel directions.
#[derive(Clone, Copy, Debug)]
pub struct DamagePixel {
    pub sample: reachin_core::damage::Sample,
    pub normal_delta: [f32; 2],
}

pub fn damage_height_signal(d: reachin_core::damage::Sample) -> f32 {
    d.raised + 0.55 * d.gather + 0.25 * d.rung - 0.86 * d.opening.max(d.material_loss)
}

/// Sparse bounded texel delivery. Source binding and UV uniqueness are the
/// exporter's responsibility; the baker checks the grid and proxy ranges.
pub struct DamageRaster {
    size: u32,
    pixels: Vec<(usize, DamagePixel)>,
}

impl DamageRaster {
    pub fn new(size: u32, pixels: Vec<(usize, DamagePixel)>) -> Result<Self, String> {
        if !(256..=MAX_OPTICS_V1_RESOLUTION).contains(&size)
            || pixels.len() > (size * size) as usize
            || pixels.windows(2).any(|w| w[0].0 >= w[1].0)
            || pixels.iter().any(|(i, pixel)| {
                let d = pixel.sample;
                *i >= (size * size) as usize
                    || [d.opening, d.material_loss, d.gather, d.raised, d.rung]
                        .into_iter().any(|v| !(0.0..=1.0).contains(&v))
                    || pixel.normal_delta.iter().any(|v| !(-4.0..=4.0).contains(v))
            })
        {
            return Err("invalid sparse production damage raster".into());
        }
        Ok(Self { size, pixels })
    }

    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.pixels.iter().map(|(i, _)| *i)
    }

    fn at(&self, i: usize) -> Option<DamagePixel> {
        self.pixels.binary_search_by_key(&i, |(index, _)| *index)
            .ok().map(|index| self.pixels[index].1)
    }
}

/// Actual selected-leg strain bake with opt-in, independently chart-resolved
/// sparse damage samples. Never infer this raster from arbitrary mesh UVs.
pub fn bake_with_field_and_damage(
    recipe: &Recipe,
    stretch_at: impl Fn(f32) -> f32,
    row: impl Fn(usize, &mut [Strain]),
    damage: &DamageRaster,
) -> Result<(BakedTextureSet, BakedOpticsV1), String> {
    if !recipe.export.optics_v1 || damage.size != recipe.export.macro_resolution
        || recipe.export.macro_resolution < 256
        || recipe.export.macro_resolution > MAX_OPTICS_V1_RESOLUTION
    {
        return Err("damage raster requires the exact supported production optics grid".into());
    }
    let size = damage.size;
    let mut pixels_rgb = vec![0; (size * size * 3) as usize];
    let maps = bake_textile_maps_inner::<true>(
        recipe, stretch_at, &mut pixels_rgb, row, reinforcement_weights, None, None, Some(damage),
    );
    Ok((maps, BakedOpticsV1 { width: size, height: size, pixels_rgb }))
}

fn optics_v1_pixel(coverage: f32, alpha: f32, static_only: bool) -> [u8; 3] {
    if static_only || alpha > coverage {
        // Legacy artwork overrides do not provide an independently defined
        // coverage and optical thickness; keep only their static opacity.
        [0, 0, to_u8(alpha)]
    } else {
        [to_u8(coverage), to_u8(coverage - alpha), 0]
    }
}

fn bake_textile_maps_inner<const OPTICS_V1: bool>(
    recipe: &Recipe,
    stretch_at: impl Fn(f32) -> f32,
    optics: &mut [u8],
    row: impl Fn(usize, &mut [Strain]),
    reinforcement: impl Fn(f32, f32, [bool; 2]) -> [f32; 2],
    dye: Option<&DyeRaster>,
    damage: Option<&reachin_core::damage::Field<'_>>,
    damage_raster: Option<&DamageRaster>,
) -> BakedTextureSet {
    let size = recipe.export.macro_resolution.clamp(256, 4096);
    let micro_size = recipe.export.micro_resolution.clamp(64, 1024);
    let flip_y = matches!(recipe.export.normal_convention, NormalConvention::DirectX);

    let len = (size * size * 4) as usize;
    let mut base_color = vec![0u8; len];
    let mut normal = vec![0u8; len];
    let mut orm = vec![0u8; len];
    let mut dsa = vec![0u8; len];
    let mut body_occ = vec![0u8; len];
    let mut displacement_u16 = vec![32768u16; (size * size) as usize];

    let sil = &recipe.silhouette;
    let tex = &recipe.textile;
    let variation = tex.roughness_variation();
    let pbr = OpenPbrSurface::from_recipe(recipe);
    let contrast_tint = tex.motif_dye();
    let top = tex.top_color.unwrap_or(pbr.base_color);
    let [s_start, s_end] = sil.coverage_bounds();
    let has_welt = sil.has_welt();

    let reference = Reference::from_recipe(recipe);
    let loads = recipe.industrial.effective_tension_profile().and_then(|t| t.table());
    let opt = recipe.industrial.optical_profile();
    let table = {
        let t = reachin_core::covered::Table::from_spec(&recipe.industrial);
        (t.0[0][0] > 0.0).then_some(t)
    };
    let mut strains = vec![Strain::default(); size as usize];
    for y in 0..size {
        if reference.is_some() {
            row(y as usize, &mut strains);
        }
        // v = 1 at top row (y=0), v = 0 at bottom (y=size-1) for standard UV orientation.
        let v = 1.0 - (y as f32 + 0.5) / size as f32;
        let t = smoothstep(s_start, s_end, v);
        let base_yarn: [f32; 3] =
            std::array::from_fn(|i| pbr.base_color[i] * (1.0 - t) + top[i] * t);
        let fallback = stretch_at(v).clamp(0.75, 2.8);
        let fallback_extinction = pbr.stocking_ext.absorption_k / fallback.powf(tex.stretch_power);

        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let px_idx = (y * size + x) as usize;
            let idx = px_idx * 4;

            let s = strains[x as usize];
            let local = reference.filter(|_| s.area > 0.).map(|r| (r, s));
            let stretch = if local.is_some() {
                s.area.clamp(0.75, 2.8)
            } else {
                fallback
            };
            let response = local.and_then(|_| loads.as_ref().map(|t| t.response_at([s.hoop, s.axial], s.shear)));
            let tension = response.map_or_else(|| smoothstep(0.8, 2.4, stretch), |[t, _]| t);
            let extinction = if local.is_some() {
                pbr.stocking_ext.absorption_k / stretch.powf(tex.stretch_power)
            } else {
                fallback_extinction
            };
            let grain = yarn_grain(u, v) * tex.yarn_variation;
            let winding=if let (Some(t),Some((_,strain)))=(&table,local){t.sample(strain.area.sqrt())}else{[0.;4]};
            let (mut nx, mut ny, mass, weave_mask, weave_height, _) = eval_micro_weave(
                tex.weave_type,
                u,
                v,
                16.0,
                Fit { stretch, local, winding, response },
                size,
                grain,
            );

            let nz = 1.0;
            let relief = tex.fiber_relief * (1.0 + 0.24 * grain);
            nx *= relief;
            ny *= relief;
            let mut denier = tex.denier * (1.0 + 0.09 * grain);
            let mut height = 0.5 + weave_height * relief;
            let mut alpha = match tex.weave_type {
                WeaveType::Fishnet => weave_mask,
                WeaveType::OpaqueVelvet => 1.0 - (-extinction * denier).exp(),
                _ => (1.0 - (-extinction * denier * mass).exp()) * weave_mask,
            };

            let mut static_optics = tex.weave_type == WeaveType::OpaqueVelvet;

            // Feathered anatomical shadow-reinforcement zones (toe, teardrop heel, control-top waistband).
            let mut ao = 1.0 - 0.14 * smoothstep(1.4, 3.2, mass);
            let [toe_mask, heel_mask] = reinforcement(u, v, [tex.reinforced_toe, tex.reinforced_heel]);
            if toe_mask > 0.0 {
                static_optics = true;
                let target_d = (denier * 1.55).clamp(42.0, 180.0);
                denier = denier + (target_d - denier) * toe_mask;
                alpha = alpha + (alpha.max(0.88) - alpha) * toe_mask;
                height += 0.04 * toe_mask;
            }
            if heel_mask > 0.0 {
                static_optics = true;
                let target_d = (denier * 1.50).clamp(40.0, 180.0);
                denier = denier + (target_d - denier) * heel_mask;
                alpha = alpha + (alpha.max(0.86) - alpha) * heel_mask;
                height += 0.03 * heel_mask;
            }
            if tex.reinforced_gusset {
                let gusset_mask = crate::craft_regions::gusset_weight(v);
                if gusset_mask > 0.001 {
                    static_optics = true;
                    let target_d = (denier * 1.48).clamp(38.0, 180.0);
                    denier = denier + (target_d - denier) * gusset_mask;
                    alpha = alpha + (alpha.max(0.84) - alpha) * gusset_mask;
                    height += 0.025 * gusset_mask;
                }
            }

            // Back seam (locked to u = 0.5 / theta = π).
            if sil.back_seam {
                let d_seam = (u - 0.5).abs();
                let seam = 1.0 - smoothstep(0.0025, 0.0085, d_seam);
                if seam > 0.01 {
                    static_optics = true;
                    denier = (denier + 110.0 * seam).min(180.0);
                    alpha = alpha.max(0.98 * seam);
                    nx += (if u < 0.5 { -0.45 } else { 0.45 }) * seam;
                    ao -= 0.18 * seam;
                    height += 0.14 * seam;
                }
            }

            // Top welt / scalloped lace band.
            if has_welt && v > (s_end - sil.welt_height) && v <= s_end + 0.002 {
                static_optics = true;
                if sil.lace_welt {
                    let (lace_a, lace_relief) = eval_lace_mask(u, v, s_end, sil.welt_height);
                    alpha = lace_a.max(alpha * 0.25);
                    denier = denier.max(125.0 * lace_a);
                    ny += lace_relief * 0.35;
                    ao -= 0.12 * lace_relief;
                    height += 0.20 * lace_relief - 0.06 * (1.0 - lace_a);
                } else {
                    denier = (denier * 2.3).min(180.0);
                    alpha = alpha.max(0.95);
                    height += 0.12;
                }
            }

            // Procedural decorative pattern & structural knit overlay.
            let mut yarn_rgb = base_yarn.map(|c| (c * (1.0 - 0.12 * grain)).clamp(0.0, 1.0));
            let mut roughness_mod = 0.06 * grain + 0.12 * winding[3];
            let (pat_mask, pat_relief) =
                eval_pattern(tex.pattern, u, v, s_end, tex.pattern_scale);
            let pat_eff = pat_mask * tex.pattern_opacity;
            match tex.pattern {
                PatternType::DiamondJacquard => {
                    if pat_eff > 0.001 {
                        static_optics = true;
                        if let Some(custom) = tex.pattern_color {
                            let tint_w = pat_eff * 0.45;
                            yarn_rgb = [
                                yarn_rgb[0] * (1.0 - tint_w) + custom[0] * tint_w,
                                yarn_rgb[1] * (1.0 - tint_w) + custom[1] * tint_w,
                                yarn_rgb[2] * (1.0 - tint_w) + custom[2] * tint_w,
                            ];
                        }
                        denier = (denier * (1.0 + 0.85 * pat_eff)).min(180.0);
                        alpha = (alpha + (0.86 - alpha).max(0.0) * pat_eff * 0.65).clamp(0.0, 1.0);
                        ny += pat_relief * tex.pattern_opacity * 0.24;
                        nx += (pat_relief - 0.35) * tex.pattern_opacity * 0.10;
                        ao = (ao - 0.12 * pat_relief * tex.pattern_opacity).clamp(0.1, 1.0);
                        height += 0.14 * pat_relief * tex.pattern_opacity;
                        roughness_mod -= 0.05 * pat_eff;
                    }
                }
                PatternType::EyeletLace => {
                    if tex.pattern_opacity > 0.001 {
                        static_optics = true;
                        let op = tex.pattern_opacity.clamp(0.0, 1.0);
                        if let Some(custom) = tex.pattern_color {
                            let tint_w = pat_eff * 0.65;
                            yarn_rgb = [
                                yarn_rgb[0] * (1.0 - tint_w) + custom[0] * tint_w,
                                yarn_rgb[1] * (1.0 - tint_w) + custom[1] * tint_w,
                                yarn_rgb[2] * (1.0 - tint_w) + custom[2] * tint_w,
                            ];
                        }
                        // Blend coverage directly toward lace strand mask so eyelet voids open cleanly.
                        let lace_alpha = (pat_mask * (0.28 + 0.72 * alpha.max(0.55))).clamp(0.0, 1.0);
                        alpha = (alpha * (1.0 - op) + lace_alpha * op).clamp(0.0, 1.0);
                        denier = (denier * (1.0 + 0.95 * pat_eff)).min(180.0);
                        ny += pat_relief * op * 0.30;
                        ao = (ao - 0.10 * pat_relief * op).clamp(0.1, 1.0);
                        height += (0.18 * pat_relief - 0.08 * (1.0 - pat_mask)) * op;
                        roughness_mod += 0.04 * pat_eff;
                    }
                }
                _ => {
                    if pat_eff > 0.001 {
                        static_optics = true;
                        yarn_rgb = [
                            yarn_rgb[0] * (1.0 - pat_eff) + contrast_tint[0] * pat_eff,
                            yarn_rgb[1] * (1.0 - pat_eff) + contrast_tint[1] * pat_eff,
                            yarn_rgb[2] * (1.0 - pat_eff) + contrast_tint[2] * pat_eff,
                        ];
                        denier = (denier + (125.0 - denier).max(0.0) * pat_eff).min(180.0);
                        alpha = (alpha + (0.94 - alpha).max(0.0) * pat_eff).clamp(0.0, 1.0);
                        ny += pat_relief * tex.pattern_opacity * 0.14;
                        ao -= 0.08 * pat_relief * tex.pattern_opacity;
                        height += 0.12 * pat_relief * tex.pattern_opacity;
                        roughness_mod += 0.05 * pat_eff;
                    }
                }
            }

            // Procedural vertical snapped-wale runs / ladders.
            let (ladder_open, rung_mask, edge_gather, run_nx) =
                eval_damage_runs(u, v, s_start, s_end, tex.damage_runs, tex.damage_seed);
            if ladder_open > 0.001 || edge_gather > 0.001 {
                static_optics = true;
                let open_hole = (ladder_open * (1.0 - rung_mask * 0.72)).clamp(0.0, 1.0);
                alpha = (alpha * (1.0 - 0.88 * open_hole) + 0.25 * edge_gather).clamp(0.0, 1.0);
                denier = (denier * (1.0 - 0.85 * open_hole) + 45.0 * edge_gather).clamp(0.0, 180.0);
                nx += run_nx;
                ny += rung_mask * 0.18;
                ao = (ao - 0.14 * edge_gather).clamp(0.1, 1.0);
                height += -0.18 * open_hole + 0.12 * edge_gather + 0.05 * rung_mask;
                roughness_mod += 0.10 * edge_gather;
                if edge_gather > 0.01 {
                    let g = 1.0 - 0.18 * edge_gather;
                    yarn_rgb = [yarn_rgb[0] * g, yarn_rgb[1] * g, yarn_rgb[2] * g];
                }
            }

            let in_garment = v >= s_start && v <= s_end;
            let edited = if let Some(field) = damage.filter(|_| in_garment) {
                let v_local = f64::from((v - s_start) / (s_end - s_start));
                let v_local = if v_local == 1.0
                    && field.course_end() == reachin_core::stitch_chart::CourseEnd::HalfOpen
                {
                    // The covered texel is on the cut; sample the chart's interior limit.
                    1.0_f64.next_down()
                } else {
                    v_local
                };
                let sample = field.swatch(f64::from(u), v_local);
                let relief = sample.raised + 0.55 * sample.gather + 0.25 * sample.rung;
                if sample.opening.max(sample.material_loss) > 0.0 || relief > 0.0 {
                    let du = 0.5 / f64::from(size);
                    let dv = du / f64::from(s_end - s_start);
                    let slope = |x: f64, y: f64| damage_height_signal(field.swatch(f64::from(u) + x, v_local + y));
                    Some(DamagePixel { sample, normal_delta: [slope(-du, 0.) - slope(du, 0.), slope(0., -dv) - slope(0., dv)] })
                } else { None }
            } else if in_garment {
                damage_raster.and_then(|raster| raster.at(px_idx))
            } else { None };
            if let Some(pixel) = edited {
                let d = pixel.sample;
                // A cut removes yarn and opens the same area only once.
                let loss = d.opening.max(d.material_loss);
                let relief = d.raised + 0.55 * d.gather + 0.25 * d.rung;
                if loss > 0.0 || relief > 0.0 {
                    static_optics = true;
                    alpha = ((alpha + 0.24 * d.gather + 0.12 * d.rung + 0.18 * d.raised)
                        * (1.0 - loss)).clamp(0.0, 1.0);
                    denier = ((denier + 30.0 * d.gather) * (1.0 - d.material_loss)).clamp(0.0, 180.0);
                    height += 0.22 * relief - 0.19 * loss;
                    ao = (ao - 0.13 * relief).clamp(0.1, 1.0);
                    roughness_mod += 0.12 * relief + 0.06 * d.material_loss;
                    nx += pixel.normal_delta[0];
                    ny += pixel.normal_delta[1];
                }
            }
            if !in_garment {
                alpha = 0.0;
                height = 0.5;
            }

            let occ_val = if !in_garment {
                0.0
            } else {
                // High coverage areas (opaque velvet, welt, reinforced toe/heel, back seam, patterns) cull skin.
                // Runs/ladders open holes so underlying skin stays visible.
                let hole = (ladder_open * (1.0 - rung_mask * 0.72)).clamp(0.0, 1.0);
                smoothstep(0.45, 0.85, alpha) * (1.0 - 0.90 * hole)
            };

            let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let nnx = nx * inv_len;
            let nny = (if flip_y { -ny } else { ny }) * inv_len;
            let nnz = nz * inv_len;

            // Use the already-compiled base roughness (automatic or overridden),
            // then apply the same local strain and textile modulation.
            let local_roughness = (pbr.specular_roughness * (1.06 - 0.30 * tension)
                + 0.03 * (1.0 - weave_mask)
                + roughness_mod)
                .clamp(0.12, 0.92);
            let roughness = if variation == 1.0 {
                local_roughness
            } else {
                let base = pbr.specular_roughness.clamp(0.12, 0.92);
                base + variation * (local_roughness - base)
            };
            if in_garment && let Some(raster) = dye {
                let [r, g, b, blend] = raster.pixels[px_idx];
                if blend > 0.0 {
                    for (base, addition) in yarn_rgb.iter_mut().zip([r, g, b]) {
                        *base = (f64::from(*base) * (1.0 - blend) + addition).clamp(0.0, 1.0) as f32;
                    }
                }
            }
            let yarn_r = linear_to_srgb(yarn_rgb[0]);
            let yarn_g = linear_to_srgb(yarn_rgb[1]);
            let yarn_b = linear_to_srgb(yarn_rgb[2]);

            base_color[idx] = to_u8(yarn_r);
            base_color[idx + 1] = to_u8(yarn_g);
            base_color[idx + 2] = to_u8(yarn_b);
            base_color[idx + 3] = to_u8(alpha);

            normal[idx] = to_u8(nnx * 0.5 + 0.5);
            normal[idx + 1] = to_u8(nny * 0.5 + 0.5);
            normal[idx + 2] = to_u8(nnz * 0.5 + 0.5);
            normal[idx + 3] = 255;

            orm[idx] = to_u8(ao);
            orm[idx + 1] = to_u8(roughness);
            orm[idx + 2] = to_u8(pbr.base_metalness);
            orm[idx + 3] = 255;

            let baked_sheen = (tex.sheen * (1.0 - 0.32 * tension) * opt.fuzz_mult)
                .clamp(0.0, 1.0);
            dsa[idx] = to_u8(denier / 180.0);
            dsa[idx + 1] = to_u8((stretch - 0.95) / 1.45);
            dsa[idx + 2] = to_u8(baked_sheen);
            dsa[idx + 3] = to_u8(alpha);

            let occ_u8 = to_u8(occ_val);
            body_occ[idx] = occ_u8;
            body_occ[idx + 1] = occ_u8;
            body_occ[idx + 2] = occ_u8;
            body_occ[idx + 3] = 255;

            displacement_u16[px_idx] = to_u16(height);

            if OPTICS_V1 && in_garment {
                let i = px_idx * 3;
                optics[i..i + 3].copy_from_slice(&optics_v1_pixel(
                    weave_mask,
                    alpha,
                    static_optics,
                ));
            }
        }
    }

    // Seamless tileable micro detail normal map (for 40x–120x tiling in UE5/Unity/Godot).
    let mlen = (micro_size * micro_size * 4) as usize;
    let mut micro = vec![0u8; mlen];
    let tile_freq = match tex.weave_type {
        WeaveType::Fishnet => 4.0,
        WeaveType::PlainSheerNylon | WeaveType::MicroRib => 1.0,
        _ => 16.0,
    };
    let micro_winding = table.map_or([0.0; 4], |t| t.sample(1.0));
    let (micro_sn, micro_cs) = micro_winding[2].sin_cos();
    let mut micro_knit_axis = matches!(tex.weave_type, WeaveType::PlainSheerNylon | WeaveType::MicroRib)
        .then(|| BakedImage {
            width: micro_size,
            height: micro_size,
            pixels: Vec::with_capacity(mlen),
        });
    let (sin2, cos2) = (2.0 * (micro_winding[2] + tex.axis_rotation_radians())).sin_cos();
    let micro_relief = tex.fiber_relief * tex.micro_normal_gain();
    for y in 0..micro_size {
        let v = 1.0 - (y as f32 + 0.5) / micro_size as f32;
        for x in 0..micro_size {
            let u = (x as f32 + 0.5) / micro_size as f32;
            let idx = ((y * micro_size + x) * 4) as usize;
            let (nx, ny, _, _, _, moment) = eval_micro_weave(
                tex.weave_type,
                u,
                v,
                tile_freq,
                Fit {
                    stretch: 1.0,
                    local: None,
                    response: None,
                    winding: micro_winding,
                },
                micro_size,
                0.0,
            );
            let nz = 1.0;
            if let Some(image) = &mut micro_knit_axis {
                // Rotate the moment, preserving cancellation at crossings and in mip levels.
                // Normal-map green inversion does not apply to a UV-space line field.
                let [a, b, coverage] = moment;
                let encode = |x: f32| (128.0 + 127.0 * x.clamp(-1.0, 1.0)).round() as u8;
                image.pixels.extend([
                    encode(cos2 * a - sin2 * b),
                    encode(sin2 * a + cos2 * b),
                    to_u8(coverage),
                    255,
                ]);
            }
            let rx = (micro_cs * nx - micro_sn * ny) * micro_relief;
            let ry = (micro_sn * nx + micro_cs * ny) * micro_relief;
            let inv_len = 1.0 / (rx * rx + ry * ry + nz * nz).sqrt();
            let nnx = rx * inv_len;
            let nny = (if flip_y { -ry } else { ry }) * inv_len;
            let nnz = nz * inv_len;
            micro[idx] = to_u8(nnx * 0.5 + 0.5);
            micro[idx + 1] = to_u8(nny * 0.5 + 0.5);
            micro[idx + 2] = to_u8(nnz * 0.5 + 0.5);
            micro[idx + 3] = 255;
        }
    }

    BakedTextureSet {
        base_color: BakedImage {
            width: size,
            height: size,
            pixels: base_color,
        },
        normal: BakedImage {
            width: size,
            height: size,
            pixels: normal,
        },
        orm: BakedImage {
            width: size,
            height: size,
            pixels: orm,
        },
        denier_stretch_alpha: BakedImage {
            width: size,
            height: size,
            pixels: dsa,
        },
        micro_knit_axis,
        micro_detail_normal: BakedImage {
            width: micro_size,
            height: micro_size,
            pixels: micro,
        },
        body_occlusion_mask: BakedImage {
            width: size,
            height: size,
            pixels: body_occ,
        },
        displacement_u16,
        displacement_width: size,
        displacement_height: size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn previous_reinforcement(u: f32, v: f32, [toe, heel]: [bool; 2]) -> [f32; 2] {
        let u_wrap = u.rem_euclid(1.0);
        let toe_mask = if toe {
            let toe_s = 1.0 - smoothstep(0.020, 0.056, v);
            let toe_front = 0.45 + 0.55 * smoothstep(-0.35, 0.25, (u_wrap * TAU).cos());
            toe_s * toe_front
        } else {
            0.0
        };
        let heel_mask = if heel {
            let t = ((v - 0.025) / 0.075).clamp(0.0, 1.0);
            let heel_w = 0.16 + (0.075 - 0.16) * t;
            let dx = (u_wrap - 0.5).abs() / heel_w;
            let dy = (v - 0.052) / 0.044;
            let d_heel = (dx * dx + dy * dy).sqrt();
            1.0 - smoothstep(0.62, 1.02, d_heel)
        } else {
            0.0
        };
        [toe_mask, heel_mask].map(|w| if w > 0.001 { w } else { 0.0 })
    }

    #[test]
    fn shared_reinforcement_preserves_512_texel_bakes() {
        let fixture = include_str!("../../../validation/asset-v1/black.rsk.json");
        let mut recipe = Recipe::from_json(fixture).unwrap();
        let w = recipe.export.macro_resolution;
        assert_eq!(w, 512);
        for (open_toe, enabled) in [
            (false, [true, true]),
            (true, [true, true]),
            (false, [true, false]),
            (false, [false, true]),
            (false, [false, false]),
        ] {
            recipe.silhouette.open_toe = open_toe;
            [recipe.textile.reinforced_toe, recipe.textile.reinforced_heel] = enabled;
            let mut old_optics = vec![0; (w * w * 3) as usize];
            let mut new_optics = old_optics.clone();
            let old = bake_textile_maps_inner::<true>(
                &recipe, |_| 1.35, &mut old_optics, |_, _| {}, previous_reinforcement,
                None, None, None,
            );
            let check_weights = |u, v, enabled| {
                let actual = reinforcement_weights(u, v, enabled);
                assert_eq!(actual.map(f32::to_bits), previous_reinforcement(u, v, enabled).map(f32::to_bits));
                actual
            };
            let new = bake_textile_maps_inner::<true>(
                &recipe, |_| 1.35, &mut new_optics, |_, _| {}, check_weights,
                None, None, None,
            );
            for (a, b) in [
                (&old.base_color, &new.base_color),
                (&old.normal, &new.normal),
                (&old.orm, &new.orm),
                (&old.denier_stretch_alpha, &new.denier_stretch_alpha),
                (&old.body_occlusion_mask, &new.body_occlusion_mask),
                (&old.micro_detail_normal, &new.micro_detail_normal),
            ] {
                assert!(a.pixels == b.pixels, "baked image differs at {open_toe:?} {enabled:?}");
            }
            assert!(old.displacement_u16 == new.displacement_u16);
            assert!(old_optics == new_optics);
        }
    }

    #[test]
    fn strain_equal_area_distinguishes_opening_without_double_stretch() {
        let mut r = clean_optics_recipe(WeaveType::PlainSheerNylon);
        let mut spec = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../docs/industrial-v1.json"
        ))
        .unwrap();
        // Resolve 16 x 24 stitches without changing length per unit area.
        spec.relaxed_circumference_mm = 160. / spec.wales_per_cm;
        spec.relaxed_length_mm = 240. / spec.courses_per_cm;
        r.industrial = spec;
        let sample = |recipe: &Recipe, hoop: f32, axial: f32| {
            bake_with_field(
                recipe,
                |_| 2.,
                |_, row| {
                    row.fill(Strain {
                        hoop,
                        axial,
                        shear: 0.,
                        area: hoop * axial,
                    })
                },
                true,
            )
            .unwrap()
        };
        let (a, oa) = sample(&r, 1.5, 1.);
        let (b, ob) = sample(&r, 1., 1.5);
        assert!(a.normal.pixels != b.normal.pixels);
        let oa = oa.unwrap();
        let ob = ob.unwrap();
        assert!(oa.pixels_rgb != ob.pixels_rgb);
        check_normal_incidence(&a, &oa);
        check_normal_incidence(&b, &ob);
        for (x, y) in a
            .denier_stretch_alpha
            .pixels
            .as_chunks::<4>().0.iter()
            .zip(b.denier_stretch_alpha.pixels.as_chunks::<4>().0)
        {
            assert_eq!(x[1], y[1]);
        }
        let mut loaded = r.clone();
        loaded.industrial.tension =
            reachin_core::industrial::IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap().tension;
        let (first, first_optics) = sample(&loaded, 1.5, 1.);
        check_normal_incidence(&first, &first_optics.unwrap());
        loaded.industrial.tension.as_mut().unwrap().previous_peak = [2.5; 2];
        let (returned, _) = sample(&loaded, 1.5, 1.);
        assert!(first.normal.pixels != returned.normal.pixels);
        assert!(first.orm.pixels != returned.orm.pixels);
        let (again, oc) = sample(&r, 1.5, 1.);
        assert!(again.denier_stretch_alpha.pixels == a.denier_stretch_alpha.pixels);
        assert!(oc.unwrap().pixels_rgb == oa.pixels_rgb);
        let spec = &mut r.industrial;
        spec.components[1].filaments=7;
        let (seven, seven_optics)=sample(&r,1.5,1.);
        assert!(seven.orm.pixels!=a.orm.pixels);
        assert!(seven_optics.unwrap().pixels_rgb!=oa.pixels_rgb);
        r.industrial.scy=None;
        let (legacy, plain)=sample(&r,1.5,1.);
        assert!(legacy.normal.pixels!=seven.normal.pixels);
        check_normal_incidence(&legacy,&plain.unwrap());
    }

    fn clean_optics_recipe(weave: WeaveType) -> Recipe {
        let mut recipe = Recipe::default();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.silhouette.s_start = 0.0;
        recipe.silhouette.s_end = 1.0;
        recipe.silhouette.open_toe = false;
        recipe.silhouette.back_seam = false;
        recipe.textile.weave_type = weave;
        recipe.industrial.relaxed_circumference_mm = 240.0;
        recipe.textile.yarn_variation = 0.0;
        recipe.textile.reinforced_toe = false;
        recipe.textile.reinforced_heel = false;
        recipe.textile.reinforced_gusset = false;
        recipe.textile.pattern = PatternType::None;
        recipe.textile.damage_runs = 0.0;
        recipe
    }

    fn evaluate_optics(rgb: [f32; 3], ndotv: f32, beta: f32) -> f32 {
        crate::optics::opacity_v1(Some(rgb), 0.0, ndotv, beta)
    }

    fn unpack_optics(rgb: [u8; 3]) -> [f32; 3] {
        rgb.map(|c| c as f32 / 255.0)
    }

    fn check_normal_incidence(maps: &BakedTextureSet, optics: &BakedOpticsV1) {
        assert_eq!(
            [optics.width, optics.height],
            [maps.base_color.width, maps.base_color.height]
        );
        assert_eq!(
            optics.pixels_rgb.len() / 3,
            maps.base_color.pixels.len() / 4
        );
        for ([r, g, b], rgba) in optics
            .pixels_rgb
            .as_chunks::<3>()
            .0
            .iter()
            .zip(maps.base_color.pixels.as_chunks::<4>().0)
        {
            assert!(g <= r);
            assert!(u16::from(*b) + u16::from(*r) <= 255);
            let opacity = evaluate_optics(unpack_optics([*r, *g, *b]), 1.0, 1.05);
            assert!((opacity * 255.0 - f32::from(rgba[3])).abs() <= 1.0 + 1e-4);
            assert!(
                (i32::from(*b) + i32::from(*r) - i32::from(*g) - i32::from(rgba[3])).abs() <= 1
            );
        }
    }

    #[test]
    fn optics_v1_denier_stretch_angle_are_separate_on_clean_sheer() {
        let mut recipe = clean_optics_recipe(WeaveType::PlainSheerNylon);
        let beta = OpenPbrSurface::from_recipe(&recipe)
            .stocking_ext
            .fresnel_beta;
        let mut normal_opacity = [[0.0; 4]; 3];
        for (row, stretch) in normal_opacity.iter_mut().zip([1.0, 1.5, 2.0]) {
            let mut first_coverage = None;
            for (value, denier) in row.iter_mut().zip([5.0, 20.0, 80.0, 120.0]) {
                recipe.textile.denier = denier;
                let (maps, footprint) =
                    bake_textile_maps_with_optics_v1(&recipe, |_| stretch).unwrap();
                check_normal_incidence(&maps, &footprint);
                let mut coverage = Vec::with_capacity(256 * 256);
                let mut sum = 0.0;
                for &encoded in footprint.pixels_rgb.as_chunks::<3>().0 {
                    let rgb = unpack_optics(encoded);
                    coverage.push(encoded[0]);
                    assert_eq!(encoded[2], 0);
                    let normal = evaluate_optics(rgb, 1.0, beta);
                    let oblique = evaluate_optics(rgb, 0.5, beta);
                    let grazing = evaluate_optics(rgb, 0.25, beta);
                    assert!(normal <= oblique + 1e-6 && oblique <= grazing + 1e-6);
                    assert!(grazing <= rgb[0] + 1e-6);
                    sum += normal;
                }
                if let Some(first) = &first_coverage {
                    assert_eq!(
                        &coverage, first,
                        "changing denier must not create or fill holes"
                    );
                } else {
                    first_coverage = Some(coverage);
                }
                *value = sum / (256.0 * 256.0);
            }
        }
        for row in normal_opacity {
            assert!(row.windows(2).all(|pair| pair[0] < pair[1]), "{row:?}");
        }
        for i in 0..4 {
            assert!(normal_opacity[0][i] > normal_opacity[1][i]);
            assert!(normal_opacity[1][i] > normal_opacity[2][i]);
        }
    }

    #[test]
    fn optics_v1_fishnet_holes_and_legacy_overrides_survive_grazing() {
        let mut recipe = clean_optics_recipe(WeaveType::Fishnet);
        recipe.textile.denier = 120.0;
        let (maps, footprint) = bake_textile_maps_with_optics_v1(&recipe, |_| 1.5).unwrap();
        check_normal_incidence(&maps, &footprint);
        let mut empty = 0;
        let mut cord = 0;
        for (&rgb, rgba) in footprint
            .pixels_rgb
            .as_chunks::<3>()
            .0
            .iter()
            .zip(maps.base_color.pixels.as_chunks::<4>().0)
        {
            assert_eq!(rgb, [rgba[3], 0, 0]);
            let opacity = evaluate_optics(unpack_optics(rgb), 0.25, 0.95);
            assert_eq!(opacity, rgb[0] as f32 / 255.0);
            if rgb[0] == 0 {
                empty += 1;
            } else {
                cord += 1;
            }
        }
        assert!(
            empty > 1000 && cord > 1000,
            "{empty} holes, {cord} cord texels"
        );

        let mut recipe = reachin_core::find_preset("ripped_fishnet_punk").unwrap();
        recipe.silhouette.lace_welt = true;
        recipe.textile.damage_runs = 0.42;
        recipe.textile.damage_seed = 17;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.silhouette.open_toe = true;
        recipe.silhouette.s_start = 0.0;
        let [lo, hi] = recipe.silhouette.coverage_bounds();
        let (maps, footprint) = bake_textile_maps_with_optics_v1(&recipe, |_| 1.3).unwrap();
        check_normal_incidence(&maps, &footprint);
        let mut dynamic = 0;
        let mut fallback = 0;
        for (y, row) in footprint.pixels_rgb.as_chunks::<{ 256 * 3 }>().0.iter().enumerate() {
            let v = 1.0 - (y as f32 + 0.5) / 256.0;
            for (x, &rgb) in row.as_chunks::<3>().0.iter().enumerate() {
                if !(lo..=hi).contains(&v) {
                    assert_eq!(rgb, [0, 0, 0]);
                }
                if rgb[2] > 0 {
                    assert_eq!(&rgb[..2], &[0, 0]);
                    assert_eq!(rgb[2], maps.base_color.pixels[(y * 256 + x) * 4 + 3]);
                    assert_eq!(
                        evaluate_optics(unpack_optics(rgb), 0.25, 0.95),
                        unpack_optics(rgb)[2]
                    );
                    fallback += 1;
                } else if rgb[0] > 0 {
                    dynamic += 1;
                }
            }
        }
        assert!(
            fallback > 0 && dynamic > 0,
            "{fallback} static, {dynamic} dynamic texels"
        );
    }

    #[test]
    fn optics_v1_filters_static_alpha_across_holes_and_legacy_zones() {
        // A 2x2 footprint mixing a pure hole, a legacy overlay, thin yarn and opaque cord.
        let texels = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.8],
            [0.4, 0.3, 0.0],
            [0.7, 0.0, 0.0],
        ];
        let sample = std::array::from_fn(|channel| {
            texels.iter().map(|pixel| pixel[channel]).sum::<f32>() * 0.25
        });
        let mean = texels
            .iter()
            .map(|&pixel| evaluate_optics(pixel, 1.0, 1.0))
            .sum::<f32>()
            * 0.25;
        assert!((evaluate_optics(sample, 1.0, 1.0) - mean).abs() < 1e-6);
        let oblique = evaluate_optics(sample, 0.25, 1.0);
        assert!(oblique >= mean && oblique <= sample[0] + sample[2] + 1e-6);
    }

    #[test]
    fn baked_welt_obeys_the_silhouette_cut_and_top_height() {
        use reachin_core::CutType;

        let mut recipe = Recipe::default();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.silhouette.back_seam = false;

        for lace_welt in [false, true] {
            recipe.silhouette.lace_welt = lace_welt;
            for (s_end, expected_welt) in [(0.97, true), (0.98, false), (1.0, false)] {
                recipe.silhouette.s_end = s_end;
                recipe.silhouette.cut_type = CutType::ThighHigh;
                assert_eq!(recipe.silhouette.has_welt(), expected_welt);
                let thigh_high = bake_textile_maps(&recipe);

                // Same trim and textile; pantyhose cuts never add a welt.
                recipe.silhouette.cut_type = CutType::Pantyhose;
                assert!(!recipe.silhouette.has_welt());
                let no_welt = bake_textile_maps(&recipe);

                let alpha_changed = thigh_high
                    .base_color
                    .pixels
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .zip(no_welt.base_color.pixels.iter().skip(3).step_by(4))
                    .any(|(a, b)| a != b);
                assert_eq!(alpha_changed, expected_welt, "{s_end}, lace={lace_welt}");
                assert_eq!(
                    thigh_high.displacement_u16 != no_welt.displacement_u16,
                    expected_welt,
                    "{s_end}, lace={lace_welt}"
                );
            }
        }
    }

    #[test]
    fn texture_coverage_uses_the_same_open_toe_and_hem_as_the_mesh() {
        let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
        recipe.silhouette.open_toe = true;
        recipe.silhouette.s_start = 0.0;
        recipe.silhouette.s_end = 0.08;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        let [lo, hi] = recipe.silhouette.coverage_bounds();
        let maps = bake_textile_maps(&recipe);
        let size = maps.base_color.width as usize;
        let mut visible = false;
        for (y, row) in maps.base_color.pixels.chunks_exact(size * 4).enumerate() {
            let v = 1.0 - (y as f32 + 0.5) / size as f32;
            for rgba in row.as_chunks::<4>().0 {
                if (lo..=hi).contains(&v) {
                    visible |= rgba[3] > 0;
                } else {
                    assert_eq!(rgba[3], 0, "coverage outside the cut at v={v}");
                }
            }
        }
        assert!(visible);
    }

    #[test]
    fn stretch_opens_knits_and_narrows_the_gloss_lobe() {
        let mut r = Recipe::default();
        r.export.macro_resolution = 256;
        r.export.micro_resolution = 64;
        r.silhouette.back_seam = false;
        r.textile.yarn_variation = 0.0;
        for weave in [WeaveType::PlainSheerNylon, WeaveType::MicroRib] {
            r.textile.weave_type = weave;
            let mut last = [256.0; 3];
            for ratio in [0.70, 1.0, 1.6] {
                let baked = bake_textile_maps_with_stretch(&r, |_| 1.3 * ratio);
                let mean = |img: &BakedImage, channel: usize| {
                    let row = &img.pixels.as_chunks::<4>().0[128 * 256..129 * 256];
                    row.iter().map(|p| p[channel] as f32).sum::<f32>() / 256.0
                };
                let values = [
                    mean(&baked.base_color, 3),
                    mean(&baked.orm, 1),
                    mean(&baked.denier_stretch_alpha, 2),
                ];
                assert_eq!(values[0], mean(&baked.denier_stretch_alpha, 3));
                assert!(
                    values.iter().zip(last).all(|(&v, prev)| v < prev),
                    "{weave:?}, {ratio}: {values:?}"
                );
                last = values;
            }
        }
    }

    #[test]
    fn fractional_weave_scales_join_on_both_axes() {
        for weave in WeaveType::ALL {
            let sample = |x, y| {
                let (a, b, c, d, e, _) =
                    eval_micro_weave(weave, x, y, 37.45, Fit::legacy(1.62), 1024, 0.0);
                [a, b, c, d, e]
            };
            for i in 0..50 {
                let t = i as f32 / 50.0;
                for (a, b) in [
                    (sample(0.0, t), sample(1.0, t)),
                    (sample(t, 0.0), sample(t, 1.0)),
                ] {
                    for (x, y) in a.into_iter().zip(b) {
                        assert!((x - y).abs() < 0.0001, "{weave:?}: {x} vs {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn custom_dye_relief_and_grain_have_independent_effects() {
        let mut r = Recipe::default();
        r.export.macro_resolution = 256;
        r.export.micro_resolution = 64;
        r.silhouette.s_start = 0.2;
        r.silhouette.s_end = 0.7;
        r.textile.base_color = [1.0, 0.0, 0.0];
        r.textile.top_color = Some([0.0, 0.0, 1.0]);
        r.textile.yarn_variation = 0.0;
        r.textile.fiber_relief = 0.0;
        let flat = bake_textile_maps(&r);
        let pixel = |y: usize| &flat.base_color.pixels[y * 1024..y * 1024 + 3];
        assert_eq!(pixel(204), [255, 0, 0]);
        assert_eq!(pixel(77), [0, 0, 255]);
        assert!(
            flat.micro_detail_normal
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [128, 128, 255, 255])
        );
        r.textile.fiber_relief = 1.5;
        let raised = bake_textile_maps(&r);
        assert_eq!(flat.base_color.pixels, raised.base_color.pixels);
        assert_ne!(flat.normal.pixels, raised.normal.pixels);
        assert_ne!(flat.displacement_u16, raised.displacement_u16);
        r.textile.yarn_variation = 1.0;
        let varied = bake_textile_maps(&r);
        assert_ne!(raised.orm.pixels, varied.orm.pixels);
        assert_ne!(raised.base_color.pixels, varied.base_color.pixels);
        assert!(
            varied
                .orm
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[2] == 0)
        );
        r.textile.pattern = PatternType::PolkaDot;
        r.textile.pattern_color = Some([0.0, 1.0, 0.0]);
        r.textile.pattern_opacity = 1.0;
        let dots = bake_textile_maps(&r);
        assert!(
            dots.base_color
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[..3] == [0, 255, 0] && p[3] > 0)
        );
        assert_eq!(
            dots.base_color.pixels,
            bake_textile_maps(&r).base_color.pixels
        );
    }

    #[test]
    fn highlight_maps_preserve_optics_and_unrelated_channels() {
        let mut r = Recipe::default();
        r.export.macro_resolution = 256;
        r.export.micro_resolution = 64;
        r.textile.specular_roughness_override = Some(0.4);
        let bake = |r: &Recipe| bake_textile_maps_with_optics_v1(r, |_| 1.1).unwrap();
        let (base, optics) = bake(&r);
        let axis = |m: &BakedTextureSet| m.micro_knit_axis.as_ref().unwrap().pixels.clone();
        for mode in ["rotation", "period", "flat", "uniform", "isotropic"] {
            let mut edited = r.clone();
            match mode {
                "rotation" => edited.textile.axis_rotation_override = Some(0.5),
                "period" => edited.textile.axis_rotation_override = Some(1.0),
                "flat" => edited.textile.micro_normal_override = Some(0.0),
                "uniform" => edited.textile.roughness_variation_override = Some(0.0),
                _ => edited.textile.anisotropy_override = Some(0.0),
            }
            let (m, o) = bake(&edited);
            assert_eq!(o.pixels_rgb, optics.pixels_rgb);
            assert_eq!(m.normal.pixels, base.normal.pixels);
            assert_eq!(m.base_color.pixels, base.base_color.pixels);
            assert_eq!(m.displacement_u16, base.displacement_u16);
            if mode == "rotation" {
                assert_ne!(axis(&m), axis(&base));
                for (a, b) in axis(&m).chunks_exact(4).zip(axis(&base).chunks_exact(4)) {
                    assert_eq!(a[2..], b[2..]);
                    for c in 0..2 {
                        assert!((a[c] as i32 + b[c] as i32 - 256).abs() <= 1);
                    }
                }
            } else {
                assert_eq!(axis(&m), axis(&base));
            }
            if mode == "flat" {
                assert!(
                    m.micro_detail_normal
                        .pixels
                        .chunks_exact(4)
                        .all(|p| p == [128, 128, 255, 255])
                );
                assert_ne!(
                    m.micro_detail_normal.pixels,
                    base.micro_detail_normal.pixels
                );
            } else {
                assert_eq!(
                    m.micro_detail_normal.pixels,
                    base.micro_detail_normal.pixels
                );
            }
            if mode == "uniform" {
                assert_ne!(m.orm.pixels, base.orm.pixels);
                for (a, b) in m
                    .orm
                    .pixels
                    .chunks_exact(4)
                    .zip(base.orm.pixels.chunks_exact(4))
                {
                    assert_eq!(a, [b[0], 102, b[2], b[3]]);
                }
            } else {
                assert_eq!(m.orm.pixels, base.orm.pixels);
            }
        }
    }

    #[test]
    fn bake_produces_expected_sizes_and_normal_flip() {
        let mut r_dx = Recipe::default();
        r_dx.export.macro_resolution = 256;
        r_dx.export.micro_resolution = 64;
        r_dx.export.normal_convention = NormalConvention::DirectX;

        let mut r_gl = r_dx.clone();
        r_gl.export.normal_convention = NormalConvention::OpenGL;

        let b_dx = bake_textile_maps(&r_dx);
        let b_gl = bake_textile_maps(&r_gl);

        assert_eq!(b_dx.base_color.width, 256);
        assert_eq!(b_dx.micro_detail_normal.width, 64);
        let axis = &b_dx.micro_knit_axis.as_ref().unwrap().pixels;
        assert_eq!(axis, &b_gl.micro_knit_axis.as_ref().unwrap().pixels);
        assert_eq!(axis.len(), 64 * 64 * 4);
        assert!(axis.chunks_exact(4).any(|p| p[1].abs_diff(128) > 32));
        assert_eq!(b_dx.body_occlusion_mask.width, 256);
        assert_eq!(b_dx.displacement_width, 256);
        assert_eq!(b_dx.displacement_height, 256);
        assert_eq!(b_dx.displacement_u16.len(), 256 * 256);

        // Find at least one micro-normal pixel where Y differs between DirectX and OpenGL.
        let (dx_chunks, _) = b_dx.micro_detail_normal.pixels.as_chunks::<4>();
        let (gl_chunks, _) = b_gl.micro_detail_normal.pixels.as_chunks::<4>();
        let diff_count = dx_chunks
            .iter()
            .zip(gl_chunks.iter())
            .filter(|(a, b)| a[1] != b[1])
            .count();
        assert!(diff_count > 100, "DirectX and OpenGL normal Y must differ");
    }

    #[test]
    fn fishnet_and_occlusion_mask_have_variation() {
        let mut r = Recipe::default();
        r.export.macro_resolution = 256;
        r.export.micro_resolution = 64;
        r.textile.weave_type = WeaveType::Fishnet;
        let baked = bake_textile_maps(&r);

        let (occ_chunks, _) = baked.body_occlusion_mask.pixels.as_chunks::<4>();
        let has_zero = occ_chunks.iter().any(|p| p[0] == 0);
        let has_solid = occ_chunks.iter().any(|p| p[0] > 200);
        assert!(has_zero && has_solid, "fishnet occlusion mask must contain holes and strands");

        let min_d = baked.displacement_u16.iter().copied().min().unwrap();
        let max_d = baked.displacement_u16.iter().copied().max().unwrap();
        assert!(max_d > min_d + 4000, "displacement must capture knot & lace relief");
    }

    #[test]
    fn patterns_modify_base_color_occlusion_and_displacement() {
        let mut base_recipe = Recipe::default();
        base_recipe.export.macro_resolution = 256;
        base_recipe.export.micro_resolution = 64;
        base_recipe.textile.pattern = PatternType::None;
        let baseline = bake_textile_maps(&base_recipe);

        for pattern in [
            PatternType::TopStripes,
            PatternType::PolkaDot,
            PatternType::Argyle,
            PatternType::HeartMotif,
            PatternType::DiamondJacquard,
            PatternType::EyeletLace,
        ] {
            let mut r = base_recipe.clone();
            r.textile.pattern = pattern;
            r.textile.pattern_scale = 1.25;
            r.textile.pattern_opacity = 0.9;
            let baked = bake_textile_maps(&r);

            let disp_diffs = baseline
                .displacement_u16
                .iter()
                .zip(baked.displacement_u16.iter())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                disp_diffs > 100,
                "{pattern:?} should alter Displacement16 buffer (diffs={disp_diffs})"
            );

            let (occ_base, _) = baseline.body_occlusion_mask.pixels.as_chunks::<4>();
            let (occ_pat, _) = baked.body_occlusion_mask.pixels.as_chunks::<4>();
            let occ_diffs = occ_base
                .iter()
                .zip(occ_pat.iter())
                .filter(|(a, b)| a[0] != b[0])
                .count();
            assert!(
                occ_diffs > 50,
                "{pattern:?} should alter BodyOcclusionMask (diffs={occ_diffs})"
            );

            if pattern == PatternType::EyeletLace {
                let (bc_pat, _) = baked.base_color.pixels.as_chunks::<4>();
                let [s_start, s_end] = r.silhouette.coverage_bounds();
                let mut min_a = 255u8;
                let mut max_a = 0u8;
                for y in 0..256u32 {
                    let v = 1.0 - (y as f32 + 0.5) / 256.0;
                    if v < s_start + 0.05 || v > s_end - r.silhouette.welt_height - 0.05 {
                        continue;
                    }
                    for x in 0..256u32 {
                        let a = bc_pat[(y * 256 + x) as usize][3];
                        min_a = min_a.min(a);
                        max_a = max_a.max(a);
                    }
                }
                assert!(
                    min_a < 64 && max_a > 178,
                    "EyeletLace must have open voids (<64) and solid strands (>178), got min={min_a} max={max_a}"
                );
            } else if pattern == PatternType::DiamondJacquard {
                // Tone-on-tone jacquard alters normal/density without forcing contrast dye.
                let (n_base, _) = baseline.normal.pixels.as_chunks::<4>();
                let (n_pat, _) = baked.normal.pixels.as_chunks::<4>();
                let n_diffs = n_base
                    .iter()
                    .zip(n_pat.iter())
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(
                    n_diffs > 500,
                    "DiamondJacquard should alter baked normals (diffs={n_diffs})"
                );
            } else {
                let (bc_base, _) = baseline.base_color.pixels.as_chunks::<4>();
                let (bc_pat, _) = baked.base_color.pixels.as_chunks::<4>();
                let bc_diffs = bc_base
                    .iter()
                    .zip(bc_pat.iter())
                    .filter(|(a, b)| a[0] != b[0] || a[1] != b[1] || a[2] != b[2])
                    .count();
                assert!(
                    bc_diffs > 100,
                    "{pattern:?} should alter BaseColor (diffs={bc_diffs})"
                );
            }
        }
    }

    #[test]
    fn damage_runs_carve_occlusion_and_displacement() {
        let mut base_recipe = Recipe::default();
        base_recipe.export.macro_resolution = 256;
        base_recipe.export.micro_resolution = 64;
        base_recipe.textile.denier = 90.0; // high enough opacity so runs visibly drop coverage
        base_recipe.textile.damage_runs = 0.0;
        let baseline = bake_textile_maps(&base_recipe);

        let mut damaged_recipe = base_recipe.clone();
        damaged_recipe.textile.damage_runs = 0.85;
        damaged_recipe.textile.damage_seed = 77;
        let damaged = bake_textile_maps(&damaged_recipe);

        let mut diff_seed_recipe = damaged_recipe.clone();
        diff_seed_recipe.textile.damage_seed = 1234;
        let diff_seed = bake_textile_maps(&diff_seed_recipe);

        let (occ_base, _) = baseline.body_occlusion_mask.pixels.as_chunks::<4>();
        let (occ_dmg, _) = damaged.body_occlusion_mask.pixels.as_chunks::<4>();
        let carved_pixels = occ_base
            .iter()
            .zip(occ_dmg.iter())
            .filter(|(a, b)| b[0].saturating_add(40) < a[0])
            .count();
        assert!(
            carved_pixels > 20,
            "damage runs must carve open holes in BodyOcclusionMask (carved={carved_pixels})"
        );

        let disp_diffs = baseline
            .displacement_u16
            .iter()
            .zip(damaged.displacement_u16.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            disp_diffs > 50,
            "damage runs must alter Displacement16 buffer (diffs={disp_diffs})"
        );

        let seed_diffs = damaged
            .displacement_u16
            .iter()
            .zip(diff_seed.displacement_u16.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            seed_diffs > 50,
            "different damage_seed must shift ladder placement (diffs={seed_diffs})"
        );
    }

    #[test]
    fn industrial_polymer_dpf_and_covering_affect_baked_maps() {
        let mut base = Recipe::default();
        base.export.macro_resolution = 256;
        base.export.micro_resolution = 64;
        let m_base = bake_textile_maps(&base);

        let mut cotton = base.clone();
        cotton.industrial.components[1].material = "Cotton".into();
        let m_cotton = bake_textile_maps(&cotton);
        assert_ne!(m_cotton.orm.pixels, m_base.orm.pixels);

        let mut fine_dpf = base.clone();
        fine_dpf.industrial.components[1].filaments = 72;
        let m_fine = bake_textile_maps(&fine_dpf);
        assert_ne!(
            m_fine.denier_stretch_alpha.pixels,
            m_base.denier_stretch_alpha.pixels
        );
        assert_ne!(m_fine.orm.pixels, m_base.orm.pixels);

        let mut denser = base.clone();
        denser.industrial.wales_per_cm *= 1.6;
        denser.industrial.courses_per_cm *= 1.5;
        let m_dense = bake_textile_maps(&denser);
        assert_ne!(m_dense.base_color.pixels, m_base.base_color.pixels);
    }
}
