//! Top-welt motif and material response shared in meaning with the production
//! Studio shader (geometry_patterns.wgsl). CPU baking uses the texel footprint;
//! screen rendering uses the fragment footprint.

use crate::smoothstep;
use std::f32::consts::TAU;

#[inline]
fn fract(value: f32) -> f32 {
    value - value.floor()
}

/// Nominal design-plane coverage, floral relief, and silicone accent mask.
/// Fixed integer circumferential periods ensure a continuous U seam.
pub fn lace_sample(u: f32, s: f32, s_end: f32, welt_h: f32, footprint: [f32; 2]) -> [f32; 3] {
    let d = s_end - s;
    if d < 0.0 || d > welt_h {
        return [0.0; 3];
    }
    let t = d / welt_h.max(0.001);
    let fw_u = footprint[0];
    let fw_t = footprint[1] / welt_h.max(0.001);

    let scallops = (u * 14.0 * TAU).sin().abs();
    let scallop_edge = 0.84 - 0.13 * scallops;
    let edge_aa = (fw_t * 1.1).max(0.015);
    let edge_cut = 1.0 - smoothstep(scallop_edge - edge_aa, scallop_edge + edge_aa, t);
    let picot = smoothstep(0.65, 0.92, (u * 56.0 * TAU).sin().abs())
        * (1.0 - smoothstep(0.015, 0.055, (t - scallop_edge).abs()));

    let t1 = (fract(u * 34.0 + t * 5.2) - 0.5).abs();
    let t2 = (fract(u * 34.0 - t * 5.2) - 0.5).abs();
    let tulle_aa = (fw_u * 34.0).max(fw_t * 5.2).clamp(0.02, 0.22);
    let tulle = (1.0 - smoothstep(0.045, 0.045 + tulle_aa, t1.min(t2))) * 0.62;

    let cell_u = fract(u * 14.0) - 0.5;
    let cell_t = (t - 0.50) * 1.15;
    let r_med = (cell_u * cell_u + cell_t * cell_t).sqrt();
    let ang = cell_t.atan2(cell_u);
    let petals = 0.5 + 0.5 * (ang * 6.0).cos();
    let outer_ring = 1.0 - smoothstep(0.05, 0.11, (r_med - (0.20 + 0.045 * petals)).abs());
    let center_bud = 1.0 - smoothstep(0.045, 0.095, r_med);
    let secondary_u = cell_u.abs() - 0.36;
    let secondary_t = (t - 0.64) * 1.3;
    let secondary = 1.0 - smoothstep(0.04, 0.085,
        (secondary_u * secondary_u + secondary_t * secondary_t).sqrt());
    let floral = (outer_ring * 0.85 + center_bud + secondary * 0.72).clamp(0.0, 1.0);

    let solid_band = 1.0 - smoothstep(0.18, 0.28, t);
    let rib_trim = (1.0 - smoothstep(0.015, 0.045, (t - 0.23).abs())) * 0.85;
    let silicone = (1.0 - smoothstep(0.02, 0.065, (t - 0.085).abs()))
        * (0.75 + 0.25 * (u * 2.0 * TAU).sin())
        + (1.0 - smoothstep(0.015, 0.05, (t - 0.155).abs())) * 0.65;
    let alpha = (solid_band + edge_cut * tulle.max(floral * 0.96).max(rib_trim).max(picot * 0.9))
        .clamp(0.0, 1.0);
    let relief = (floral * 0.85 + rib_trim * 0.75 + picot * 0.6 + tulle * 0.25)
        .clamp(0.0, 1.0) * alpha;
    [alpha, relief, silicone.clamp(0.0, 1.0)]
}

/// Normal-incidence/static opacity (export), or optical coverage input (GPU),
/// denier, and axial normal delta. The final host view-dependent BSDF and
/// Studio-only silicone reflection are not represented by these inputs.
pub fn lace_material(base_cover: f32, denier: f32, sample: [f32; 3]) -> [f32; 3] {
    [
        sample[0].max(base_cover * 0.16),
        denier.max(128.0 * sample[0]),
        sample[1] * 0.40,
    ]
}

