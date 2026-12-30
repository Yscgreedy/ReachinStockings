//! Standalone CPU data contract for wearing-instance wetness state.
//!
//! Defines strictly validated, serializable wetness quantities, spatial fields
//! in pose-independent material space, drying trajectories, and deterministic
//! session stepping. This module intentionally never mutates `Product`, `Yarn`,
//! or `Recipe` definitions, and never fabricates physical values (such as
//! converting `artistic_wetness` into `moisture_ratio_kg_per_kg` or filling in
//! `thickness_m: None`).

use serde::{Deserialize, Serialize};

/// Schema version for [`WetnessInstanceState`].
pub const WETNESS_SCHEMA_VERSION: u32 = 1;

/// Provenance tag distinguishing synthetic, derived, and measured wetness data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WetnessProvenance {
    /// Authored or procedural values with no physical measurement backing.
    Synthetic,
    /// Computed from other data or models without direct measurement.
    Derived,
    /// Directly measured from physical samples or calibrated experiments.
    Measured,
}

impl WetnessProvenance {
    /// Combines input sources without promoting synthetic or derived data to measured.
    pub fn conservative_with(self, other: Self) -> Self {
        match (self, other) {
            (Self::Synthetic, _) | (_, Self::Synthetic) => Self::Synthetic,
            (Self::Derived, _) | (_, Self::Derived) => Self::Derived,
            (Self::Measured, Self::Measured) => Self::Measured,
        }
    }
}

/// Qualitative wetness regime describing the state at a material location.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WetnessRegime {
    /// Neither internal moisture nor surface film is present.
    Dry,
    /// Localized internal dampness (optionally accompanied by surface film).
    LocallyDamp,
    /// Internal pores are saturated.
    Saturated,
    /// Surface film only, with no internal moisture.
    FilmOnly,
    /// Active drying transition where moisture and/or film scales are < 1.0.
    Drying,
}

/// Boundary wrapping behavior for material-space sampling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WrapMode {
    /// Wraps continuously modulo 1.0 (e.g. circumferential seam `u = 0 / 1`).
    Periodic,
    /// Clamps to `[0.0, 1.0]`.
    Clamped,
}

/// Source driving wetness evolution over time on a wearing instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WetnessDriver {
    /// Constant field with no time-varying evolution.
    Static,
    /// Field modulated by an explicit [`DryingTrajectory`].
    PrescribedTrajectory,
    /// Field pushed externally by a named host or solver.
    ExternalHost {
        /// Non-empty identifier for the external driver.
        driver_id: String,
    },
}

/// Surface water film state, independent of internal moisture.
///
/// Film is explicitly **not** equivalent to Oil/Coat layers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceFilm {
    /// Fractional surface coverage in `[0.0, 1.0]`.
    pub coverage: f64,
    /// Optional physical film thickness in SI meters (`>= 0.0`).
    /// `None` means explicitly unknown and must never be fabricated.
    pub thickness_m: Option<f64>,
}

impl SurfaceFilm {
    /// Returns a completely dry surface film with unknown thickness (`None`).
    pub fn dry() -> Self {
        Self {
            coverage: 0.0,
            thickness_m: None,
        }
    }

    /// Returns `true` when coverage is `0.0` and thickness is `None` or `0.0`.
    pub fn is_dry(&self) -> bool {
        self.coverage == 0.0 && self.thickness_m.unwrap_or(0.0) == 0.0
    }

    /// Returns `true` when any film quantity is strictly positive.
    pub fn has_film(&self) -> bool {
        self.coverage > 0.0 || self.thickness_m.unwrap_or(0.0) > 0.0
    }

    /// Validates coverage and optional thickness bounds.
    pub fn validate(&self) -> Result<(), String> {
        validate_unit_interval("film.coverage", self.coverage)?;
        if let Some(t) = self.thickness_m {
            validate_non_negative("film.thickness_m", t)?;
        }
        Ok(())
    }

    fn scaled(self, film_scale: f64) -> Self {
        Self {
            coverage: (self.coverage * film_scale).clamp(0.0, 1.0),
            thickness_m: self.thickness_m.map(|t| (t * film_scale).max(0.0)),
        }
    }
}

