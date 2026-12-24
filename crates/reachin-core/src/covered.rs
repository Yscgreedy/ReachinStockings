//! Single-covered yarn. All geometry uses millimetres and the drafted core
//! as the reference axis. The yarn is phase averaged before raster shading.
use crate::industrial::{Covering, IndustrialSpec};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum Hand {
    S,
    Z,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Process {
    pub draft: f64,
    pub turns_per_m: f64,
    pub hand: Hand,
    pub reference_mm: f64,
    pub core_kg_m3: f64,
    pub cover_kg_m3: f64,
}

impl Process {
    pub(crate) fn validate(self, s: &IndustrialSpec) -> Result<(), String> {
        if s.covering != Covering::SCY {
            return Err("scy requires SCY covering".into());
        }
        for (name, x, lo, hi) in [
            ("draft", self.draft, 1., 20.),
            ("turns_per_m", self.turns_per_m, 1., 20000.),
            ("reference_mm", self.reference_mm, 0.01, 1000.),
            ("core_kg_m3", self.core_kg_m3, 100., 10000.),
            ("cover_kg_m3", self.cover_kg_m3, 100., 10000.),
        ] {
            if !(lo..=hi).contains(&x) {
                return Err(format!("scy.{name} must be in {lo}..={hi}"));
            }
        }
        if s.components[1].filaments > 512
            || s.components
                .iter()
                .any(|y| !(0.001..=100000.).contains(&y.denier()))
        {
            return Err(
                "SCY supports up to 512 cover filaments and 0.001..100000 D per component".into(),
            );
        }
        Ok(())
    }
    pub fn sign(self) -> f64 {
        match self.hand {
            Hand::S => -1.,
            Hand::Z => 1.,
        }
    }
}

/// Radial offset at phase zero. Each filament follows its own helix.
#[derive(Clone, Copy)]
pub struct Filament {
    pub y: f64,
    pub z: f64,
}
impl Filament {
    pub fn offset(self, phase: f64) -> [f64; 2] {
        let (sin, cos) = phase.sin_cos();
        [self.y * cos - self.z * sin, self.y * sin + self.z * cos]
    }
    pub fn radius(self) -> f64 {
        self.y.hypot(self.z)
    }
}

pub struct Bundle {
    pub process: Process,
    pub core_radius: f64,
    pub filament_radius: f64,
    pub fibers: Vec<Filament>,
    pub core_d: f64,
    pub cover_d: f64,
    length_per_area: f64,
}

impl Bundle {
    pub fn from_spec(s: &IndustrialSpec) -> Option<Self> {
        let process = s.scy?;
        s.validate().ok()?;
        let core_d = s.components[0].denier();
        let cover_d = s.components[1].denier();
        // D / (9 * density in kg/m³) gives area in mm².
        let core_radius = (core_d / (9. * PI * process.core_kg_m3 * process.draft)).sqrt();
        let filament_radius = (s.components[1].dpf() / (9. * PI * process.cover_kg_m3)).sqrt();
        let count = s.components[1].filaments as usize;
        // Concentric rings, 5% clearance. Distribute partial rings evenly.
        let mut fibers = vec![Filament { y: 0., z: 0. }];
        let mut ring = 0;
        while fibers.len() < count {
            ring += 1;
            let n = (count - fibers.len()).min(6 * ring);
            for j in 0..n {
                let (sin, cos) = (TAU * j as f64 / n as f64).sin_cos();
                let r = 2.1 * filament_radius * ring as f64;
                fibers.push(Filament {
                    y: r * cos,
                    z: r * sin,
                });
            }
        }
        let offset = core_radius + filament_radius * (1. + 2.1 * ring as f64);
        for f in &mut fibers {
            f.y += offset;
        }
        Some(Self {
            process,
            core_radius,
            filament_radius,
            fibers,
            core_d,
            cover_d,
            length_per_area: s.loop_length_mm * s.wales_per_cm * s.courses_per_cm / 100.,
        })
    }
    pub fn pitch(&self, stretch: f64) -> f64 {
        1000. * stretch / self.process.turns_per_m
    }
    pub fn phase(&self, reference_distance: f64) -> f64 {
        self.process.sign() * TAU * reference_distance / self.pitch(1.)
    }
    pub fn angle(&self, f: Filament, stretch: f64) -> f64 {
        (TAU * f.radius() / stretch.sqrt() / self.pitch(stretch)).atan()
    }
    // Volume conservation per filament: a turn's arc length changes at
    // a different rate from its axial pitch.
    pub fn radius_at(&self, f: Filament, stretch: f64) -> f64 {
        self.filament_radius
            * (self.angle(f, stretch).cos() / (stretch * self.angle(f, 1.).cos())).sqrt()
    }
    pub fn cover_feed_ratio(&self) -> f64 {
        self.fibers
            .iter()
            .map(|&f| 1. / self.angle(f, 1.).cos())
            .sum::<f64>()
            / self.fibers.len() as f64
    }
    pub fn finished_denier(&self) -> f64 {
        self.core_d / self.process.draft + self.cover_d * self.cover_feed_ratio()
    }
    // Side projection of circular sections onto the transverse axis.
    // Integrate the union, so overlapping strands are counted only once.
    pub fn mean_width(&self, samples: usize, stretch: f64) -> f64 {
        let core = self.core_radius / stretch.sqrt();
        let radii: Vec<_> = self
            .fibers
            .iter()
            .map(|&f| self.radius_at(f, stretch))
            .collect();
        let rate = TAU / self.pitch(stretch);
        let mut spans = Vec::with_capacity(self.fibers.len() + 1);
        let mut sum = 0.;
        for i in 0..samples {
            let phase = TAU * (i as f64 + 0.5) / samples as f64;
            let (sin, cos) = phase.sin_cos();
            spans.clear();
            spans.push((-core, core));
            for (f, r) in self.fibers.iter().zip(&radii) {
                let y = (f.y * cos - f.z * sin) / stretch.sqrt();
                // Local cylinder projected onto the side plane at fixed X.
                let slope = rate * (f.y * sin + f.z * cos) / stretch.sqrt();
                let half = r * (1. + slope * slope).sqrt();
                spans.push((y - half, y + half));
            }
            spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut end = f64::NEG_INFINITY;
            for &(a, b) in &spans {
                sum += (b - end.max(a)).max(0.);
                end = end.max(b);
            }
        }
        sum / samples as f64
    }
    /// Phase-integrated line occupancy, mean squared tilt, signed tilt and rms tilt.
    pub fn moments(&self, stretch: f64, width: f64) -> [f32; 4] {
        let mut sin2 = 0.;
        let mut tilt = 0.;
        for &f in &self.fibers {
            let angle = self.angle(f, stretch);
            sin2 += angle.sin().powi(2);
            tilt += angle;
        }
        let n = self.fibers.len() as f64;
        let sin2 = sin2 / n;
        [
            (width * self.length_per_area * stretch) as f32,
            sin2 as f32,
            (self.process.sign() * tilt / n) as f32,
            sin2.sqrt() as f32,
        ]
    }
    pub fn table(&self) -> Table {
        Table(std::array::from_fn(|i| {
            let stretch = 0.75 + i as f64 * 0.25;
            self.moments(stretch, self.mean_width(128, stretch))
        }))
    }
}

#[derive(Default, Copy, Clone)]
pub struct Table(pub [[f32; 4]; 9]);
impl Table {
    pub fn sample(&self, stretch: f32) -> [f32; 4] {
        let index = ((stretch - 0.75) * 4.).clamp(0., 8.);
        let i = index as usize;
        std::array::from_fn(|j| {
            self.0[i][j] + (self.0[(i + 1).min(8)][j] - self.0[i][j]) * index.fract()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scy_material_and_table() {
        let mut s =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        for count in [7, 24] {
            s.components[1].filaments = count;
            for rate in [900., 1800.] {
                s.scy.as_mut().unwrap().turns_per_m = rate;
                let b = Bundle::from_spec(&s).unwrap();
                assert!(
                    (PI * b.filament_radius.powi(2) * count as f64 * 9. * 1140. - 20.).abs() < 1e-9
                );
                assert!(b.finished_denier() > b.core_d / 3. + 20.);
                let table = b.table();
                assert_eq!(table.0, b.table().0);
                for x in [0.75, 0.875, 1., 1.6, 2.75] {
                    let reference = b.moments(x, b.mean_width(2048, x));
                    for (a, r) in table.sample(x as f32).into_iter().zip(reference) {
                        assert!((a - r).abs() < 0.025, "{count}F {rate} {x}: {a} vs {r}");
                    }
                    for &f in &b.fibers {
                        let volume_ratio = (b.radius_at(f, x) / b.filament_radius).powi(2)
                            * x
                            * b.angle(f, 1.).cos()
                            / b.angle(f, x).cos();
                        assert!((volume_ratio - 1.).abs() < 1e-10);
                    }
                }
            }
        }
        let process = s.scy.take().unwrap();
        assert!(Bundle::from_spec(&s).is_none());
        s.scy = Some(Process {
            draft: 0.,
            ..process
        });
        assert!(s.validate().is_err());
        s.scy = Some(process);
        s.covering = Covering::ACY;
        assert!(s.validate().is_err());
    }
}
