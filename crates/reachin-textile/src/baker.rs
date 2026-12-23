use std::f32::consts::TAU;

use reachin_core::{NormalConvention, Recipe, WeaveType};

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

            // Structural reinforcements.
            let mut ao = 1.0f32;
            if tex.reinforced_toe && v < 0.085 {
                denier = (denier * 2.1).min(180.0);
                alpha = alpha.max(0.86);
                height += 0.05;
            }
            if tex.reinforced_heel && (0.095..0.165).contains(&v) && (u - 0.5).abs() < 0.19 {
                denier = (denier * 1.9).min(180.0);
                alpha = alpha.max(0.84);
                height += 0.04;
            }
            if tex.reinforced_gusset && v > 0.90 && (u - 0.5).abs() < 0.14 {
                denier = (denier * 1.7).min(180.0);
                alpha = alpha.max(0.82);
                height += 0.03;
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

            let in_garment = v >= s_start && v <= s_end + 0.002;
            if !in_garment {
                alpha = 0.0;
                height = 0.5;
            }

            let occ_val = if !in_garment {
                0.0
            } else {
                // High coverage areas (opaque velvet, welt, reinforced toe/heel, back seam) cull skin.
                smoothstep(0.45, 0.85, alpha)
            };

            let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let nnx = nx * inv_len;
            let nny = (if flip_y { -ny } else { ny }) * inv_len;
            let nnz = nz * inv_len;

            let roughness =
                (0.72 - 0.54 * tex.oiliness + 0.08 * (1.0 - weave_mask)).clamp(0.12, 0.92);
            let yarn_r = linear_to_srgb(base_yarn[0]);
            let yarn_g = linear_to_srgb(base_yarn[1]);
            let yarn_b = linear_to_srgb(base_yarn[2]);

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
}