/// Point sample of wetness quantities in material space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WetnessSample {
    /// Qualitative regime classification.
    pub regime: WetnessRegime,
    /// Dimensionless artistic control in `[0.0, 1.0]`.
    /// Never auto-converted to or from `moisture_ratio_kg_per_kg`.
    pub artistic_wetness: Option<f64>,
    /// Optional physical moisture ratio in `kg_water / kg_dry` (`>= 0.0`).
    /// Never auto-converted to or from `artistic_wetness`.
    pub moisture_ratio_kg_per_kg: Option<f64>,
    /// Independent surface film state.
    pub film: SurfaceFilm,
    /// Provenance of the sampled values.
    pub provenance: WetnessProvenance,
}

impl WetnessSample {
    /// Canonical dry sample.
    pub fn dry() -> Self {
        Self {
            regime: WetnessRegime::Dry,
            artistic_wetness: Some(0.0),
            moisture_ratio_kg_per_kg: None,
            film: SurfaceFilm::dry(),
            provenance: WetnessProvenance::Synthetic,
        }
    }

    /// Returns `true` when both internal moisture and surface film are absent.
    pub fn is_dry(&self) -> bool {
        self.artistic_wetness.unwrap_or(0.0) == 0.0
            && self.moisture_ratio_kg_per_kg.unwrap_or(0.0) == 0.0
            && self.film.is_dry()
    }

    /// Validates all sample quantities.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(w) = self.artistic_wetness {
            validate_unit_interval("artistic_wetness", w)?;
        }
        if let Some(m) = self.moisture_ratio_kg_per_kg {
            validate_non_negative("moisture_ratio_kg_per_kg", m)?;
        }
        self.film.validate()
    }

    fn has_internal_moisture(&self) -> bool {
        self.artistic_wetness.unwrap_or(0.0) > 0.0
            || self.moisture_ratio_kg_per_kg.unwrap_or(0.0) > 0.0
    }
}

/// Pose- and stretch-independent material-space coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialCoord {
    /// Circumferential coordinate in material space.
    pub u: f64,
    /// Axial coordinate in material space.
    pub v: f64,
    /// When `true`, maps `u -> 1.0 - u` before periodic wrap or clamp.
    pub mirrored: bool,
}

impl MaterialCoord {
    /// Validates that `u` and `v` are finite.
    pub fn validate(&self) -> Result<(), String> {
        if !self.u.is_finite() {
            return Err("coord.u must be finite".to_string());
        }
        if !self.v.is_finite() {
            return Err("coord.v must be finite".to_string());
        }
        Ok(())
    }

    /// Resolves `(u, v)` after applying mirroring and wrap modes.
    fn resolve(&self, wrap_u: WrapMode, wrap_v: WrapMode) -> Result<(f64, f64), String> {
        self.validate()?;
        let raw_u = if self.mirrored { 1.0 - self.u } else { self.u };
        Ok((apply_wrap(raw_u, wrap_u), apply_wrap(self.v, wrap_v)))
    }
}

/// Spatial wetness field evaluated in material space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WetnessField {
    /// Everywhere dry.
    Dry,
    /// Constant sample across the entire domain.
    Uniform {
        /// Constant sample value.
        sample: WetnessSample,
    },
    /// Axial band over `[v_min, v_max]` with smooth transition width `transition_v`.
    AxialBand {
        /// Lower bound of band in `[0.0, 1.0]`.
        v_min: f64,
        /// Upper bound of band in `[v_min, 1.0]`.
        v_max: f64,
        /// Non-negative falloff width beyond `[v_min, v_max]`.
        transition_v: f64,
        /// Sample inside the band.
        inside: WetnessSample,
        /// Sample outside the band.
        outside: WetnessSample,
    },
    /// Elliptical local spot with periodic seam continuity in `u`.
    LocalSpot {
        /// Center `u` coordinate (wrapped periodically).
        center_u: f64,
        /// Center `v` coordinate.
        center_v: f64,
        /// Strictly positive radius along `u`.
        radius_u: f64,
        /// Strictly positive radius along `v`.
        radius_v: f64,
        /// Non-negative normalized radial falloff beyond radius 1.0.
        falloff: f64,
        /// Sample inside the spot.
        inside: WetnessSample,
        /// Sample outside the spot.
        outside: WetnessSample,
    },
    /// Row-major grid of wetness samples with configurable wrap modes.
    Grid {
        /// Grid width (`>= 1`).
        width: usize,
        /// Grid height (`>= 1`).
        height: usize,
        /// Horizontal wrap mode for `u`.
        wrap_u: WrapMode,
        /// Vertical wrap mode for `v`.
        wrap_v: WrapMode,
        /// Row-major cell array of length `width * height`.
        cells: Vec<WetnessSample>,
    },
}

