//! Rate-independent uniaxial coupon model. Forces apply to the whole specimen.
//! A new specimen needs its own fit and a separate loading history.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spring {
    pub slack_mm: f64,
    /// One gives a purely elastic spring. Lower values permit sliding.
    pub gain: f64,
    pub stiffness_n_per_mm: f64,
}

#[derive(Clone, Debug)]
pub struct Tension {
    elements: Vec<(Spring, f64)>,
    previous_mm: f64,
}

impl Tension {
    /// Initialize on the loading envelope at the first measured height.
    pub fn new(springs: &[Spring], height_mm: f64) -> Option<Self> {
        if springs.is_empty()
            || !height_mm.is_finite()
            || height_mm < 0.0
            || springs.iter().any(|s| {
                !s.slack_mm.is_finite()
                    || s.slack_mm < 0.0
                    || !(0.0 < s.gain && s.gain <= 1.0)
                    || !s.stiffness_n_per_mm.is_finite()
                    || s.stiffness_n_per_mm < 0.0
            })
        {
            return None;
        }
        Some(Self {
            elements: springs
                .iter()
                .map(|&s| (s, s.gain * (height_mm - s.slack_mm).max(0.0)))
                .collect(),
            previous_mm: height_mm,
        })
    }

    /// Evaluate a solver trial without committing an intermediate iterate.
    /// Disabling history preserves the measured loading envelope.
    pub fn trial_force(&self, height_mm: f64, history: bool) -> f64 {
        let delta = height_mm - self.previous_mm;
        self.elements
            .iter()
            .map(|(s, extension)| {
                let limit = s.gain * (height_mm - s.slack_mm).max(0.0);
                let x = if history {
                    (extension + delta).clamp(0.0, limit)
                } else {
                    limit
                };
                x * s.stiffness_n_per_mm
            })
            .sum()
    }

    /// Advance in acquisition order and return tensile force in newtons.
    pub fn advance(&mut self, height_mm: f64) -> Option<f64> {
        if !height_mm.is_finite() || height_mm < 0.0 {
            return None;
        }
        let delta = height_mm - self.previous_mm;
        self.previous_mm = height_mm;
        let mut force = 0.0;
        for (s, extension) in &mut self.elements {
            let limit = s.gain * (height_mm - s.slack_mm).max(0.0);
            *extension = (*extension + delta).clamp(0.0, limit);
            force += *extension * s.stiffness_n_per_mm;
        }
        Some(force)
    }
}

/// Calibration dimensions belong to the coupon, not to the garment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Axis {
    pub gauge_mm: f64,
    pub width_mm: f64,
    pub springs: Vec<Spring>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub hoop: Axis,
    pub axial: Axis,
    pub stiffness_scale: [f32; 2],
    pub previous_peak: [f32; 2],
    pub coupling_n_m: f32,
    #[serde(default)]
    pub shear_n_m: f32,
    #[serde(default)]
    pub poisson: f32,
    #[serde(default)]
    pub contact: bool,
    pub half_response_n_m: f32,
}

/// Default nominal biaxial tension profile with static contact enabled.
/// Values mirror `docs/tension-v1.json` (nominal, not target-hosiery measured).
pub fn default_nominal_profile() -> Profile {
    Profile {
        hoop: Axis {
            gauge_mm: 100.0,
            width_mm: 50.0,
            springs: vec![
                Spring {
                    slack_mm: 100.0,
                    gain: 1.0,
                    stiffness_n_per_mm: 0.01,
                },
                Spring {
                    slack_mm: 100.0,
                    gain: 0.4,
                    stiffness_n_per_mm: 0.05,
                },
                Spring {
                    slack_mm: 135.0,
                    gain: 0.5,
                    stiffness_n_per_mm: 0.1,
                },
            ],
        },
        axial: Axis {
            gauge_mm: 100.0,
            width_mm: 50.0,
            springs: vec![
                Spring {
                    slack_mm: 100.0,
                    gain: 1.0,
                    stiffness_n_per_mm: 0.015,
                },
                Spring {
                    slack_mm: 100.0,
                    gain: 0.4,
                    stiffness_n_per_mm: 0.075,
                },
                Spring {
                    slack_mm: 135.0,
                    gain: 0.5,
                    stiffness_n_per_mm: 0.15,
                },
            ],
        },
        stiffness_scale: [1.0, 1.0],
        previous_peak: [1.0, 1.0],
        coupling_n_m: 5.0,
        shear_n_m: 4.0,
        poisson: 0.3,
        contact: true,
        half_response_n_m: 30.0,
    }
}

impl Default for Profile {
    fn default() -> Self {
        default_nominal_profile()
    }
}

