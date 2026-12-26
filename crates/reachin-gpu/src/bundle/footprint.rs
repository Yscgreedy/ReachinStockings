//! Analytic Gaussian filtering of a synthetic two-direction stitch (#145).
use super::{Groups, Preview, lookup};
use reachin_textile::optics::bundle::Mode;
use reachin_core::{
    covered::{Bundle, directions::Directions},
    industrial::IndustrialSpec,
};
use std::f32::consts::TAU;

/// RMS deviation about each #146 mean in the same unrolled chart.
/// Core deviation is zero. Both covers use the unit-stretch preview.
pub fn deviations(spec: &IndustrialSpec) -> Option<[f32; 2]> {
    let bundle = Bundle::from_spec(spec)?;
    let dirs = Directions::new(&bundle)?;
    let mut moments = [[0_f64; 3]; 2];
    for atom in dirs.at(1., 0.)? {
        let [m, x, y] = &mut moments[atom.layer - 1];
        *m += atom.weight;
        *x += atom.weight * atom.tilt;
        *y += atom.weight * atom.tilt * atom.tilt;
    }
    Some(moments.map(|[m, x, y]| {
        if m > 0. {
            (y / m - (x / m).powi(2)).max(0.).sqrt() as f32
        } else {
            0.
        }
    }))
}

/// Cell center and screen derivatives in stitches. Gaussian sigma = 0.6 pixels.
/// A degenerate differential gives the unfiltered point value.
pub fn signal(cell: [f32; 2], dx: [f32; 2], dy: [f32; 2]) -> f32 {
    let wave = |k: usize| {
        let q = 2. * TAU * 0.6;
        // Center the represented phase before converting it to radians. The
        // integer shift does not change either unwrapped screen derivative.
        let phase = cell[k] - cell[k].round();
        (2. * TAU * phase).cos() * (-0.5 * q * q * (dx[k] * dx[k] + dy[k] * dy[k])).exp()
    };
    (wave(1) - wave(0)) * 0.5
}

// Two equal-sample common-frame nodes, symmetric about their midpoint.
// Blend complete valid support tables; their effective weights already
// include conditional support and must not be normalized a second time.
fn coherent_groups(a: Groups, b: Groups, offsets: [f32; 2]) -> Groups {
    let angles = [0., offsets[0], offsets[1]];
    std::array::from_fn(|i| Mode {
        angle: a[i].angle + angles[i],
        incident_r: 0.5 * (a[i].incident_r + b[i].incident_r),
        view_r: 0.5 * (a[i].view_r + b[i].view_r),
        view_t: 0.5 * (a[i].view_t + b[i].view_t),
    })
}

fn displaced_groups(table: &Preview, offsets: [f32; 2], v: [f32; 3], l: [f32; 3]) -> Groups {
    let at = |offset: f32| {
        let (s, c) = offset.sin_cos();
        let rotate = |[x, y, z]: [f32; 3]| [x * c + y * s, y * c - x * s, z];
        lookup(table, rotate(v), rotate(l))
    };
    coherent_groups(at(offsets[0]), at(offsets[1]), offsets)
}

/// Mix two synthetic directional endpoints. Each endpoint uses a coherent
/// convex support table, then retains the independent layer tilt offsets.
/// No support is inferred from the escaped coefficients themselves.
pub fn split(
    table: &Preview,
    sd: [f32; 2],
    signal: f32,
    v: [f32; 3],
    l: [f32; 3],
) -> [Mode; 6] {
    let positive = displaced_groups(table, sd, v, l);
    let negative = displaced_groups(table, sd.map(|x| -x), v, l);
    let plus = 0.5 * (1. + signal.clamp(-1., 1.));
    std::array::from_fn(|i| {
        let (mut mode, weight) = if i < 3 {
            (positive[i], plus)
        } else {
            (negative[i - 3], 1. - plus)
        };
        mode.incident_r *= weight;
        mode.view_r *= weight;
        mode.view_t *= weight;
        mode
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn periodic_and_anisotropic() {
        let p = [0.25, 0.];
        let d = [0.4, 0.];
        assert!((signal(p, d, [0.; 2]) - signal([1.25, -1.], d, [0.; 2])).abs() < 1e-6);
        assert_eq!(signal(p, d, [0.; 2]), signal(p, [0.; 2], d));
        assert!((signal(p, d, [0.; 2]) - 0.5).abs() < 0.01);
        assert_eq!(signal(p, [0.; 2], [0.; 2]), 1.);
        assert!(signal(p, d, [0., 0.4]) < 0.02);
    }

    #[test]
    fn coherent_support_mixture_not_independent_rows() {
        use reachin_textile::optics::bundle::validate;
        let active = Mode::from_packed([0., 1., 1., 1.]);
        let zero = Mode::default();
        let a = [active, zero, zero];
        let b = [zero, active, zero];
        assert!(validate(&a).is_ok() && validate(&b).is_ok());
        // Each row separately looks valid; selecting one from each full
        // normalization would invent twice the covered-ray support.
        assert!(validate(&[a[0], b[1], zero]).is_err());
        let group = coherent_groups(a, b, [0.1, 0.2]);
        assert!(validate(&group).is_ok());
        assert_eq!(group[0].packed(), [0., 0.5, 0.5, 0.5]);
        assert_eq!(group[1].packed(), [0.1, 0.5, 0.5, 0.5]);
        assert_eq!(group[2].packed(), [0.2, 0., 0., 0.]);
        let negative = coherent_groups(a, b, [-0.1, -0.2]);
        assert_eq!(negative[1].packed(), [-0.1, 0.5, 0.5, 0.5]);
        assert!(validate(&negative).is_ok());
    }

    #[test]
    fn periodic_large_represented_cells() {
        let zero = [0.; 2];
        assert!((signal([0.125, 0.], zero, zero) - 0.5).abs() < 1e-6);
        for (p, dx, dy) in [
            ([0.125, 0.], zero, zero),
            ([0.125, -0.25], [0.03125, 0.25], [-0.125, 0.0625]),
        ] {
            let expected = signal(p, dx, dy);
            for origin in [-1e6, -2160., -400., 400., 2160., 1e6] {
                let translated = [p[0] + origin, p[1] - origin];
                assert_eq!([translated[0] - origin, translated[1] + origin], p);
                assert!((signal(translated, dx, dy) - expected).abs() < 1e-6);
            }
        }
        // Opposite sides of the integer/half-integer reduction seam, using
        // increments exactly representable at the translated chart scale.
        for p in [[-1. / 2048., 0.25], [1. / 2048., -0.25], [0.5, -0.5]] {
            let dx = [0.03125, 0.25];
            let dy = [-0.125, 0.0625];
            let expected = signal(p, dx, dy);
            for origin in [-2160., 2160.] {
                let translated = [p[0] + origin, p[1] - origin];
                assert_eq!([translated[0] - origin, translated[1] + origin], p);
                assert!((signal(translated, dx, dy) - expected).abs() < 1e-6);
            }
        }
        // A full-stitch differential must still attenuate the harmonic;
        // wrapping derivatives would incorrectly return the point value 1.
        assert!((signal([0.25, 0.], [1., 0.], zero) - 0.5).abs() < 1e-6);
        for extreme in [-f32::MAX, -1e38, 1e38, f32::MAX] {
            assert!((signal([0.125, extreme], zero, zero) - 0.5).abs() < 1e-6);
            assert!((signal([extreme, 0.125], zero, zero) + 0.5).abs() < 1e-6);
        }
    }
}