impl WetnessField {
    /// Validates all field invariants and embedded samples.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Dry => Ok(()),
            Self::Uniform { sample } => sample.validate(),
            Self::AxialBand {
                v_min,
                v_max,
                transition_v,
                inside,
                outside,
            } => {
                validate_unit_interval("axial_band.v_min", *v_min)?;
                validate_unit_interval("axial_band.v_max", *v_max)?;
                if v_min > v_max {
                    return Err("axial_band.v_min must be <= axial_band.v_max".to_string());
                }
                validate_non_negative("axial_band.transition_v", *transition_v)?;
                inside.validate()?;
                outside.validate()
            }
            Self::LocalSpot {
                center_u,
                center_v,
                radius_u,
                radius_v,
                falloff,
                inside,
                outside,
            } => {
                if !center_u.is_finite() {
                    return Err("local_spot.center_u must be finite".to_string());
                }
                if !center_v.is_finite() {
                    return Err("local_spot.center_v must be finite".to_string());
                }
                if !radius_u.is_finite() || *radius_u <= 0.0 {
                    return Err("local_spot.radius_u must be finite and > 0.0".to_string());
                }
                if !radius_v.is_finite() || *radius_v <= 0.0 {
                    return Err("local_spot.radius_v must be finite and > 0.0".to_string());
                }
                validate_non_negative("local_spot.falloff", *falloff)?;
                inside.validate()?;
                outside.validate()
            }
            Self::Grid {
                width,
                height,
                cells,
                ..
            } => {
                if *width == 0 || *height == 0 {
                    return Err("grid dimensions must be >= 1".to_string());
                }
                let expected = width
                    .checked_mul(*height)
                    .ok_or_else(|| "grid dimensions overflow usize".to_string())?;
                if cells.len() != expected {
                    return Err(format!(
                        "grid cells length mismatch: expected {expected}, got {}",
                        cells.len()
                    ));
                }
                for (idx, cell) in cells.iter().enumerate() {
                    cell.validate()
                        .map_err(|e| format!("grid cell[{idx}] invalid: {e}"))?;
                }
                Ok(())
            }
        }
    }

    /// Evaluates the field at `coord` after validating both the field and coordinate.
    pub fn sample(&self, coord: MaterialCoord) -> Result<WetnessSample, String> {
        self.validate()?;
        let sampled = match self {
            Self::Dry => {
                coord.validate()?;
                WetnessSample::dry()
            }
            Self::Uniform { sample } => {
                coord.validate()?;
                *sample
            }
            Self::AxialBand {
                v_min,
                v_max,
                transition_v,
                inside,
                outside,
            } => {
                let (_, v) = coord.resolve(WrapMode::Periodic, WrapMode::Clamped)?;
                let t = axial_band_weight(v, *v_min, *v_max, *transition_v);
                blend_two(*outside, *inside, t)
            }
            Self::LocalSpot {
                center_u,
                center_v,
                radius_u,
                radius_v,
                falloff,
                inside,
                outside,
            } => {
                let (u, v) = coord.resolve(WrapMode::Periodic, WrapMode::Clamped)?;
                let du = periodic_delta(u, *center_u);
                let dv = v - *center_v;
                let norm_r = ((du / *radius_u).powi(2) + (dv / *radius_v).powi(2)).sqrt();
                let t = radial_weight(norm_r, *falloff);
                blend_two(*outside, *inside, t)
            }
            Self::Grid {
                width,
                height,
                wrap_u,
                wrap_v,
                cells,
            } => {
                let (u, v) = coord.resolve(*wrap_u, *wrap_v)?;
                let (i0, i1, tx) = axis_indices(u, *width, *wrap_u);
                let (j0, j1, ty) = axis_indices(v, *height, *wrap_v);
                let c00 = cells[j0 * *width + i0];
                let c10 = cells[j0 * *width + i1];
                let c01 = cells[j1 * *width + i0];
                let c11 = cells[j1 * *width + i1];
                let weights = [
                    (c00, (1.0 - tx) * (1.0 - ty)),
                    (c10, tx * (1.0 - ty)),
                    (c01, (1.0 - tx) * ty),
                    (c11, tx * ty),
                ];
                blend_weighted(&weights)
            }
        };
        sampled.validate()?;
        Ok(sampled)
    }

    /// Evaluates the field, falling back to [`WetnessSample::dry()`] with an error
    /// message if validation or sampling fails.
    pub fn sample_or_dry(&self, coord: MaterialCoord) -> (WetnessSample, Option<String>) {
        match self.sample(coord) {
            Ok(sample) => (sample, None),
            Err(err) => (WetnessSample::dry(), Some(err)),
        }
    }
}

