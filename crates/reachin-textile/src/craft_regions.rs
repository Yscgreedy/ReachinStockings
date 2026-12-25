//! Feathered toe/heel weights used by the legacy textile baker.

use std::f32::consts::TAU;

use crate::baker::smoothstep;

#[inline]
fn active(weight: f32) -> f32 {
    if weight > 0.001 { weight } else { 0.0 }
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
