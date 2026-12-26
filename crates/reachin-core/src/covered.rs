//! Covered yarn models (SCY, DCY, ACY). All geometry uses millimetres and the
//! drafted core as the reference axis. Yarns are phase averaged before shading.
use crate::industrial::{Covering, IndustrialSpec};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

pub mod directions;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum Hand {
    S,
    Z,
}

impl Hand {
    pub fn sign(self) -> f64 {
        match self {
            Self::S => -1.,
            Self::Z => 1.,
        }
    }
}

/// Single-covered yarn (SCY) process parameters.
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
        self.hand.sign()
    }
}

/// Double-covered yarn (DCY) process parameters (inner + outer helical covers).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DcyProcess {
    pub draft: f64,
    pub inner_turns_per_m: f64,
    pub inner_hand: Hand,
    pub outer_turns_per_m: f64,
    pub outer_hand: Hand,
    pub reference_mm: f64,
    pub core_kg_m3: f64,
    pub inner_kg_m3: f64,
    pub outer_kg_m3: f64,
}

impl DcyProcess {
    pub(crate) fn validate(self, s: &IndustrialSpec) -> Result<(), String> {
        if s.covering != Covering::DCY {
            return Err("dcy requires DCY covering".into());
        }
        for (name, x, lo, hi) in [
            ("draft", self.draft, 1., 20.),
            ("inner_turns_per_m", self.inner_turns_per_m, 1., 20000.),
            ("outer_turns_per_m", self.outer_turns_per_m, 1., 20000.),
            ("reference_mm", self.reference_mm, 0.01, 1000.),
            ("core_kg_m3", self.core_kg_m3, 100., 10000.),
            ("inner_kg_m3", self.inner_kg_m3, 100., 10000.),
            ("outer_kg_m3", self.outer_kg_m3, 100., 10000.),
        ] {
            if !(lo..=hi).contains(&x) {
                return Err(format!("dcy.{name} must be in {lo}..={hi}"));
            }
        }
        if s.components[1].filaments.saturating_add(s.components[2].filaments) > 512
            || s.components
                .iter()
                .any(|y| !(0.001..=100000.).contains(&y.denier()))
        {
            return Err(
                "DCY supports up to 512 total cover filaments and 0.001..100000 D per component"
                    .into(),
            );
        }
        Ok(())
    }
}

/// Air-covered yarn (ACY) process parameters (torque-free intermingled nips).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AcyProcess {
    pub draft: f64,
    pub nips_per_m: f64,
    pub entangle_factor: f64,
    pub reference_mm: f64,
    pub core_kg_m3: f64,
    pub cover_kg_m3: f64,
}

impl AcyProcess {
    pub(crate) fn validate(self, s: &IndustrialSpec) -> Result<(), String> {
        if s.covering != Covering::ACY {
            return Err("acy requires ACY covering".into());
        }
        for (name, x, lo, hi) in [
            ("draft", self.draft, 1., 20.),
            ("nips_per_m", self.nips_per_m, 1., 1000.),
            ("entangle_factor", self.entangle_factor, 0.05, 2.0),
            ("reference_mm", self.reference_mm, 0.01, 1000.),
            ("core_kg_m3", self.core_kg_m3, 100., 10000.),
            ("cover_kg_m3", self.cover_kg_m3, 100., 10000.),
        ] {
            if !(lo..=hi).contains(&x) {
                return Err(format!("acy.{name} must be in {lo}..={hi}"));
            }
        }
        if s.components[1].filaments > 512
            || s.components
                .iter()
                .any(|y| !(0.001..=100000.).contains(&y.denier()))
        {
            return Err(
                "ACY supports up to 512 cover filaments and 0.001..100000 D per component".into(),
            );
        }
        Ok(())
    }
}

/// Radial offset at phase zero. Each filament follows its own helix or nip wave.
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