/// Keyframe of a prescribed drying trajectory.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DryingKeyframe {
    /// Non-negative timestamp in seconds.
    pub time_s: f64,
    /// Multiplicative scale in `[0.0, 1.0]` for internal moisture quantities.
    pub moisture_scale: f64,
    /// Multiplicative scale in `[0.0, 1.0]` for surface film quantities.
    pub film_scale: f64,
}

impl DryingKeyframe {
    fn validate(&self) -> Result<(), String> {
        validate_non_negative("keyframe.time_s", self.time_s)?;
        validate_unit_interval("keyframe.moisture_scale", self.moisture_scale)?;
        validate_unit_interval("keyframe.film_scale", self.film_scale)
    }
}

/// Piecewise-linear drying trajectory with strictly increasing timestamps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DryingTrajectory {
    /// Non-empty sequence of strictly increasing keyframes.
    pub keyframes: Vec<DryingKeyframe>,
}

impl DryingTrajectory {
    /// Validates that keyframes are non-empty, valid, and strictly increasing in time.
    pub fn validate(&self) -> Result<(), String> {
        if self.keyframes.is_empty() {
            return Err("trajectory.keyframes must not be empty".to_string());
        }
        let mut prev_time: Option<f64> = None;
        for (idx, kf) in self.keyframes.iter().enumerate() {
            kf.validate()
                .map_err(|e| format!("trajectory.keyframes[{idx}] invalid: {e}"))?;
            if let Some(prev) = prev_time
                && kf.time_s <= prev
            {
                return Err(format!(
                    "trajectory.keyframes[{idx}].time_s ({}) must be strictly greater than {prev}",
                    kf.time_s
                ));
            }
            prev_time = Some(kf.time_s);
        }
        Ok(())
    }

    /// Evaluates `(moisture_scale, film_scale)` at `time_s`.
    ///
    /// Clamps to the first/last keyframe outside the trajectory range and linearly
    /// interpolates between adjacent keyframes.
    pub fn scales_at(&self, time_s: f64) -> Result<(f64, f64), String> {
        self.validate()?;
        validate_non_negative("time_s", time_s)?;

        let first = self.keyframes[0];
        if time_s <= first.time_s {
            return Ok((first.moisture_scale, first.film_scale));
        }
        let last = self.keyframes[self.keyframes.len() - 1];
        if time_s >= last.time_s {
            return Ok((last.moisture_scale, last.film_scale));
        }

        for pair in self.keyframes.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if time_s >= a.time_s && time_s <= b.time_s {
                let dt = b.time_s - a.time_s;
                let t = (time_s - a.time_s) / dt;
                return Ok((
                    lerp(a.moisture_scale, b.moisture_scale, t),
                    lerp(a.film_scale, b.film_scale, t),
                ));
            }
        }
        Ok((last.moisture_scale, last.film_scale))
    }
}

