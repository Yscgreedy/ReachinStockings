//! Whole-spectrum linear stability of a nominal, one-dimensional periodic strip.
//!
//! The fixed-chart flat-state shell reduction combines bending, Winkler
//! foundation and compressive membrane resultants. It does not generate a
//! nonlinear fold or a closed periodic mesh for `reference_shell`.

use std::f64::consts::{PI, TAU};
use std::fmt;

const MIN_NODES: usize = 4;
const MAX_NODES: usize = 65_536;
const TIE_RELATIVE_TOLERANCE: f64 = 64.0 * f64::EPSILON;
const MIN_SAMPLES_PER_WAVE: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeriodicStrip {
    pub length_m: f64,
    /// Number of distinct nodes (the periodic endpoint is not duplicated).
    pub nodes: usize,
    /// Directional bending coefficient for the invariant transverse strip, N·m.
    pub bending_nm: f64,
    /// Foundation stiffness per area per normal displacement, N/m³.
    pub foundation_n_per_m3: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpectrumError {
    InvalidLength,
    UnsupportedNodeCount,
    InvalidBending,
    InvalidFoundation,
    UnrepresentableSpectrum,
}

impl fmt::Display for SpectrumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid periodic wrinkle spectrum: {self:?}")
    }
}

impl std::error::Error for SpectrumError {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeriodicMode {
    pub cycles: usize,
    /// Cosine and sine are independent real modes, except for even-grid Nyquist.
    pub multiplicity: usize,
    pub wavelength_m: f64,
    pub samples_per_wave: f64,
    /// Eigenvalue of the positive cyclic difference Laplacian D1ᵀD1, in m⁻².
    pub laplacian_per_m2: f64,
    /// Positive compressive membrane force per transverse width, in N/m.
    pub critical_compression_n_per_m: f64,
}

impl PeriodicMode {
    pub fn has_eight_samples_per_wave(self) -> bool {
        self.samples_per_wave >= MIN_SAMPLES_PER_WAVE
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PeriodicSpectrum {
    pub grid_step_m: f64,
    /// Full nonconstant spectrum in ascending wave count; multiplicities sum to nodes − 1.
    pub modes: Vec<PeriodicMode>,
    pub critical_compression_n_per_m: f64,
    /// All wave counts within 64 relative machine epsilons of the minimum.
    pub critical_cycles: Vec<usize>,
    /// The constant displacement mode has this positive foundation stiffness
    /// and zero compressive geometric stiffness. It has no critical load.
    pub constant_mode_foundation_n_per_m3: f64,
    /// Preferred wavelength on an unbounded, continuous nominal strip.
    /// It is a comparison target, not a forced periodic wave count.
    pub continuum_preferred_wavelength_m: f64,
    pub continuum_critical_compression_n_per_m: f64,
}

impl PeriodicSpectrum {
    /// Every minimizing wave count satisfies the declared resolution floor.
    /// A resolved grid is necessary, not sufficient, for continuum agreement.
    pub fn critical_modes_resolved(&self) -> bool {
        !self.critical_cycles.is_empty()
            && self.critical_cycles.iter().all(|&cycles| {
                cycles
                    .checked_sub(1)
                    .and_then(|index| self.modes.get(index))
                    .is_some_and(|mode| mode.cycles == cycles && mode.has_eight_samples_per_wave())
            })
    }
}

/// Diagonalize the periodic strip's linearized bending and geometric stiffness
/// operators over their entire shared Fourier basis. The first instability is
/// selected from the full generalized eigenvalue spectrum, not a prechosen
/// wavelength or a trial fold.
pub fn periodic_spectrum(strip: PeriodicStrip) -> Result<PeriodicSpectrum, SpectrumError> {
    let PeriodicStrip {
        length_m,
        nodes,
        bending_nm,
        foundation_n_per_m3,
    } = strip;
    if !positive_finite(length_m) {
        return Err(SpectrumError::InvalidLength);
    }
    if !(MIN_NODES..=MAX_NODES).contains(&nodes) {
        return Err(SpectrumError::UnsupportedNodeCount);
    }
    if !positive_finite(bending_nm) {
        return Err(SpectrumError::InvalidBending);
    }
    if !positive_finite(foundation_n_per_m3) {
        return Err(SpectrumError::InvalidFoundation);
    }

    let grid_step_m = length_m / nodes as f64;
    if !positive_finite(grid_step_m) {
        return Err(SpectrumError::UnrepresentableSpectrum);
    }

    let continuum_preferred_wavelength_m =
        TAU * (0.25 * (bending_nm.ln() - foundation_n_per_m3.ln())).exp();
    let continuum_critical_compression_n_per_m =
        2.0 * (0.5 * (bending_nm.ln() + foundation_n_per_m3.ln())).exp();
    if !positive_finite(continuum_preferred_wavelength_m)
        || !positive_finite(continuum_critical_compression_n_per_m)
    {
        return Err(SpectrumError::UnrepresentableSpectrum);
    }

    let mut modes = Vec::with_capacity(nodes / 2);
    let mut critical_compression_n_per_m = f64::INFINITY;
    for cycles in 1..=nodes / 2 {
        let frequency = 2.0 * (PI * cycles as f64 / nodes as f64).sin() / grid_step_m;
        let laplacian_per_m2 = frequency * frequency;
        if !positive_finite(laplacian_per_m2) {
            return Err(SpectrumError::UnrepresentableSpectrum);
        }
        let bending = bending_nm * laplacian_per_m2;
        let foundation = foundation_n_per_m3 / laplacian_per_m2;
        let compression = bending + foundation;
        let wavelength_m = length_m / cycles as f64;
        if !positive_finite(bending)
            || !positive_finite(foundation)
            || !positive_finite(compression)
            || !positive_finite(wavelength_m)
        {
            return Err(SpectrumError::UnrepresentableSpectrum);
        }
        modes.push(PeriodicMode {
            cycles,
            multiplicity: if 2 * cycles == nodes { 1 } else { 2 },
            wavelength_m,
            samples_per_wave: nodes as f64 / cycles as f64,
            laplacian_per_m2,
            critical_compression_n_per_m: compression,
        });
        critical_compression_n_per_m = critical_compression_n_per_m.min(compression);
    }

    let critical_cycles = modes
        .iter()
        .filter(|mode| {
            (mode.critical_compression_n_per_m - critical_compression_n_per_m)
                / critical_compression_n_per_m
                <= TIE_RELATIVE_TOLERANCE
        })
        .map(|mode| mode.cycles)
        .collect();

    Ok(PeriodicSpectrum {
        grid_step_m,
        modes,
        critical_compression_n_per_m,
        critical_cycles,
        constant_mode_foundation_n_per_m3: foundation_n_per_m3,
        continuum_preferred_wavelength_m,
        continuum_critical_compression_n_per_m,
    })
}

fn positive_finite(value: f64) -> bool {
    value.is_finite() && value > 0.0
}