/// Pack `count` circular filaments in concentric rings outside `base_radius`.
/// Returns the filament offsets at phase 0 and the outer envelope radius.
fn pack_ring_layer(count: usize, filament_radius: f64, base_radius: f64) -> (Vec<Filament>, f64) {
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
    let half_thickness = filament_radius * (1. + 2.1 * ring as f64);
    let offset = base_radius + half_thickness;
    for f in &mut fibers {
        f.y += offset;
    }
    (fibers, offset + half_thickness)
}

/// One cover layer (helical wrap for SCY/DCY, or intermingled air-jet layer for ACY).
#[derive(Clone)]
pub struct CoverLayer {
    pub fibers: Vec<Filament>,
    pub filament_radius: f64,
    pub cover_d: f64,
    pub turns_per_m: f64,
    pub sign: f64,
    pub nips_per_m: f64,
    pub entangle_amp_mm: f64,
}

// Each cover's period is the represented f64 reference pitch. Keep the common
// origin and local distance separate so a long origin cannot erase a short arc.
fn helical_phase_from_parts(signed_pitch: f64, origin_mm: f64, local_mm: f64) -> Option<f64> {
    let pitch = signed_pitch.abs();
    if !(pitch > 0. && pitch.is_finite() && origin_mm.is_finite() && local_mm.is_finite()) {
        return None;
    }
    let turns = ((origin_mm % pitch) / pitch + (local_mm % pitch) / pitch) % 1.;
    Some(signed_pitch.signum() * TAU * turns)
}

impl CoverLayer {
    pub fn is_air_covered(&self) -> bool {
        self.nips_per_m > 0.
    }

    pub fn pitch(&self, stretch: f64) -> f64 {
        if self.is_air_covered() {
            1000. * stretch / self.nips_per_m
        } else {
            1000. * stretch / self.turns_per_m
        }
    }

    /// Bounded helical phase at a common reference-axis origin plus a local
    /// distance (mm). The represented f64 pitch defines the period. This does
    /// not recover distance already rounded away before the call.
    /// Non-helical layers and nonfinite inputs return None.
    pub fn helical_phase_at(&self, origin_mm: f64, local_mm: f64) -> Option<f64> {
        if self.is_air_covered() || self.sign.abs() != 1. || !(self.turns_per_m > 0.) {
            return None;
        }
        helical_phase_from_parts(self.sign * self.pitch(1.), origin_mm, local_mm)
    }

    pub fn phase(&self, reference_distance: f64) -> f64 {
        if self.is_air_covered() {
            PI * reference_distance / self.pitch(1.)
        } else {
            self.sign * TAU * reference_distance / self.pitch(1.)
        }
    }

    pub fn angle(&self, f: Filament, stretch: f64) -> f64 {
        if self.is_air_covered() {
            let tan_rms = (PI * self.entangle_amp_mm / (self.pitch(stretch) * stretch.sqrt()))
                / std::f64::consts::SQRT_2;
            tan_rms.atan()
        } else {
            (TAU * f.radius() / stretch.sqrt() / self.pitch(stretch)).atan()
        }
    }

    // Volume conservation per filament: a turn's arc length changes at
    // a different rate from its axial pitch.
    pub fn radius_at(&self, f: Filament, stretch: f64) -> f64 {
        self.filament_radius
            * (self.angle(f, stretch).cos() / (stretch * self.angle(f, 1.).cos())).sqrt()
    }

    pub fn feed_ratio(&self) -> f64 {
        self.fibers
            .iter()
            .map(|&f| 1. / self.angle(f, 1.).cos())
            .sum::<f64>()
            / self.fibers.len() as f64
    }

    /// Transverse offset of filament `idx` at reference axial distance `ref_dist` (mm).
    pub fn filament_offset_at(&self, idx: usize, f: Filament, ref_dist: f64) -> [f64; 2] {
        if self.is_air_covered() {
            let n = self.fibers.len().max(1) as f64;
            let phi_k = TAU * idx as f64 / n;
            let wave = (self.phase(ref_dist) + phi_k).sin().abs();
            let base_r = f.radius().max(1e-9);
            let excursion = base_r + self.entangle_amp_mm * wave;
            let (sin_a, cos_a) = phi_k.sin_cos();
            [excursion * cos_a, excursion * sin_a]
        } else {
            f.offset(self.phase(ref_dist))
        }
    }
}