/// Wearing-instance-owned wetness contract state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WetnessInstanceState {
    /// Contract schema version (must equal [`WETNESS_SCHEMA_VERSION`]).
    pub version: u32,
    /// When `false`, evaluation always yields [`WetnessSample::dry()`].
    pub enabled: bool,
    /// Non-empty identifier of the wearing instance.
    pub instance_id: String,
    /// Driver responsible for time evolution.
    pub driver: WetnessDriver,
    /// Instance-level provenance tag.
    pub provenance: WetnessProvenance,
    /// Human-readable provenance note.
    pub provenance_note: String,
    /// Spatial wetness field.
    pub field: WetnessField,
    /// Optional prescribed drying trajectory.
    pub trajectory: Option<DryingTrajectory>,
}

impl WetnessInstanceState {
    /// Validates schema version, identifiers, driver, field, and optional trajectory.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != WETNESS_SCHEMA_VERSION {
            return Err(format!(
                "unsupported wetness schema version: expected {WETNESS_SCHEMA_VERSION}, got {}",
                self.version
            ));
        }
        if self.instance_id.trim().is_empty() {
            return Err("instance_id must not be empty".to_string());
        }
        if let WetnessDriver::ExternalHost { driver_id } = &self.driver
            && driver_id.trim().is_empty()
        {
            return Err("driver.driver_id must not be empty for external_host".to_string());
        }
        self.field.validate()?;
        if let Some(trajectory) = &self.trajectory {
            trajectory.validate()?;
        }
        Ok(())
    }

    /// Evaluates an optional wetness state at `(coord, time_s)`.
    ///
    /// Returns exact [`WetnessSample::dry()`] when `state` is `None` or disabled.
    pub fn eval_optional(
        state: Option<&WetnessInstanceState>,
        coord: MaterialCoord,
        time_s: f64,
    ) -> Result<WetnessSample, String> {
        let Some(state) = state else {
            return Ok(WetnessSample::dry());
        };
        if !state.enabled {
            return Ok(WetnessSample::dry());
        }
        state.validate()?;
        validate_non_negative("time_s", time_s)?;
        state.sample_field(&state.field, coord, time_s)
    }

    fn sample_field(
        &self,
        field: &WetnessField,
        coord: MaterialCoord,
        time_s: f64,
    ) -> Result<WetnessSample, String> {
        let mut sample = field.sample(coord)?;
        sample.provenance = self.provenance.conservative_with(sample.provenance);
        if let Some(trajectory) = &self.trajectory {
            let (moisture_scale, film_scale) = trajectory.scales_at(time_s)?;
            sample = apply_drying_scales(sample, moisture_scale, film_scale);
        }
        sample.validate()?;
        Ok(sample)
    }
}

/// Deterministic stateful session over a [`WetnessInstanceState`].
#[derive(Clone, Debug)]
pub struct WetnessSession {
    initial_state: WetnessInstanceState,
    current_field: WetnessField,
    current_time_s: f64,
    step_count: u64,
}

impl WetnessSession {
    /// Creates a new session after validating `state`.
    pub fn new(state: WetnessInstanceState) -> Result<Self, String> {
        state.validate()?;
        let current_field = state.field.clone();
        Ok(Self {
            initial_state: state,
            current_field,
            current_time_s: 0.0,
            step_count: 0,
        })
    }

    /// Returns the pristine initial state captured at construction.
    pub fn initial_state(&self) -> &WetnessInstanceState {
        &self.initial_state
    }

    /// Returns the current simulation time in seconds.
    pub fn current_time_s(&self) -> f64 {
        self.current_time_s
    }

    /// Returns the number of accepted time steps or external updates since creation/reset.
    pub fn step_count(&self) -> u64 {
        self.step_count
    }

    /// Returns the currently active wetness field.
    pub fn current_field(&self) -> &WetnessField {
        &self.current_field
    }

    /// Advances the session clock monotonically to `time_s`.
    pub fn advance_to(&mut self, time_s: f64) -> Result<(), String> {
        validate_monotonic_time(self.current_time_s, time_s)?;
        self.current_time_s = time_s;
        self.step_count = self.step_count.saturating_add(1);
        Ok(())
    }

