use std::f32::consts::TAU;

use reachin_core::{NormalConvention, PatternType, Recipe, WeaveType};

/// Raw RGBA8 baked texture image.
#[derive(Debug, Clone)]
pub struct BakedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Complete Macro + Micro PBR/NPR baked texture set.
#[derive(Debug, Clone)]
pub struct BakedTextureSet {
    pub base_color: BakedImage,
    pub normal: BakedImage,
    pub orm: BakedImage,
    pub denier_stretch_alpha: BakedImage,
    pub micro_detail_normal: BakedImage,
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
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates seamless micro-weave tangent normal `(nx, ny, nz)`, fiber mask, and height offset.
fn eval_micro_weave(
    weave: WeaveType,
    u: f32,
    v: f32,
    scale: f32,
    stretch: f32,
) -> (f32, f32, f32, f32, f32) {
    match weave {
        WeaveType::PlainSheerNylon => {
            let fx = (u * scale * TAU).sin();
            let fy = (v * scale * 1.35 * TAU).cos();
            let nx = (u * scale * TAU).cos() * 0.08;
            let ny = -(v * scale * 1.35 * TAU).sin() * 0.06;
            let mask = 0.94 + 0.06 * fx * fy;
            let height = 0.04 * fx * fy;
            (nx, ny, 1.0, mask, height)
        }
        WeaveType::MicroRib => {
            let rib_phase = u * scale * 0.85 * TAU;
            let rib = rib_phase.sin();
            let nx = rib_phase.cos() * 0.30;
            let ny = (v * scale * 1.6 * TAU).cos() * 0.04;
            let rib01 = rib * 0.5 + 0.5;
            let mask = 0.88 + 0.12 * rib01;
            let height = 0.18 * rib01 - 0.04;
            (nx, ny, 1.0, mask, height)
        }
        WeaveType::Fishnet => {
            // Stretch-warped diamond fishnet matching stocking.wgsl with knot relief at crossings.
            let s_x = scale * 0.55 / stretch.clamp(1.0, 2.2);
            let s_y = scale * 0.78;
            let d1 = ((u * s_x + v * s_y).rem_euclid(1.0) - 0.5).abs();
            let d2 = ((u * s_x - v * s_y).rem_euclid(1.0) - 0.5).abs();
            let rope1 = 1.0 - smoothstep(0.05, 0.105, d1);
            let rope2 = 1.0 - smoothstep(0.05, 0.105, d2);
            let rope = rope1.max(rope2);
            let knot = (1.0 - smoothstep(0.035, 0.115, d1.max(d2))).clamp(0.0, 1.0);
            let twist = ((u * s_x + v * s_y) * 8.0 * TAU).sin() * 0.08 * rope;
            let nx = if d1 < d2 {
                0.35 * rope + twist
            } else {
                -0.35 * rope - twist
            };
            let ny = 0.28 * rope + knot * 0.18;
            let height = rope * 0.24 + knot * 0.16;
            (nx, ny, 1.0, rope, height)
        }
        WeaveType::OpaqueVelvet => {
            let fx = (u * scale * 1.4 * TAU).sin();
            let fy = (v * scale * 1.4 * TAU).sin();
            let nx = fx * 0.10;
            let ny = fy * 0.10;
            let height = 0.03 * (fx + fy);
            (nx, ny, 1.0, 1.0, height)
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

/// Evaluates procedural decorative pattern overlay matching `PatternType`.
/// Returns `(coverage_mask, relief_height)` in `[0, 1]`.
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
    let size = recipe.export.macro_resolution.clamp(256, 2048);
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
    let base_yarn = tex.base_color;
    let s_start = sil.s_start;
    let s_end = sil.s_end;

    for y in 0..size {
        // v = 1 at top row (y=0), v = 0 at bottom (y=size-1) for standard UV orientation.
        let v = 1.0 - (y as f32 + 0.5) / size as f32;
        let approx_stretch = 1.08 + 0.72 * smoothstep(0.18, 0.80, v);

        for x in 0..size {
            let u = (x as f32 + 0.5) / size as f32;
            let px_idx = (y * size + x) as usize;
            let idx = px_idx * 4;

            let (mut nx, mut ny, nz, weave_mask, weave_height) =
                eval_micro_weave(tex.weave_type, u, v, tex.micro_scale, approx_stretch);

            let mut denier = tex.denier;
            let mut height = 0.5 + weave_height;
            let mut alpha = match tex.weave_type {
                WeaveType::Fishnet => weave_mask,
                WeaveType::OpaqueVelvet => 0.99,
                _ => {
                    let base_op =
                        1.0 - (-0.022 * denier / approx_stretch.powf(tex.stretch_power)).exp();
                    (base_op * weave_mask).clamp(0.12, 0.98)
                }
            };

            // Feathered anatomical shadow-reinforcement zones (toe, teardrop heel, control-top waistband).
            let mut ao = 1.0f32;
            let u_wrap = u.rem_euclid(1.0);
            if tex.reinforced_toe {
                let toe_s = 1.0 - smoothstep(0.020, 0.056, v);
                let toe_front = 0.45 + 0.55 * smoothstep(-0.35, 0.25, (u_wrap * TAU).cos());
                let toe_mask = toe_s * toe_front;
                if toe_mask > 0.001 {
                    let target_d = (denier * 1.55).clamp(42.0, 180.0);
                    denier = denier + (target_d - denier) * toe_mask;
                    alpha = alpha + (alpha.max(0.88) - alpha) * toe_mask;
                    height += 0.04 * toe_mask;
                }
            }
            if tex.reinforced_heel {
                let t = ((v - 0.025) / 0.075).clamp(0.0, 1.0);
                let heel_w = 0.16 + (0.075 - 0.16) * t;
                let dx = (u_wrap - 0.5).abs() / heel_w;
                let dy = (v - 0.052) / 0.044;
                let d_heel = (dx * dx + dy * dy).sqrt();
                let heel_mask = 1.0 - smoothstep(0.62, 1.02, d_heel);
                if heel_mask > 0.001 {
                    let target_d = (denier * 1.50).clamp(40.0, 180.0);
                    denier = denier + (target_d - denier) * heel_mask;
                    alpha = alpha + (alpha.max(0.86) - alpha) * heel_mask;
                    height += 0.03 * heel_mask;
                }
            }
            if tex.reinforced_gusset {
                let gusset_mask = smoothstep(0.905, 0.965, v);
                if gusset_mask > 0.001 {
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
                    denier = (denier + 110.0 * seam).min(180.0);
                    alpha = alpha.max(0.98 * seam);
                    nx += (if u < 0.5 { -0.45 } else { 0.45 }) * seam;
                    ao -= 0.18 * seam;
                    height += 0.14 * seam;
                }
            }

            // Top welt / scalloped lace band.
            if sil.cut_type.has_welt() && v > (s_end - sil.welt_height) && v <= s_end + 0.002 {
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

            // Procedural decorative pattern overlay (stripes, dots, argyle, hearts).
            let mut yarn_rgb = base_yarn;
            let mut roughness_mod = 0.0f32;
            let (pat_mask, pat_relief) =
                eval_pattern(tex.pattern, u, v, s_end, tex.pattern_scale);
            let pat_eff = pat_mask * tex.pattern_opacity;
            if pat_eff > 0.001 {
                let luma = 0.2126 * base_yarn[0] + 0.7152 * base_yarn[1] + 0.0722 * base_yarn[2];
                let contrast_tint = if luma > 0.35 {
                    [base_yarn[0] * 0.42, base_yarn[1] * 0.40, base_yarn[2] * 0.44]
                } else {
                    [
                        (base_yarn[0] * 0.3 + 0.72).min(1.0),
                        (base_yarn[1] * 0.3 + 0.68).min(1.0),
                        (base_yarn[2] * 0.3 + 0.70).min(1.0),
                    ]
                };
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

            // Procedural vertical snapped-wale runs / ladders.
            let (ladder_open, rung_mask, edge_gather, run_nx) =
                eval_damage_runs(u, v, s_start, s_end, tex.damage_runs, tex.damage_seed);
            if ladder_open > 0.001 || edge_gather > 0.001 {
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

            let in_garment = v >= s_start && v <= s_end + 0.002;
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

            let roughness = (0.72 - 0.54 * tex.oiliness
                + 0.08 * (1.0 - weave_mask)
                + roughness_mod)
                .clamp(0.12, 0.92);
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
            orm[idx + 2] = to_u8(tex.oiliness * 0.35);
            orm[idx + 3] = 255;

            dsa[idx] = to_u8(denier / 180.0);
            dsa[idx + 1] = to_u8((approx_stretch - 0.95) / 1.45);
            dsa[idx + 2] = to_u8(tex.sheen);
            dsa[idx + 3] = to_u8(alpha);

            let occ_u8 = to_u8(occ_val);
            body_occ[idx] = occ_u8;
            body_occ[idx + 1] = occ_u8;
            body_occ[idx + 2] = occ_u8;
            body_occ[idx + 3] = 255;

            displacement_u16[px_idx] = to_u16(height);
        }
    }

    // Seamless tileable micro detail normal map (for 40x–120x tiling in UE5/Unity/Godot).
    let mlen = (micro_size * micro_size * 4) as usize;
    let mut micro = vec![0u8; mlen];
    let tile_freq = match tex.weave_type {
        WeaveType::Fishnet => 4.0,
        WeaveType::MicroRib => 12.0,
        _ => 16.0,
    };
    for y in 0..micro_size {
        let v = (y as f32 + 0.5) / micro_size as f32;
        for x in 0..micro_size {
            let u = (x as f32 + 0.5) / micro_size as f32;
            let idx = ((y * micro_size + x) * 4) as usize;
            let (nx, ny, nz, _, _) = eval_micro_weave(tex.weave_type, u, v, tile_freq, 1.0);
            let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let nnx = nx * inv_len;
            let nny = (if flip_y { -ny } else { ny }) * inv_len;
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
}