/// Each row holds two nominal membrane tensions (N/m) at 1+i/32 stretch.
/// Row zero also carries the cross stiffness and optical response scale.
#[derive(Clone, Copy)]
pub struct Table(pub [[f32; 4]; 65]);

impl Profile {
    pub fn validate(&self) -> Result<(), String> {
        for axis in [&self.hoop, &self.axial] {
            if !(0.01..=100000.).contains(&axis.gauge_mm)
                || !(0.01..=100000.).contains(&axis.width_mm)
                || axis.springs.is_empty()
                || axis.springs.len() > 128
                || axis.springs.iter().any(|s| {
                    !(1.0..3.).contains(&(s.slack_mm / axis.gauge_mm))
                        || !(0.0 < s.gain && s.gain <= 1.)
                        || !(0.0 < s.stiffness_n_per_mm && s.stiffness_n_per_mm <= 1e6)
                })
            {
                return Err("请检查张力试样尺寸和弹簧参数".into());
            }
        }
        if self.previous_peak.iter().any(|p| !(1.0..=3.).contains(p))
            || self
                .stiffness_scale
                .iter()
                .any(|v| !(0.001..=1000.).contains(v))
            || !(0.0..=1e6).contains(&self.shear_n_m)
            || !(0.0..=0.95).contains(&self.poisson)
            || !(0.0..=1e6).contains(&self.coupling_n_m)
            || !(0.001..=1e6).contains(&self.half_response_n_m)
        {
            return Err("请检查刚度、峰值（1–3）、耦合、泊松比（0–0.95）及光学响应".into());
        }
        Ok(())
    }

    pub fn table(&self) -> Option<Table> {
        self.validate().ok()?;
        let mut rows = [[0.; 4]; 65];
        for (j, axis) in [&self.hoop, &self.axial].iter().enumerate() {
            let peak = axis.gauge_mm * f64::from(self.previous_peak[j]);
            let loaded = Tension::new(&axis.springs, peak)?;
            for (i, row) in rows.iter_mut().enumerate() {
                // Each texel follows its own path from the same prescribed peak.
                let force = loaded
                    .clone()
                    .advance(axis.gauge_mm * (1. + i as f64 / 32.))?;
                row[j] = (1000. * force / axis.width_mm) as f32 * self.stiffness_scale[j];
            }
        }
        rows[0][2] = self.coupling_n_m;
        rows[0][3] = self.half_response_n_m;
        rows[1][2] = self.shear_n_m;
        rows[1][3] = self.poisson;
        Some(Table(rows))
    }
}

impl Table {
    pub fn loads(&self, stretch: [f32; 2]) -> [f32; 2] {
        let [a, b, _] = self.stress(stretch, 0.);
        [a.max(0.), b.max(0.)]
    }

    /// Nominal resultants conjugate to axial stretches and the cosine shear.
    /// Signed compression is retained here for the free-edge equilibrium.
    pub fn stress(&self, stretch: [f32; 2], shear: f32) -> [f32; 3] {
        let strain = stretch.map(|x| (x - 1.).clamp(-1., 2.));
        let [_, _, g, nu] = self.0[1];
        let modulus = 2. * g / (1. - nu);
        let e = stretch.map(|v| (v - 1.).clamp(0., 2.));
        // Gradient of K/2 * e_u² * e_v² in the tensile quadrant.
        let cross = self.0[0][2] * e[0] * e[1];
        std::array::from_fn(|j| {
            if j == 2 {
                return g * shear.clamp(-1., 1.);
            }
            let f = e[j] * 32.;
            let i = (f as usize).min(63);
            let a = self.0[i][j];
            a + (self.0[i + 1][j] - a) * (f - i as f32)
                + cross * e[1 - j]
                + modulus * (strain[j] + nu * strain[1 - j])
        })
    }

    /// Free lateral stretch at zero transverse resultant for a tensile test.
    pub fn free_transverse(&self, axial: f32) -> f32 {
        if self.0[1][2] == 0. {
            return 1.;
        }
        (1. - self.0[1][3] * (axial - 1.).clamp(0., 2.)).max(0.05)
    }

    /// Integral of the tabulated branch plus the elastic coupling potential.
    /// It is path-dependent and is not the stored energy after sliding.
    pub fn branch_work(&self, stretch: [f32; 2], shear: f32) -> f32 {
        let [x, y] = stretch.map(|v| (v - 1.).clamp(-1., 2.));
        let [_, _, g, nu] = self.0[1];
        let mut work = g / (1. - nu) * (x * x + y * y + 2. * nu * x * y)
            + 0.5 * g * shear.clamp(-1., 1.).powi(2)
            + 0.5 * self.0[0][2] * (x.max(0.) * y.max(0.)).powi(2);
        for (j, e) in [x, y].into_iter().enumerate() {
            for i in 0..64 {
                let t = (e * 32. - i as f32).clamp(0., 1.);
                if t == 0. {
                    break;
                }
                let a = self.0[i][j];
                work += t * (a + 0.5 * t * (self.0[i + 1][j] - a)) / 32.;
            }
        }
        work
    }

