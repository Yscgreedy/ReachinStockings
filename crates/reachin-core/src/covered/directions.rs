//! Coherent strand tangents in a local straight yarn frame. See docs/YARN_DIRECTIONS.md.
use super::{Bundle, Covering};
use std::f64::consts::TAU;

pub const VERSION: u32 = 1;

#[derive(Debug, Clone)]
struct Layer {
    omega: f64,
    weight: f64,
    slopes: Box<[[f32; 2]]>,
}

/// Cover-only mixture. Core (strand zero) is axial and has no cover probability.
#[derive(Debug, Clone)]
pub struct Directions(Box<[Layer]>);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// One-based, matching swatch layer IDs.
    pub layer: usize,
    /// Zero-based within this cover.
    pub filament: usize,
    pub weight: f64,
    /// Unit axis in (spine, normal, binormal), representative with positive X.
    pub axis: [f64; 3],
    /// Signed angle toward the local positive azimuth, radians, modulo pi.
    pub tilt: f64,
}

impl Directions {
    /// Returns None for non-helical bundles. Keep using covered::Table there.
    pub fn new(bundle: &Bundle) -> Option<Self> {
        match bundle.covering {
            Covering::SCY if bundle.layers.len() == 1 => (),
            Covering::DCY if bundle.layers.len() == 2 => (),
            _ => return None,
        }
        let total: f64 = bundle.layers.iter().map(|l| l.cover_d).sum();
        if !total.is_finite() {
            return None;
        }
        let mut layers = Vec::new();
        for l in &bundle.layers {
            if l.is_air_covered()
                || l.fibers.is_empty()
                || !(l.cover_d > 0.
                    && l.turns_per_m > 0.
                    && l.turns_per_m.is_finite()
                    && l.sign.abs() == 1.)
            {
                return None;
            }
            let omega = l.sign * TAU / l.pitch(1.);
            let slopes = l
                .fibers
                .iter()
                .map(|f| [(-omega * f.z) as f32, (omega * f.y) as f32])
                .collect::<Box<[_]>>();
            if !slopes.iter().flatten().all(|v| v.is_finite()) {
                return None;
            }
            layers.push(Layer {
                omega,
                weight: l.cover_d / total,
                slopes,
            });
        }
        Some(Self(layers.into_boxed_slice()))
    }

    /// Resident bytes, including boxed payloads but excluding allocator overhead.
    pub fn bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + std::mem::size_of_val(&*self.0)
            + self
                .0
                .iter()
                .map(|l| std::mem::size_of_val(&*l.slopes))
                .sum::<usize>()
    }

    /// Enumerate the normalized discrete mixture at a common reference distance
    /// in mm. Stretch is axial. No phase randomization or per-query allocation.
    pub fn at(&self, stretch: f64, reference_mm: f64) -> Option<impl Iterator<Item = Sample> + '_> {
        if !(0.75..=2.75).contains(&stretch)
            || !reference_mm.is_finite()
            || self.0.iter().any(|l| !(l.omega * reference_mm).is_finite())
        {
            return None;
        }
        let scale = 1. / (stretch * stretch.sqrt());
        Some(self.0.iter().enumerate().flat_map(move |(i, l)| {
            let (s, c) = (l.omega * reference_mm).sin_cos();
            let weight = l.weight / l.slopes.len() as f64;
            l.slopes.iter().enumerate().map(move |(filament, &[a, b])| {
                let (a, b) = (f64::from(a) * scale, f64::from(b) * scale);
                let y = a * c - b * s;
                let z = a * s + b * c;
                let r = y.hypot(z);
                let x = 1. / (1. + r * r).sqrt();
                Sample {
                    layer: i + 1,
                    filament,
                    weight,
                    axis: [x, y * x, z * x],
                    tilt: r.atan().copysign(l.omega),
                }
            })
        }))
    }

    /// Inverse CDF for a caller-supplied uniform variate in [0,1).
    pub fn sample(&self, stretch: f64, reference_mm: f64, u: f64) -> Option<Sample> {
        if !(0.0..1.0).contains(&u) {
            return None;
        }
        let first = &self.0[0];
        let (layer, offset, local) = if u < first.weight {
            (first, 0, u)
        } else {
            (self.0.get(1)?, first.slopes.len(), u - first.weight)
        };
        let n = layer.slopes.len();
        let index = ((local / layer.weight * n as f64) as usize).min(n - 1);
        self.at(stretch, reference_mm)?.nth(offset + index)
    }
}

/// Acute angular separation in radians for two unit axes, invariant under reversal.
pub fn axis_error([x, y, z]: [f64; 3], [a, b, c]: [f64; 3]) -> f64 {
    (y * c - z * b)
        .hypot(z * a - x * c)
        .hypot(x * b - y * a)
        .atan2((x * a + y * b + z * c).abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::industrial::IndustrialSpec;

    fn bundle() -> Bundle {
        Bundle::from_spec(
            &IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn reversal_period_and_sampling() {
        let b = bundle();
        let d = Directions::new(&b).unwrap();
        let a = d.sample(1.75, 0., 0.).unwrap();
        let p = d.sample(1.75, b.pitch(1.), 0.).unwrap();
        assert!(axis_error(a.axis, p.axis) < 1e-14);
        assert!(axis_error(a.axis, p.axis.map(|v| -v)) < 1e-14);
        assert!(axis_error(a.axis, d.sample(1.75, b.pitch(1.) / 2., 0.).unwrap().axis) > 0.1);
        assert_eq!(d.sample(1., 0., 1. - f64::EPSILON).unwrap().filament, 23);
        assert!(d.sample(1., 0., 1.).is_none());
        assert!(d.at(0.74, 0.).is_none());
        assert!(d.at(1., f64::NAN).is_none());
        for (i, s) in d.at(1., -0.1).unwrap().enumerate() {
            assert_eq!(Some(s), d.sample(1., -0.1, (i as f64 + 0.5) / 24.));
        }
    }

    #[test]
    fn opposing_equal_radius_control_preserves_both_modes() {
        let mut b = bundle();
        b.covering = Covering::DCY;
        let mut opposite = b.layers[0].clone();
        opposite.sign *= -1.;
        b.layers.push(opposite);
        assert!(b.moments(1., 0.)[2].abs() < 1e-7);
        let d = Directions::new(&b).unwrap();
        let samples: Vec<_> = d.at(1., 0.).unwrap().collect();
        assert_eq!(d.sample(1., 0., 0.5), Some(samples[24]));
        assert!((samples.iter().map(|s| s.weight).sum::<f64>() - 1.).abs() < 1e-14);
        for (a, b) in samples[..24].iter().zip(&samples[24..]) {
            assert_eq!(a.tilt, -b.tilt);
            assert!(a.tilt > 0.1 && a.layer != b.layer);
        }
        b.covering = Covering::ACY;
        assert!(Directions::new(&b).is_none());
    }
}