/// Opaque knitted cuff: bounded material response and elastic rim relief.
pub fn solid_material(base_cover: f32, denier: f32, t: f32) -> [f32; 3] {
    let top = (t - 0.08) / 0.09;
    let bottom = (t - 0.92) / 0.09;
    [
        // Preserve the frozen export static-opacity contract (242/255).
        base_cover.max(0.95),
        (denier * 2.3).clamp(120.0, 180.0),
        (-top * top).exp() * 0.42 - (-bottom * bottom).exp() * 0.36,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welt_has_repeatable_open_tulle_floral_relief_and_elastic_rims() {
        let mut open = 0;
        let mut floral = 0;
        for y in 0..65 {
            for x in 0..256 {
                let u = x as f32 / 256.0;
                let s = 0.78 - 0.065 * y as f32 / 64.0;
                let a = lace_sample(u, s, 0.78, 0.065, [1.0 / 1024.0; 2]);
                let b = lace_sample(u + 1.0, s, 0.78, 0.065, [1.0 / 1024.0; 2]);
                assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001));
                if y > 20 && y < 45 {
                    open += usize::from(a[0] < 0.10);
                    floral += usize::from(a[0] > 0.90 && a[1] > 0.6);
                }
            }
        }
        assert!(open > 50 && floral > 50, "open={open}, floral={floral}");
        assert_eq!(lace_sample(0.1, 0.8, 0.78, 0.065, [0.001; 2]), [0.0; 3]);
        assert_eq!(lace_sample(0.1, 0.6, 0.78, 0.065, [0.001; 2]), [0.0; 3]);
        assert_eq!(solid_material(0.2, 20.0, 0.5)[0], 0.95);
        assert_eq!(solid_material(0.2, 20.0, 0.5)[1], 120.0);
        assert_eq!(solid_material(0.2, 180.0, 0.5)[1], 180.0);
        assert!(solid_material(0.2, 20.0, 0.08)[2] > 0.41);
        assert!(solid_material(0.2, 20.0, 0.92)[2] < -0.35);
    }

    #[test]
    fn baked_welt_retains_holes_and_solid_denier_floor() {
        let mut recipe = reachin_core::Recipe {
            silhouette: Default::default(),
            ..Default::default()
        };
        recipe.textile.denier = 20.0;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.silhouette.lace_welt = true;
        let lace = crate::bake_textile_maps(&recipe);
        recipe.silhouette.lace_welt = false;
        let solid = crate::bake_textile_maps(&recipe);
        let [_, s_end] = recipe.silhouette.coverage_bounds();
        let mut holes = 0;
        let mut dense = 0;
        for y in 0..256 {
            let s = 1.0 - (y as f32 + 0.5) / 256.0;
            let t = (s_end - s) / recipe.silhouette.welt_height;
            if !(0.33..0.65).contains(&t) {
                continue;
            }
            for x in 0..256 {
                let idx = (y * 256 + x) * 4;
                let u = (x as f32 + 0.5) / 256.0;
                let a = lace_sample(u, s, s_end, recipe.silhouette.welt_height, [1.0 / 256.0; 2]);
                if a[0] < 0.10 {
                    assert!(lace.base_color.pixels[idx + 3] <= 41);
                    holes += 1;
                }
                if a[0] > 0.90 {
                    assert!(lace.base_color.pixels[idx + 3] >= 229);
                    dense += 1;
                }
                assert!(solid.base_color.pixels[idx + 3] >= 242);
                assert!(solid.denier_stretch_alpha.pixels[idx] >= 170);
            }
        }
        assert!(holes > 0 && dense > 0, "holes={holes} dense={dense}");
    }
}