    /// Replaces the active field at a monotonically non-decreasing `time_s`.
    pub fn apply_external_field(
        &mut self,
        time_s: f64,
        field: WetnessField,
    ) -> Result<(), String> {
        validate_monotonic_time(self.current_time_s, time_s)?;
        field.validate()?;
        self.current_time_s = time_s;
        self.current_field = field;
        self.step_count = self.step_count.saturating_add(1);
        Ok(())
    }

    /// Evaluates the session at `coord` for the current time and field.
    pub fn sample(&self, coord: MaterialCoord) -> Result<WetnessSample, String> {
        if !self.initial_state.enabled {
            return Ok(WetnessSample::dry());
        }
        self.initial_state
            .sample_field(&self.current_field, coord, self.current_time_s)
    }

    /// Restores the pristine initial field, `current_time_s = 0.0`, and `step_count = 0`.
    pub fn reset(&mut self) {
        self.current_field = self.initial_state.field.clone();
        self.current_time_s = 0.0;
        self.step_count = 0;
    }
}

fn validate_unit_interval(name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!("{name} must be finite and in [0.0, 1.0], got {value}"));
    }
    Ok(())
}

fn validate_non_negative(name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() || value < 0.0 {
        return Err(format!("{name} must be finite and >= 0.0, got {value}"));
    }
    Ok(())
}

fn validate_monotonic_time(current_time_s: f64, next_time_s: f64) -> Result<(), String> {
    if !next_time_s.is_finite() {
        return Err(format!("time_s must be finite, got {next_time_s}"));
    }
    if next_time_s < current_time_s {
        return Err(format!(
            "time_s ({next_time_s}) must not move backwards before current_time_s ({current_time_s})"
        ));
    }
    Ok(())
}

fn apply_wrap(value: f64, mode: WrapMode) -> f64 {
    match mode {
        WrapMode::Periodic => {
            let wrapped = value.rem_euclid(1.0);
            if wrapped == 0.0 || wrapped == 1.0 {
                0.0
            } else {
                wrapped
            }
        }
        WrapMode::Clamped => value.clamp(0.0, 1.0),
    }
}

fn periodic_delta(u: f64, center_u: f64) -> f64 {
    let mut du = (u - center_u).rem_euclid(1.0);
    if du > 0.5 {
        du -= 1.0;
    }
    du
}

