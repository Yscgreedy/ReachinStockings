//! Coherent strand tangents in a local straight yarn frame. See docs/YARN_DIRECTIONS.md.
use super::{Bundle, Covering, helical_phase_from_parts};
use std::f64::consts::TAU;

pub const VERSION: u32 = 1;

#[derive(Debug, Clone)]
struct Layer {
    signed_pitch: f64,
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
            let pitch = l.pitch(1.);
            if !(pitch > 0. && pitch.is_finite()) {
                return None;
            }
            let omega = l.sign * TAU / pitch;
            let slopes = l
                .fibers
                .iter()
                .map(|f| [(-omega * f.z) as f32, (omega * f.y) as f32])
                .collect::<Box<[_]>>();
            if !slopes.iter().flatten().all(|v| v.is_finite()) {
                return None;
            }
            layers.push(Layer {
                signed_pitch: l.sign * pitch,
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
        self.at_from_origin(stretch, reference_mm, 0.)
    }

    /// As at(), but preserve a small local reference distance separately from
    /// a possibly very large common origin. Each layer reduces the SAME two
    /// coordinates by its own represented reference pitch.
    pub fn at_from_origin(
        &self,
        stretch: f64,
        origin_mm: f64,
        local_mm: f64,
    ) -> Option<impl Iterator<Item = Sample> + '_> {
        if !(0.75..=2.75).contains(&stretch) {
            return None;
        }
        // At most two layers by construction; no query-time allocation.
        let mut phases = [0.; 2];
        for (phase, layer) in phases.iter_mut().zip(self.0.iter()) {
            *phase = helical_phase_from_parts(layer.signed_pitch, origin_mm, local_mm)?;
        }
        let scale = 1. / (stretch * stretch.sqrt());
        Some(
            self.0
                .iter()
                .zip(phases)
                .enumerate()
                .flat_map(move |(i, (l, phase))| {
                    let (s, c) = phase.sin_cos();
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
                            tilt: r.atan().copysign(l.signed_pitch),
                        }
                    })
                }),
        )
    }

    /// Inverse CDF for a caller-supplied uniform variate in [0,1).
    pub fn sample(&self, stretch: f64, reference_mm: f64, u: f64) -> Option<Sample> {
        self.sample_from_origin(stretch, reference_mm, 0., u)
    }

    /// Inverse CDF with split common origin and local reference distance.
    pub fn sample_from_origin(
        &self,
        stretch: f64,
        origin_mm: f64,
        local_mm: f64,
        u: f64,
    ) -> Option<Sample> {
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
        self.at_from_origin(stretch, origin_mm, local_mm)?
            .nth(offset + index)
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
    fn huge_whole_period_preserves_small_separate_local_distance() {
        let mut b = bundle();
        b.process.turns_per_m = 1000.;
        b.layers[0].turns_per_m = 1000.;
        assert_eq!(b.layers[0].pitch(1.), 1.);
        for sign in [-1., 1.] {
            b.layers[0].sign = sign;
            let d = Directions::new(&b).unwrap();
            let zero: Vec<_> = d.at(1.5, 0.).unwrap().collect();
            let quarter: Vec<_> = d.at(1.5, 0.25).unwrap().collect();
            assert!(axis_error(zero[0].axis, quarter[0].axis) > 0.1);
            for origin in [2_f64.powi(56), -2_f64.powi(56), f64::MAX, -f64::MAX] {
                assert_eq!(origin + 0.25, origin);
                assert_eq!(d.at(1.5, origin).unwrap().collect::<Vec<_>>(), zero);
                assert_eq!(
                    d.at_from_origin(1.5, origin, 0.25)
                        .unwrap()
                        .collect::<Vec<_>>(),
                    quarter
                );
                assert_eq!(
                    d.sample_from_origin(1.5, origin, 0.25, 0.),
                    Some(quarter[0])
                );
            }
            assert!(d.at_from_origin(1., 0., f64::NAN).is_none());
            assert!(d.at_from_origin(1., f64::INFINITY, 0.).is_none());
        }
        b.layers[0].turns_per_m = f64::MIN_POSITIVE;
        assert!(Directions::new(&b).is_none());
        assert!(b.layers[0].helical_phase_at(1., 0.).is_none());
    }

    #[test]
    fn unequal_pitches_keep_the_common_origin_and_ordinary_axes() {
        let mut b = bundle();
        b.covering = Covering::DCY;
        let mut outer = b.layers[0].clone();
        b.layers[0].turns_per_m = 900.;
        b.layers[0].sign = -1.;
        outer.turns_per_m = 1800.;
        outer.sign = 1.;
        b.layers.push(outer);
        let d = Directions::new(&b).unwrap();
        let total: f64 = b.layers.iter().map(|l| l.cover_d).sum();
        let large = 2_f64.powi(56);
        assert_ne!(large % b.layers[0].pitch(1.), large % b.layers[1].pitch(1.));
        for origin in [-large, -5.17, -0.137, 0., 0.137, 5.17, large] {
            for local in [0., 0.137, 0.25, 4.75] {
                let stretch = 1.75;
                let samples: Vec<_> = d.at_from_origin(stretch, origin, local).unwrap().collect();
                for sample in &samples {
                    let layer = &b.layers[sample.layer - 1];
                    let f = layer.fibers[sample.filament];
                    let pitch = layer.pitch(1.);
                    let omega = layer.sign * TAU / pitch;
                    // Ordinary coordinates use the old unreduced formula.
                    // Larger origins use a small equivalent layer reference.
                    let reference = if origin.abs() < 1e6 {
                        origin + local
                    } else {
                        origin % pitch + local
                    };
                    let (s, c) = (omega * reference).sin_cos();
                    let scale = 1. / (stretch * stretch.sqrt());
                    let a = f64::from((-omega * f.z) as f32) * scale;
                    let b = f64::from((omega * f.y) as f32) * scale;
                    let y = a * c - b * s;
                    let z = a * s + b * c;
                    let x = 1. / (1. + y.hypot(z).powi(2)).sqrt();
                    assert!(axis_error(sample.axis, [x, y * x, z * x]) < 1e-12);
                    assert_eq!(
                        sample.tilt.is_sign_positive(),
                        layer.sign.is_sign_positive()
                    );
                    assert_eq!(
                        sample.weight,
                        layer.cover_d / total / layer.fibers.len() as f64
                    );
                    let phase = layer.helical_phase_at(origin, local).unwrap();
                    let [actual_y, actual_z] = f.offset(phase);
                    let [expected_y, expected_z] = f.offset(omega * reference);
                    assert!((actual_y - expected_y).abs() + (actual_z - expected_z).abs() < 1e-12);
                }
                assert_eq!(
                    d.sample_from_origin(stretch, origin, local, 0.5),
                    Some(samples[b.layers[0].fibers.len()])
                );
            }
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