/// The finite coherent averaging window used for unequal-pitch DCY. The
/// slower wrap count can be far below one when the pitches differ greatly.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DcyPhaseAverage {
    CoherentHannWindow {
        fastest_turns: usize,
        slowest_turns: f64,
        table_samples: usize,
        sample_cap: usize,
    },
}

const DCY_WINDOW_FAST_TURNS: usize = 32;
const MAX_DCY_SAMPLES: usize = 16_384;

fn dcy_sample_count(samples: usize) -> usize {
    samples
        .saturating_mul(DCY_WINDOW_FAST_TURNS)
        .min(MAX_DCY_SAMPLES)
}

pub struct Bundle {
    pub covering: Covering,
    pub process: Process,
    pub draft: f64,
    pub reference_mm: f64,
    pub core_radius: f64,
    pub filament_radius: f64,
    pub fibers: Vec<Filament>,
    pub core_d: f64,
    pub cover_d: f64,
    pub layers: Vec<CoverLayer>,
    length_per_area: f64,
}

impl Bundle {
    pub fn from_spec(s: &IndustrialSpec) -> Option<Self> {
        s.validate().ok()?;
        let length_per_area = s.loop_length_mm * s.wales_per_cm * s.courses_per_cm / 100.;
        match s.covering {
            Covering::SCY => {
                let process = s.scy?;
                let core_d = s.components[0].denier();
                let cover_d = s.components[1].denier();
                // D / (9 * density in kg/m³) gives area in mm².
                let core_radius =
                    (core_d / (9. * PI * process.core_kg_m3 * process.draft)).sqrt();
                let filament_radius =
                    (s.components[1].dpf() / (9. * PI * process.cover_kg_m3)).sqrt();
                let (fibers, _) =
                    pack_ring_layer(s.components[1].filaments as usize, filament_radius, core_radius);
                let layer = CoverLayer {
                    fibers: fibers.clone(),
                    filament_radius,
                    cover_d,
                    turns_per_m: process.turns_per_m,
                    sign: process.sign(),
                    nips_per_m: 0.,
                    entangle_amp_mm: 0.,
                };
                Some(Self {
                    covering: Covering::SCY,
                    process,
                    draft: process.draft,
                    reference_mm: process.reference_mm,
                    core_radius,
                    filament_radius,
                    fibers,
                    core_d,
                    cover_d,
                    layers: vec![layer],
                    length_per_area,
                })
            }
            Covering::DCY => {
                let p = s.dcy?;
                let core_d = s.components[0].denier();
                let inner_d = s.components[1].denier();
                let outer_d = s.components[2].denier();
                let core_radius = (core_d / (9. * PI * p.core_kg_m3 * p.draft)).sqrt();
                let inner_r = (s.components[1].dpf() / (9. * PI * p.inner_kg_m3)).sqrt();
                let outer_r = (s.components[2].dpf() / (9. * PI * p.outer_kg_m3)).sqrt();
                let (inner_fibers, inner_outer) =
                    pack_ring_layer(s.components[1].filaments as usize, inner_r, core_radius);
                let (outer_fibers, _) =
                    pack_ring_layer(s.components[2].filaments as usize, outer_r, inner_outer * 1.05);
                let compat = Process {
                    draft: p.draft,
                    turns_per_m: p.inner_turns_per_m,
                    hand: p.inner_hand,
                    reference_mm: p.reference_mm,
                    core_kg_m3: p.core_kg_m3,
                    cover_kg_m3: p.inner_kg_m3,
                };
                let layers = vec![
                    CoverLayer {
                        fibers: inner_fibers.clone(),
                        filament_radius: inner_r,
                        cover_d: inner_d,
                        turns_per_m: p.inner_turns_per_m,
                        sign: p.inner_hand.sign(),
                        nips_per_m: 0.,
                        entangle_amp_mm: 0.,
                    },
                    CoverLayer {
                        fibers: outer_fibers,
                        filament_radius: outer_r,
                        cover_d: outer_d,
                        turns_per_m: p.outer_turns_per_m,
                        sign: p.outer_hand.sign(),
                        nips_per_m: 0.,
                        entangle_amp_mm: 0.,
                    },
                ];
                Some(Self {
                    covering: Covering::DCY,
                    process: compat,
                    draft: p.draft,
                    reference_mm: p.reference_mm,
                    core_radius,
                    filament_radius: inner_r,
                    fibers: inner_fibers,
                    core_d,
                    cover_d: inner_d + outer_d,
                    layers,
                    length_per_area,
                })
            }
            Covering::ACY => {
                let p = s.acy?;
                let core_d = s.components[0].denier();
                let cover_d = s.components[1].denier();
                let core_radius = (core_d / (9. * PI * p.core_kg_m3 * p.draft)).sqrt();
                let filament_radius =
                    (s.components[1].dpf() / (9. * PI * p.cover_kg_m3)).sqrt();
                let (fibers, _) =
                    pack_ring_layer(s.components[1].filaments as usize, filament_radius, core_radius);
                let entangle_amp_mm = p.entangle_factor * (core_radius + 2. * filament_radius);
                let compat = Process {
                    draft: p.draft,
                    turns_per_m: p.nips_per_m,
                    hand: Hand::Z,
                    reference_mm: p.reference_mm,
                    core_kg_m3: p.core_kg_m3,
                    cover_kg_m3: p.cover_kg_m3,
                };
                let layer = CoverLayer {
                    fibers: fibers.clone(),
                    filament_radius,
                    cover_d,
                    turns_per_m: 0.,
                    sign: 0.,
                    nips_per_m: p.nips_per_m,
                    entangle_amp_mm,
                };
                Some(Self {
                    covering: Covering::ACY,
                    process: compat,
                    draft: p.draft,
                    reference_mm: p.reference_mm,
                    core_radius,
                    filament_radius,
                    fibers,
                    core_d,
                    cover_d,
                    layers: vec![layer],
                    length_per_area,
                })
            }
            Covering::Plain => None,
        }
    }