fn smoothstep01(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn axial_band_weight(v: f64, v_min: f64, v_max: f64, transition_v: f64) -> f64 {
    if v >= v_min && v <= v_max {
        return 1.0;
    }
    if transition_v == 0.0 {
        return 0.0;
    }
    let dist = if v < v_min { v_min - v } else { v - v_max };
    if dist >= transition_v {
        0.0
    } else {
        smoothstep01(1.0 - dist / transition_v)
    }
}

fn radial_weight(norm_r: f64, falloff: f64) -> f64 {
    if norm_r <= 1.0 {
        return 1.0;
    }
    if falloff == 0.0 || norm_r >= 1.0 + falloff {
        return 0.0;
    }
    smoothstep01(1.0 - (norm_r - 1.0) / falloff)
}

fn axis_indices(coord: f64, size: usize, wrap: WrapMode) -> (usize, usize, f64) {
    if size <= 1 {
        return (0, 0, 0.0);
    }
    match wrap {
        WrapMode::Periodic => {
            let scaled = coord * size as f64;
            let base = scaled.floor();
            let i0 = (base as usize) % size;
            let i1 = (i0 + 1) % size;
            let frac = (scaled - base).clamp(0.0, 1.0);
            (i0, i1, frac)
        }
        WrapMode::Clamped => {
            let max_idx = size - 1;
            let scaled = coord.clamp(0.0, 1.0) * max_idx as f64;
            let base = scaled.floor();
            let i0 = (base as usize).min(max_idx);
            let i1 = (i0 + 1).min(max_idx);
            let frac = (scaled - base).clamp(0.0, 1.0);
            (i0, i1, frac)
        }
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn blend_two(outside: WetnessSample, inside: WetnessSample, t: f64) -> WetnessSample {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return outside;
    }
    if t >= 1.0 {
        return inside;
    }
    blend_weighted(&[(outside, 1.0 - t), (inside, t)])
}

fn blend_weighted(items: &[(WetnessSample, f64)]) -> WetnessSample {
    let active: Vec<(WetnessSample, f64)> = items.iter().copied().filter(|(_, w)| *w > 0.0).collect();
    if active.is_empty() {
        return WetnessSample::dry();
    }
    if active.len() == 1 {
        return active[0].0;
    }

    let total_w: f64 = active.iter().map(|(_, w)| *w).sum();
    let inv_w = 1.0 / total_w;

    let artistic_wetness = if active.iter().all(|(s, _)| s.artistic_wetness.is_some()) {
        let sum: f64 = active
            .iter()
            .map(|(s, w)| s.artistic_wetness.unwrap_or(0.0) * *w)
            .sum();
        Some((sum * inv_w).clamp(0.0, 1.0))
    } else {
        None
    };

    let moisture_ratio_kg_per_kg =
        blend_optional_nonnegative(&active, inv_w, |s| s.moisture_ratio_kg_per_kg);

    let film_coverage = {
        let sum: f64 = active.iter().map(|(s, w)| s.film.coverage * *w).sum();
        (sum * inv_w).clamp(0.0, 1.0)
    };

    let film_thickness_m =
        blend_optional_nonnegative(&active, inv_w, |s| s.film.thickness_m);

    let provenance = active
        .iter()
        .skip(1)
        .fold(active[0].0.provenance, |acc, (s, _)| {
            acc.conservative_with(s.provenance)
        });

    let mut blended = WetnessSample {
        regime: WetnessRegime::Dry,
        artistic_wetness,
        moisture_ratio_kg_per_kg,
        film: SurfaceFilm {
            coverage: film_coverage,
            thickness_m: film_thickness_m,
        },
        provenance,
    };

    blended.regime = if blended.is_dry() {
        WetnessRegime::Dry
    } else if !blended.has_internal_moisture() && blended.film.has_film() {
        WetnessRegime::FilmOnly
    } else {
        let first_regime = active[0].0.regime;
        if active.iter().all(|(s, _)| s.regime == first_regime) {
            first_regime
        } else {
            WetnessRegime::LocallyDamp
        }
    };

    blended
}

/// Convex average of a validated, non-negative quantity. Unknown contributors
/// stay unknown; a constant field stays exact, even at f64::MAX.
fn blend_optional_nonnegative(
    active: &[(WetnessSample, f64)],
    inv_w: f64,
    quantity: impl Fn(&WetnessSample) -> Option<f64>,
) -> Option<f64> {
    let mut lo = f64::INFINITY;
    let mut hi: f64 = 0.0;
    let mut sum = 0.0;
    for (sample, weight) in active {
        let value = quantity(sample)?;
        lo = lo.min(value);
        hi = hi.max(value);
        sum += value * *weight;
    }
    if lo == hi {
        return Some(hi);
    }

    let direct = sum * inv_w;
    if direct.is_finite() {
        return Some(direct.clamp(lo, hi));
    }

    // The exact average cannot exceed the greatest input. If roundoff near
    // f64::MAX overflowed the ordinary sum, average normalized values instead.
    let mut scaled = 0.0;
    for (sample, weight) in active {
        scaled += (quantity(sample)? / hi) * *weight;
    }
    Some(((scaled * inv_w).clamp(0.0, 1.0) * hi).clamp(lo, hi))
}

fn apply_drying_scales(sample: WetnessSample, moisture_scale: f64, film_scale: f64) -> WetnessSample {
    let mut scaled = WetnessSample {
        regime: sample.regime,
        artistic_wetness: sample
            .artistic_wetness
            .map(|w| (w * moisture_scale).clamp(0.0, 1.0)),
        moisture_ratio_kg_per_kg: sample
            .moisture_ratio_kg_per_kg
            .map(|m| (m * moisture_scale).max(0.0)),
        film: sample.film.scaled(film_scale),
        provenance: sample.provenance,
    };

    scaled.regime = if scaled.is_dry() {
        WetnessRegime::Dry
    } else if !scaled.has_internal_moisture() && scaled.film.has_film() {
        WetnessRegime::FilmOnly
    } else if moisture_scale < 1.0 || film_scale < 1.0 {
        WetnessRegime::Drying
    } else {
        sample.regime
    };

    scaled
}