    /// Bounded total tension response and signed opening bias.
    pub fn response(&self, stretch: [f32; 2]) -> [f32; 2] {
        self.response_at(stretch, 0.)
    }

    pub fn response_at(&self, stretch: [f32; 2], shear: f32) -> [f32; 2] {
        let [u, v, q] = self.stress(stretch, shear);
        let (u, v) = (u.max(0.), v.max(0.));
        let sum = u + v + q.abs();
        let d = sum + self.0[0][3];
        [sum / d, (u - v) / d]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spring(gain: f64) -> Spring {
        Spring {
            slack_mm: 10.,
            gain,
            stiffness_n_per_mm: 2.,
        }
    }

    #[test]
    fn table_units_coupling_and_unloading() {
        let mut p =
            crate::industrial::IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json"))
                .unwrap()
                .tension
                .unwrap();
        let t = p.table().unwrap();
        let free = t.free_transverse(1.6);
        assert!(free < 1. && t.stress([free, 1.6], 0.)[0].abs() < 1e-5);
        let state = [1.34, 1.53, -0.23];
        for (j, expected) in t
            .stress([state[0], state[1]], state[2])
            .into_iter()
            .enumerate()
        {
            let work = |h| {
                let mut a = state;
                a[j] += h;
                t.branch_work([a[0], a[1]], a[2])
            };
            assert!(((work(0.001) - work(-0.001)) / 0.002 - expected).abs() < 0.02);
        }
        p.shear_n_m = 0.;
        let t = p.table().unwrap();
        assert_eq!(t.loads([0.5, 1.]), [0.; 2]);
        // 2.25 N on a 50 mm wide strip.
        assert!((t.loads([1.5, 1.])[0] - 45.).abs() < 1e-4);
        assert_eq!(t.loads([4., 4.]), t.loads([3., 3.]));
        assert!(t.loads([1.5; 2])[0] > t.loads([1.5, 1.])[0]);
        assert!(t.response([1.5, 1.])[1] > 0.);
        assert!(t.response([1., 1.5])[1] < 0.);
        p.previous_peak = [2., 1.];
        let returned = p.table().unwrap();
        assert!(returned.loads([1.5, 1.])[0] < 45.);
        assert_eq!(returned.loads([2.5, 1.]), t.loads([2.5, 1.]));
        p.hoop.width_mm = 0.;
        assert!(p.table().is_none());
    }

    #[test]
    fn high_poisson_knit_plane_stress_is_valid_and_positive() {
        let mut p =
            crate::industrial::IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json"))
                .unwrap()
                .tension
                .unwrap();
        p.poisson = 0.80;
        assert!(p.validate().is_ok());
        let t = p.table().unwrap();
        let free = t.free_transverse(1.6);
        assert!(free > 0.05 && t.stress([free, 1.6], 0.)[0].abs() < 1e-5);
        assert_eq!(t.free_transverse(3.0), 0.05);
        let state = [1.34, 1.53, -0.23];
        for (j, expected) in t
            .stress([state[0], state[1]], state[2])
            .into_iter()
            .enumerate()
        {
            let work = |h| {
                let mut a = state;
                a[j] += h;
                t.branch_work([a[0], a[1]], a[2])
            };
            assert!(((work(0.001) - work(-0.001)) / 0.002 - expected).abs() < 0.02);
        }
        p.poisson = 0.96;
        assert!(p.validate().is_err());
    }

    #[test]
    fn elastic_retraces_and_slack_never_pushes() {
        let mut model = Tension::new(&[spring(1.)], 8.).unwrap();
        for (x, force) in [(12., 4.), (14., 8.), (12., 4.), (8., 0.)] {
            assert_eq!(model.advance(x), Some(force));
        }
    }

    #[test]
    fn sliding_remembers_reversals_and_ignores_invalid_steps() {
        assert!(Tension::new(&[spring(1.1)], 10.).is_none());
        let mut model = Tension::new(&[spring(0.5)], 10.).unwrap();
        for (x, force) in [
            (13., 3.),
            (14., 4.),
            (13., 2.),
            (13., 2.),
            (13.5, 3.),
            (10., 0.),
        ] {
            assert_eq!(model.advance(f64::NAN), None);
            assert_eq!(model.advance(x), Some(force));
        }
    }
}
