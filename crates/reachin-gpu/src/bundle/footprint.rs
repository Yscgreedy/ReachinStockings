//! Analytic Gaussian filtering of a synthetic two-direction stitch (#145).
use super::{Preview, lookup};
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
        (2. * TAU * cell[k]).cos() * (-0.5 * q * q * (dx[k] * dx[k] + dy[k] * dy[k])).exp()
    };
    (wave(1) - wave(0)) * 0.5
}

/// Split each layer's contribution before scattering. Evaluate the visibility
/// interpolant in each displaced frame. Never average angles across layers.
pub fn split(
    table: &Preview,
    sd: [f32; 2],
    signal: f32,
    v: [f32; 3],
    l: [f32; 3],
) -> [[f32; 4]; 6] {
    std::array::from_fn(|i| {
        let layer = i % 3;
        let sign = if i < 3 { 1. } else { -1. };
        let offset = sign * [0., sd[0], sd[1]][layer];
        let (s, c) = offset.sin_cos();
        let rotate = |[x, y, z]: [f32; 3]| [x * c + y * s, y * c - x * s, z];
        let mut m = lookup(table, rotate(v), rotate(l))[layer];
        m[0] += offset;
        m[1] *= 0.5 * (1. + sign * signal.clamp(-1., 1.));
        m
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
}