    pub fn pitch(&self, stretch: f64) -> f64 {
        self.layers[0].pitch(stretch)
    }

    pub fn phase(&self, reference_distance: f64) -> f64 {
        self.layers[0].phase(reference_distance)
    }

    pub fn angle(&self, f: Filament, stretch: f64) -> f64 {
        self.layers[0].angle(f, stretch)
    }

    pub fn radius_at(&self, f: Filament, stretch: f64) -> f64 {
        self.layers[0].radius_at(f, stretch)
    }

    pub fn cover_feed_ratio(&self) -> f64 {
        let total_d: f64 = self.layers.iter().map(|l| l.cover_d).sum();
        if total_d <= 0. {
            return 1.;
        }
        self.layers
            .iter()
            .map(|l| l.cover_d * l.feed_ratio())
            .sum::<f64>()
            / total_d
    }

    pub fn finished_denier(&self) -> f64 {
        self.core_d / self.draft
            + self
                .layers
                .iter()
                .map(|l| l.cover_d * l.feed_ratio())
                .sum::<f64>()
    }

    /// Coherent axial phase averaging, not a full joint period when the
    /// pitch ratio requires more than the finite window. No randomization
    /// or rounding of the input rates. Equal pitches retain legacy sampling.
    pub fn dcy_phase_average(&self) -> Option<DcyPhaseAverage> {
        if self.covering != Covering::DCY || self.layers.len() != 2 {
            return None;
        }
        let inner = self.layers[0].turns_per_m;
        let outer = self.layers[1].turns_per_m;
        if inner == outer {
            return None;
        }
        Some(DcyPhaseAverage::CoherentHannWindow {
            fastest_turns: DCY_WINDOW_FAST_TURNS,
            slowest_turns: DCY_WINDOW_FAST_TURNS as f64 * inner.min(outer) / inner.max(outer),
            table_samples: dcy_sample_count(128),
            sample_cap: MAX_DCY_SAMPLES,
        })
    }

