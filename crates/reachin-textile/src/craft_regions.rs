//! Feathered toe/heel weights used by the legacy textile baker.

use std::f32::consts::TAU;

use reachin_core::{Recipe, product_compiler::zones::CraftSample};

pub(crate) fn gusset_weight(v: f32) -> f32 {
    active(smoothstep(0.905, 0.965, v))
}

/// Mapped garment UV, valid triangle coverage and signed +U/+V unit
/// derivatives supplied by the Craft Regions V1 producer.
pub fn legacy_zone_sample(
    recipe: &Recipe,
    [u, v]: [f32; 2],
    covered: bool,
    directions: Option<[[f32; 3]; 2]>,
) -> Option<CraftSample> {
    let [start, end] = recipe.silhouette.coverage_bounds();
    if !covered || !u.is_finite() || !(start..=end).contains(&v) {
        return None;
    }
    let t = &recipe.textile;
    let sample = CraftSample {
        toe_heel: reinforcement_weights(u, v, [t.reinforced_toe, t.reinforced_heel]),
        gusset: if t.reinforced_gusset {
            gusset_weight(v)
        } else {
            0.
        },
        directions: directions?,
    };
    sample.valid().then_some(sample)
}

#[inline]
fn active(weight: f32) -> f32 {
    if weight > 0.001 { weight } else { 0.0 }
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Opt-in toe and heel process weights on the periodic garment chart.
/// U is circumferential (wraps at one); V is the longitudinal mesh parameter.
/// This function does not apply a cut or certify mesh coverage.
#[inline]
pub fn reinforcement_weights(u: f32, v: f32, enabled: [bool; 2]) -> [f32; 2] {
    let u = u.rem_euclid(1.0);
    let toe = if enabled[0] {
        let toe_s = 1.0 - smoothstep(0.020, 0.056, v);
        let toe_front = 0.45 + 0.55 * smoothstep(-0.35, 0.25, (u * TAU).cos());
        active(toe_s * toe_front)
    } else {
        0.0
    };
    let heel = if enabled[1] {
        let t = ((v - 0.025) / 0.075).clamp(0.0, 1.0);
        let heel_w = 0.16 + (0.075 - 0.16) * t;
        let dx = (u - 0.5).abs() / heel_w;
        let dy = (v - 0.052) / 0.044;
        let d_heel = (dx * dx + dy * dy).sqrt();
        active(1.0 - smoothstep(0.62, 1.02, d_heel))
    } else {
        0.0
    };
    [toe, heel]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_migration_preserves_masks_signed_axes_and_missing_coverage() {
        let mut recipe = Recipe::default();
        recipe.silhouette.s_end = 1.;
        let axes = [[-1., 0., 0.], [0., 1., 0.]];
        for bits in 0..8 {
            let enabled = [bits & 1 != 0, bits & 2 != 0];
            [
                recipe.textile.reinforced_toe,
                recipe.textile.reinforced_heel,
            ] = enabled;
            recipe.textile.reinforced_gusset = bits & 4 != 0;
            for uv in [[0., 0.01], [0.5, 0.052], [-0.1, 0.94], [0.7, 0.98]] {
                let mapped = legacy_zone_sample(&recipe, uv, true, Some(axes)).unwrap();
                assert_eq!(
                    mapped.toe_heel,
                    reinforcement_weights(uv[0], uv[1], enabled)
                );
                assert_eq!(mapped.directions, axes);
                let old = smoothstep(0.905, 0.965, uv[1]);
                assert_eq!(
                    mapped.gusset,
                    if bits & 4 != 0 && old > 0.001 {
                        old
                    } else {
                        0.
                    }
                );
            }
        }
        let uv = [0., 0.01];
        assert!(legacy_zone_sample(&recipe, uv, false, Some(axes)).is_none());
        assert!(legacy_zone_sample(&recipe, uv, true, None).is_none());
        assert!(legacy_zone_sample(&recipe, uv, true, Some([axes[0]; 2])).is_none());
        recipe.silhouette.open_toe = true;
        assert!(legacy_zone_sample(&recipe, uv, true, Some(axes)).is_none());
    }

    #[test]
    fn front_join_is_periodic_and_toe_heel_switches_are_independent() {
        for [u, v] in [[0.0, 0.03], [0.125, 0.02], [0.5, 0.052]] {
            let both = reinforcement_weights(u, v, [true; 2]);
            assert_eq!(both, reinforcement_weights(u - 1.0, v, [true; 2]));
            assert_eq!(both, reinforcement_weights(u + 1.0, v, [true; 2]));
            assert_eq!([both[0], 0.0], reinforcement_weights(u, v, [true, false]));
            assert_eq!([0.0, both[1]], reinforcement_weights(u, v, [false, true]));
        }
        assert_eq!(reinforcement_weights(0.0, 0.01, [true; 2]), [1.0, 0.0]);
        assert_eq!(reinforcement_weights(0.5, 0.052, [false, true]), [0.0, 1.0]);
        assert_eq!(reinforcement_weights(0.5, 0.2, [true; 2]), [0.0, 0.0]);
    }
}