    // Side projection of circular sections onto the transverse axis.
    // Integrate the union across core and all layers so overlaps count once.
    pub fn mean_width(&self, samples: usize, stretch: f64) -> f64 {
        let coherent = self.dcy_phase_average().is_some();
        let samples = if coherent {
            dcy_sample_count(samples)
        } else {
            samples
        };
        let core = self.core_radius / stretch.sqrt();
        let layer_radii: Vec<Vec<f64>> = self
            .layers
            .iter()
            .map(|l| l.fibers.iter().map(|&f| l.radius_at(f, stretch)).collect())
            .collect();
        let max_rate = self
            .layers
            .iter()
            .map(|l| {
                if l.is_air_covered() {
                    PI / l.pitch(stretch)
                } else {
                    TAU / l.pitch(stretch)
                }
            })
            .fold(0.0_f64, f64::max);
        let base_period = if max_rate > 0. {
            TAU / max_rate
        } else {
            1.
        };
        let axial_window = if coherent {
            base_period * DCY_WINDOW_FAST_TURNS as f64
        } else {
            base_period
        };
        let total_fibers: usize = self.layers.iter().map(|l| l.fibers.len()).sum();
        let mut spans = Vec::with_capacity(total_fibers + 1);
        let mut sum = 0.;
        let mut weight_sum = 0.;
        for i in 0..samples {
            let phase = TAU * (i as f64 + 0.5) / samples as f64;
            let ref_dist = axial_window * (i as f64 + 0.5) / samples as f64;
            // Taper the finite axial window to reduce partial-period boundary
            // bias while keeping both physical helix phases correlated.
            let weight = if coherent {
                let weight = 1. - phase.cos();
                weight_sum += weight;
                weight
            } else {
                1.
            };
            spans.clear();
            spans.push((-core, core));
            for (layer, radii) in self.layers.iter().zip(&layer_radii) {
                if layer.is_air_covered() {
                    let wave_rate = PI / layer.pitch(stretch);
                    let n = layer.fibers.len().max(1) as f64;
                    for (k, (f, r)) in layer.fibers.iter().zip(radii).enumerate() {
                        let phi_k = TAU * k as f64 / n;
                        let arg = wave_rate * ref_dist + phi_k;
                        let excursion = (f.radius() + layer.entangle_amp_mm * arg.sin().abs())
                            / stretch.sqrt();
                        let y = excursion * phi_k.cos();
                        let slope = (layer.entangle_amp_mm / stretch.sqrt())
                            * wave_rate
                            * arg.cos()
                            * phi_k.cos();
                        let half = r * (1. + slope * slope).sqrt();
                        spans.push((y - half, y + half));
                    }
                } else {
                    // Use exact single-layer phase sampling for SCY compatibility.
                    let (sin, cos) = if self.layers.len() == 1 {
                        phase.sin_cos()
                    } else {
                        (layer.sign * TAU * ref_dist / layer.pitch(stretch)).sin_cos()
                    };
                    let rate = TAU / layer.pitch(stretch);
                    for (f, r) in layer.fibers.iter().zip(radii) {
                        let y = (f.y * cos - f.z * sin) / stretch.sqrt();
                        let slope = rate * (f.y * sin + f.z * cos) / stretch.sqrt();
                        let half = r * (1. + slope * slope).sqrt();
                        spans.push((y - half, y + half));
                    }
                }
            }
            spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut end = f64::NEG_INFINITY;
            for &(a, b) in &spans {
                let width = (b - end.max(a)).max(0.);
                sum += if coherent { width * weight } else { width };
                end = end.max(b);
            }
        }
        sum / if coherent { weight_sum } else { samples as f64 }
    }

    /// Phase-integrated line occupancy, mean squared tilt, signed tilt and rms tilt.
    /// Weighted by linear density across all cover layers.
    pub fn moments(&self, stretch: f64, width: f64) -> [f32; 4] {
        let mut sin2 = 0.;
        let mut tilt = 0.;
        let mut weight_sum = 0.;
        for layer in &self.layers {
            let n = layer.fibers.len().max(1) as f64;
            let w_fiber = layer.cover_d / n;
            for &f in &layer.fibers {
                let angle = layer.angle(f, stretch);
                sin2 += w_fiber * angle.sin().powi(2);
                tilt += w_fiber * layer.sign * angle;
                weight_sum += w_fiber;
            }
        }
        let inv = if weight_sum > 0. {
            1. / weight_sum
        } else {
            0.
        };
        let sin2 = sin2 * inv;
        [
            (width * self.length_per_area * stretch) as f32,
            sin2 as f32,
            (tilt * inv) as f32,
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
    /// Build a physical projection/dispersion table for covered yarns (`SCY`/`DCY`/`ACY`)
    /// and uncovered multifilament `Plain` yarns so far-distance rendering always responds
    /// to yarn linear density, filament count, loop length, and fabric density.
    pub fn from_spec(s: &IndustrialSpec) -> Self {
        if let Some(b) = Bundle::from_spec(s) {
            return b.table();
        }
        if s.validate().is_err() {
            return Self::default();
        }
        let Some(y) = s.components.first() else {
            return Self::default();
        };
        let rho = crate::industrial::polymer_kg_m3(&y.material);
        let dpf = y.dpf().max(1e-6);
        let r_f = (dpf / (9.0 * PI * rho)).sqrt();
        // A centered bundle holds 1 + 3k(k+1) filaments in k rings.
        // A cover layer's radius also includes its offset from the core axis.
        let n_fil = f64::from(y.filaments);
        let rings = (((12. * n_fil - 3.).sqrt() - 3.) / 6.).ceil();
        let base_width = 2. * r_f * (1. + 2.1 * rings);
        let length_per_area = s.loop_length_mm * s.wales_per_cm * s.courses_per_cm / 100.0;
        let sin2 = 0.04 * (1.0 - 1.0 / n_fil.sqrt());
        let rms_rough = 0.35 / (1.0 + dpf.sqrt());
        Self(std::array::from_fn(|i| {
            let stretch = 0.75 + i as f64 * 0.25;
            let width = base_width / stretch.sqrt();
            [
                (width * length_per_area * stretch) as f32,
                sin2 as f32,
                0.0,
                rms_rough as f32,
            ]
        }))
    }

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

    #[test]
    fn dcy_counter_wound_balances_torque_and_conserves_volume() {
        let mut s =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        s.scy = None;
        s.covering = Covering::DCY;
        s.components.push(s.components[1].clone());
        s.dcy = Some(DcyProcess {
            draft: 3.0,
            inner_turns_per_m: 1200.0,
            inner_hand: Hand::S,
            outer_turns_per_m: 1200.0,
            outer_hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            inner_kg_m3: 1140.0,
            outer_kg_m3: 1140.0,
        });
        s.validate().unwrap();
        let b = Bundle::from_spec(&s).unwrap();
        assert_eq!(b.layers.len(), 2);
        let mut excessive = s.clone();
        excessive.components[2].filaments = u32::MAX;
        assert!(excessive.validate().is_err());
        assert!(b.finished_denier() > b.core_d / 3.0 + 40.0);
        let m = b.moments(1.0, b.mean_width(512, 1.0));
        // Outer ring sits at larger radius than inner ring, so at equal turns/m
        // the counter-wound Z outer layer partially cancels the S inner torque
        // without fully zeroing it.
        let inner_only_tilt = b.layers[0]
            .fibers
            .iter()
            .map(|&f| b.layers[0].angle(f, 1.0) * b.layers[0].sign)
            .sum::<f64>()
            / b.layers[0].fibers.len() as f64;
        assert!(
            m[2].abs() < inner_only_tilt.abs() as f32,
            "counter-wound DCY should reduce signed tilt: {} vs {}",
            m[2],
            inner_only_tilt
        );
        assert!(m[0] > 0.0 && m[1] > 0.0);
        for layer in &b.layers {
            for &f in &layer.fibers {
                let vol = (layer.radius_at(f, 1.5) / layer.filament_radius).powi(2)
                    * 1.5
                    * layer.angle(f, 1.0).cos()
                    / layer.angle(f, 1.5).cos();
                assert!((vol - 1.0).abs() < 1e-10);
            }
        }
        // Reject conflicting process objects.
        s.scy = Some(Process {
            draft: 3.0,
            turns_per_m: 1200.0,
            hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            cover_kg_m3: 1140.0,
        });
        assert!(s.validate().is_err());
    }

    fn unequal_dcy_spec(inner: f64, outer: f64, outer_hand: Hand) -> IndustrialSpec {
        let mut spec =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        spec.scy = None;
        spec.covering = Covering::DCY;
        spec.components.push(spec.components[1].clone());
        spec.dcy = Some(DcyProcess {
            draft: 3.,
            inner_turns_per_m: inner,
            inner_hand: Hand::S,
            outer_turns_per_m: outer,
            outer_hand,
            reference_mm: 5.,
            core_kg_m3: 1200.,
            inner_kg_m3: 1140.,
            outer_kg_m3: 1140.,
        });
        spec
    }

    #[test]
    fn dcy_phase_window_is_bounded_without_pitch_rounding() {
        assert_eq!(dcy_sample_count(128), 4096);
        assert_eq!(dcy_sample_count(2048), MAX_DCY_SAMPLES);
        assert_eq!(dcy_sample_count(usize::MAX), MAX_DCY_SAMPLES);
        let equal = Bundle::from_spec(&unequal_dcy_spec(1200., 1200., Hand::Z)).unwrap();
        assert_eq!(equal.dcy_phase_average(), None);
        let extreme = Bundle::from_spec(&unequal_dcy_spec(1., 20_000., Hand::Z)).unwrap();
        assert_eq!(
            extreme.dcy_phase_average(),
            Some(DcyPhaseAverage::CoherentHannWindow {
                fastest_turns: 32,
                slowest_turns: 0.0016,
                table_samples: 4096,
                sample_cap: MAX_DCY_SAMPLES,
            })
        );
    }

    #[test]
    fn dcy_projection_averages_both_helix_turns() {
        // Independent event-sweep of all circular-section projection endpoints
        // over one physical shared period, 16,384 midpoint samples per fast turn.
        let cases = [
            (
                1200.,
                1400.,
                [0.1597692821, 0.1383031894, 0.1129886999, 0.0835221646],
            ),
            (
                1200.,
                120.,
                [0.1573672752, 0.1363974575, 0.1114351185, 0.0823132897],
            ),
            (
                1200.5,
                1800.75,
                [0.1619815730, 0.1398640592, 0.1140992335, 0.0843454382],
            ),
        ];
        for (inner, outer, expected) in cases {
            for hand in [Hand::S, Hand::Z] {
                let spec = unequal_dcy_spec(inner, outer, hand);
                let bundle = Bundle::from_spec(&spec).unwrap();
                let table = Table::from_spec(&spec);
                for ((stretch, row), target) in [(0.75, 0), (1., 1), (1.5, 3), (2.75, 8)]
                    .into_iter()
                    .zip(expected)
                {
                    let width = bundle.mean_width(128, stretch);
                    assert!(
                        (width / target - 1.).abs() < 0.0005,
                        "{inner}/{outer} {hand:?} lambda={stretch}: {width} vs {target}"
                    );
                    assert_eq!(table.0[row], bundle.moments(stretch, width));
                    let refined = bundle.mean_width(2048, stretch);
                    assert!((refined / target - 1.).abs() < 0.0005);
                }
            }
        }
    }

    #[test]
    fn dcy_phase_average_is_coherent_near_equal_and_fractional_pitches() {
        for (inner, outer) in [
            (1200., 1200.),
            (1200., 1400.),
            (1200., 120.),
            (1200.1, 1800.15),
        ] {
            for hand in [Hand::S, Hand::Z] {
                let bundle = Bundle::from_spec(&unequal_dcy_spec(inner, outer, hand)).unwrap();
                let width = bundle.mean_width(128, 1.);
                for perturbed in [outer - 0.01, outer + 0.01] {
                    let nearby =
                        Bundle::from_spec(&unequal_dcy_spec(inner, perturbed, hand)).unwrap();
                    let actual = nearby.mean_width(128, 1.);
                    assert!(
                        (actual - width).abs() < 1e-6,
                        "{inner}/{outer}: {width} vs {actual}"
                    );
                }
            }
        }
    }

    #[test]
    fn dcy_extreme_ratio_remains_a_finite_coherent_window() {
        // The outer layer makes 32 wraps but the inner only 0.0016. This
        // expected width is an independent endpoint sweep of the finite Hann
        // window, not the average of a complete two-layer repeat.
        let bundle = Bundle::from_spec(&unequal_dcy_spec(1., 20_000., Hand::Z)).unwrap();
        let width = bundle.mean_width(128, 1.);
        assert!((width - 0.220131206).abs() < 1e-5);
        assert!(bundle.table().0.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn acy_intermingled_is_torque_free_and_scales_with_nips() {
        let mut s =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        s.scy = None;
        s.covering = Covering::ACY;
        s.acy = Some(AcyProcess {
            draft: 2.8,
            nips_per_m: 80.0,
            entangle_factor: 0.6,
            reference_mm: 20.0,
            core_kg_m3: 1200.0,
            cover_kg_m3: 1140.0,
        });
        s.validate().unwrap();
        let low = Bundle::from_spec(&s).unwrap();
        let m_low = low.moments(1.0, low.mean_width(256, 1.0));
        assert_eq!(m_low[2], 0.0);

        s.acy.as_mut().unwrap().nips_per_m = 200.0;
        let high = Bundle::from_spec(&s).unwrap();
        let m_high = high.moments(1.0, high.mean_width(256, 1.0));
        assert_eq!(m_high[2], 0.0);
        assert!(m_high[1] > m_low[1]);
        assert!(high.finished_denier() > low.finished_denier());
    }

    #[test]
    fn plain_bundle_is_centered_and_uses_only_its_own_diameter() {
        let mut s = IndustrialSpec::for_weave_default(crate::WeaveType::MicroRib);
        let length_per_area = s.loop_length_mm * s.wales_per_cm * s.courses_per_cm / 100.;
        for (count, rings) in [(1, 0.), (2, 1.), (7, 1.), (8, 2.), (19, 2.), (20, 3.)] {
            s.components[0].filaments = count;
            let yarn = &s.components[0];
            let rho = crate::industrial::polymer_kg_m3(&yarn.material);
            let radius = (yarn.dpf() / (9. * PI * rho)).sqrt();
            let expected = 2. * radius * (1. + 2.1 * rings) * length_per_area;
            assert!((f64::from(Table::from_spec(&s).sample(1.)[0]) - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn plain_table_responds_to_denier_filaments_and_density() {
        let base = IndustrialSpec::for_weave_default(crate::WeaveType::MicroRib);
        let t_base = Table::from_spec(&base);
        assert!(t_base.0[0][0] > 0.0);

        let mut heavier = base.clone();
        heavier.components[0].linear_density = 100.0;
        assert!(Table::from_spec(&heavier).0[1][0] > t_base.0[1][0]);

        let mut denser = base.clone();
        denser.wales_per_cm = 32.0;
        assert!(Table::from_spec(&denser).0[1][0] > t_base.0[1][0]);

        let mut longer = base.clone();
        longer.loop_length_mm = 4.0;
        assert!(Table::from_spec(&longer).0[1][0] > t_base.0[1][0]);

        let mut mono = base.clone();
        mono.components[0].filaments = 1;
        let t_mono = Table::from_spec(&mono);
        assert_eq!(t_mono.0[1][1], 0.0);
        assert!(t_base.0[1][3] > t_mono.0[1][3]);
    }
}
