//! Standalone material-point mechanics coupling reference for wet/dry textiles.
//!
//! Consumes [`crate::wetness`] state and [`crate::thickness`] caliper profiles
//! without mutating `Product`, `Yarn`, `Recipe`, or `ThicknessProfile` assets.
//! All quantities use SI units (`m`, `N`, `Pa`, `kg`, `J`, `s`).

use serde::{Deserialize, Serialize};

use crate::fabric::Source;
use crate::thickness::{self, Control, Knot, ThicknessProfile};
use crate::wetness::{MaterialCoord, WetnessProvenance, WetnessSample, WetnessSession};

/// Feature flags gating individual wet/dry mechanics coupling channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WetMechanicsChannels {
    /// Couples internal wetness and surface film into `(mu_static, mu_kinetic)`.
    pub friction: bool,
    /// Couples internal wetness into compression compliance and hysteresis retention.
    pub compression_recovery: bool,
}

impl WetMechanicsChannels {
    /// Enables all wet/dry mechanics coupling channels.
    pub const fn all() -> Self {
        Self {
            friction: true,
            compression_recovery: true,
        }
    }

    /// Disables all wet/dry mechanics coupling channels (exact dry parity).
    pub const fn none() -> Self {
        Self {
            friction: false,
            compression_recovery: false,
        }
    }
}

/// Built-in synthetic coupon identifiers mapped to [`ThicknessProfile::coupons`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WetCouponKind {
    /// Thin silk coupon (`ThicknessProfile::coupons(true)[0]`).
    ThinSilk,
    /// Plain cotton coupon (`ThicknessProfile::coupons(true)[1]`).
    PlainCotton,
    /// Full terry sole coupon (`ThicknessProfile::coupons(true)[3]`).
    TerrySole,
}

impl WetCouponKind {
    /// Returns the hysteretic dry [`ThicknessProfile`] for this synthetic coupon.
    pub fn thickness_profile(self) -> ThicknessProfile {
        let coupons = ThicknessProfile::coupons(true);
        match self {
            Self::ThinSilk => coupons[0].clone(),
            Self::PlainCotton => coupons[1].clone(),
            Self::TerrySole => coupons[3].clone(),
        }
    }
}

/// Strictly validated wet/dry friction coupling parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WetFrictionTable {
    /// Dry static friction coefficient (`>= dry_mu_kinetic >= 0.0`).
    pub dry_mu_static: f64,
    /// Dry kinetic friction coefficient (`0.0 <= dry_mu_kinetic <= dry_mu_static`).
    pub dry_mu_kinetic: f64,
    /// Additive shift to static friction at internal wetness `w = 1.0`.
    pub wet_mu_static_delta: f64,
    /// Additive shift to kinetic friction at internal wetness `w = 1.0`.
    pub wet_mu_kinetic_delta: f64,
    /// Independent surface-film multiplier in `(0.0, 1.0]` at `film.coverage = 1.0`.
    /// Interpolated as `1.0 + film_coverage * (factor - 1.0)`.
    pub film_lubrication_factor: f64,
    /// Valid internal-wetness domain; must be finite and contain `[0.0, 1.0]`.
    pub domain_wetness: [f64; 2],
    /// Provenance classification for the friction table.
    pub provenance: WetnessProvenance,
    /// Human-readable provenance note.
    pub provenance_note: String,
}

impl WetFrictionTable {
    /// Returns a clearly marked synthetic friction table for `kind`.
    pub fn for_coupon(kind: WetCouponKind) -> Self {
        match kind {
            WetCouponKind::ThinSilk => Self {
                dry_mu_static: 0.28,
                dry_mu_kinetic: 0.22,
                wet_mu_static_delta: 0.08,
                wet_mu_kinetic_delta: 0.05,
                film_lubrication_factor: 0.55,
                domain_wetness: [0.0, 1.0],
                provenance: WetnessProvenance::Synthetic,
                provenance_note: "synthetic-238-thin-silk-friction".to_string(),
            },
            WetCouponKind::PlainCotton => Self {
                dry_mu_static: 0.48,
                dry_mu_kinetic: 0.36,
                wet_mu_static_delta: 0.18,
                wet_mu_kinetic_delta: 0.12,
                film_lubrication_factor: 0.65,
                domain_wetness: [0.0, 1.0],
                provenance: WetnessProvenance::Synthetic,
                provenance_note: "synthetic-238-plain-cotton-friction".to_string(),
            },
            WetCouponKind::TerrySole => Self {
                dry_mu_static: 0.62,
                dry_mu_kinetic: 0.48,
                wet_mu_static_delta: 0.22,
                wet_mu_kinetic_delta: 0.14,
                film_lubrication_factor: 0.60,
                domain_wetness: [0.0, 1.0],
                provenance: WetnessProvenance::Synthetic,
                provenance_note: "synthetic-238-terry-sole-friction".to_string(),
            },
        }
    }

    /// Validates all friction table invariants.
    pub fn validate(&self) -> Result<(), String> {
        validate_non_negative("friction.dry_mu_static", self.dry_mu_static)?;
        validate_non_negative("friction.dry_mu_kinetic", self.dry_mu_kinetic)?;
        if self.dry_mu_kinetic > self.dry_mu_static {
            return Err(format!(
                "friction.dry_mu_kinetic ({}) must be <= dry_mu_static ({})",
                self.dry_mu_kinetic, self.dry_mu_static
            ));
        }
        validate_finite("friction.wet_mu_static_delta", self.wet_mu_static_delta)?;
        validate_finite("friction.wet_mu_kinetic_delta", self.wet_mu_kinetic_delta)?;
        if !self.film_lubrication_factor.is_finite()
            || self.film_lubrication_factor <= 0.0
            || self.film_lubrication_factor > 1.0
        {
            return Err(format!(
                "friction.film_lubrication_factor must be finite and in (0.0, 1.0], got {}",
                self.film_lubrication_factor
            ));
        }
        let [lo, hi] = self.domain_wetness;
        validate_finite("friction.domain_wetness[0]", lo)?;
        validate_finite("friction.domain_wetness[1]", hi)?;
        if lo > 0.0 || hi < 1.0 {
            return Err(format!(
                "friction.domain_wetness [{lo}, {hi}] must contain [0.0, 1.0]"
            ));
        }
        if self.provenance_note.trim().is_empty() {
            return Err("friction.provenance_note must not be empty".to_string());
        }
        Ok(())
    }

    /// Evaluates `(mu_static, mu_kinetic)` at `wetness`.
    ///
    /// When `!enabled` or `wetness.is_dry()`, returns exact dry coefficients.
    /// Enforces `0.0 <= mu_kinetic <= mu_static` at every queried state.
    pub fn evaluate(&self, wetness: &WetnessSample, enabled: bool) -> Result<(f64, f64), String> {
        self.validate()?;
        wetness.validate()?;
        if !enabled || wetness.is_dry() {
            return Ok((self.dry_mu_static, self.dry_mu_kinetic));
        }

        let w = internal_wetness(wetness)?;
        if w < self.domain_wetness[0] || w > self.domain_wetness[1] {
            return Err(format!(
                "wetness {w} outside friction.domain_wetness [{}, {}]",
                self.domain_wetness[0], self.domain_wetness[1]
            ));
        }

        let film_mul = 1.0 + wetness.film.coverage * (self.film_lubrication_factor - 1.0);
        let mu_static = (self.dry_mu_static + w * self.wet_mu_static_delta) * film_mul;
        let mu_kinetic = (self.dry_mu_kinetic + w * self.wet_mu_kinetic_delta) * film_mul;

        validate_non_negative("effective_mu_static", mu_static)?;
        validate_non_negative("effective_mu_kinetic", mu_kinetic)?;
        if mu_kinetic > mu_static {
            return Err(format!(
                "effective mu_kinetic ({mu_kinetic}) exceeds effective mu_static ({mu_static}) at w={w}"
            ));
        }
        Ok((mu_static, mu_kinetic))
    }
}

/// Strictly validated wet/dry compression and hysteresis coupling parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WetCompressionTable {
    /// Compliance/pressure softening factor in `[0.0, 0.8]`.
    /// Pressure knots scale as `1.0 - softening_factor * w`.
    pub softening_factor: f64,
    /// Additional unloading retention factor in `[0.0, 0.5]`.
    /// Preserves strictly increasing unloading closure with pressure.
    pub hysteresis_retention_delta: f64,
    /// Provenance classification for the compression table.
    pub provenance: WetnessProvenance,
    /// Human-readable provenance note.
    pub provenance_note: String,
}

impl WetCompressionTable {
    /// Returns a clearly marked synthetic compression table for `kind`.
    pub fn for_coupon(kind: WetCouponKind) -> Self {
        match kind {
            WetCouponKind::ThinSilk => Self {
                softening_factor: 0.15,
                hysteresis_retention_delta: 0.08,
                provenance: WetnessProvenance::Synthetic,
                provenance_note: "synthetic-238-thin-silk-compression".to_string(),
            },
            WetCouponKind::PlainCotton => Self {
                softening_factor: 0.30,
                hysteresis_retention_delta: 0.18,
                provenance: WetnessProvenance::Synthetic,
                provenance_note: "synthetic-238-plain-cotton-compression".to_string(),
            },
            WetCouponKind::TerrySole => Self {
                softening_factor: 0.40,
                hysteresis_retention_delta: 0.25,
                provenance: WetnessProvenance::Synthetic,
                provenance_note: "synthetic-238-terry-sole-compression".to_string(),
            },
        }
    }

    /// Validates all compression table invariants.
    pub fn validate(&self) -> Result<(), String> {
        if !self.softening_factor.is_finite()
            || !(0.0..=0.8).contains(&self.softening_factor)
        {
            return Err(format!(
                "compression.softening_factor must be finite and in [0.0, 0.8], got {}",
                self.softening_factor
            ));
        }
        if !self.hysteresis_retention_delta.is_finite()
            || !(0.0..=0.5).contains(&self.hysteresis_retention_delta)
        {
            return Err(format!(
                "compression.hysteresis_retention_delta must be finite and in [0.0, 0.5], got {}",
                self.hysteresis_retention_delta
            ));
        }
        if self.provenance_note.trim().is_empty() {
            return Err("compression.provenance_note must not be empty".to_string());
        }
        Ok(())
    }

    /// Builds an effective [`ThicknessProfile`] modulated by internal wetness `w`.
    ///
    /// When `w == 0.0`, returns a clone of `dry` untouched.
    fn modulate_profile(&self, dry: &ThicknessProfile, w: f64) -> Result<ThicknessProfile, String> {
        self.validate()?;
        if !w.is_finite() || !(0.0..=1.0).contains(&w) {
            return Err(format!("internal wetness must be finite and in [0.0, 1.0], got {w}"));
        }
        if w == 0.0 {
            return Ok(dry.clone());
        }

        let pressure_scale = 1.0 - self.softening_factor * w;
        let retention_blend = self.hysteresis_retention_delta * w;
        let mut modulated = dry.clone();
        modulated.reference_pressure_pa *= pressure_scale;

        let last_idx = modulated.curve.len().saturating_sub(1);
        let max_load = modulated.curve[last_idx].load;
        for (idx, knot) in modulated.curve.iter_mut().enumerate() {
            knot.pressure_pa *= pressure_scale;
            if idx > 0 && idx < last_idx {
                // Convex combination toward max_load preserves load <= unload < 1.0
                // and strict monotonicity across consecutive knots.
                knot.unload = knot.unload + retention_blend * (max_load - knot.unload);
            }
        }
        Ok(modulated)
    }
}

/// Snapshot receipt emitted after each accepted wet/dry mechanics step.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct WetMechanicsReceipt {
    /// Simulation timestamp in seconds.
    pub time_s: f64,
    /// Constant dry solid mass in kilograms.
    pub dry_mass_kg: f64,
    /// Constant solid thickness in meters for the fixed stretch.
    pub solid_thickness_m: f64,
    /// Current material thickness in meters (`>= solid_thickness_m`).
    pub thickness_m: f64,
    /// Current closure below free thickness in meters.
    pub closure_m: f64,
    /// Residual closure on the current unloading branch at zero load, in meters.
    /// Curve remapping may change this value; it is not permanent residual history.
    pub residual_m: f64,
    /// Rebound from peak closure to current closure in meters.
    pub rebound_m: f64,
    /// Current normal contact pressure in pascals.
    pub pressure_pa: f64,
    /// Accumulated tangential slip distance in meters.
    pub cumulative_slip_m: f64,
    /// Whether the most recent contact step slipped (`true`) or stuck (`false`).
    pub slipped_last_step: bool,
    /// Effective static friction coefficient used at the current state.
    pub effective_mu_static: f64,
    /// Effective kinetic friction coefficient used at the current state.
    pub effective_mu_kinetic: f64,
    /// Signed net compression work per unit area (positive for loading, J/m²).
    /// Does not estimate irreversible dissipation or work due solely to wetness changes.
    pub compression_net_work_j_m2: f64,
    /// Accumulated frictional dissipation in `J` (`>= 0.0`).
    pub friction_dissipation_j: f64,
    /// `true` once drying has advanced while preserving prior mechanical history.
    pub history_preserved: bool,
    /// Conservative input provenance, including earlier steps in its history.
    /// The receipt itself is a model prediction, not a measurement.
    pub provenance: WetnessProvenance,
}

/// Stateful material-point session coupling wetness, compression, and contact slip.
///
/// The session owns its wetness input and advances its own clock. It does not
/// observe external field changes applied to a separate WetnessSession.
#[derive(Clone, Debug)]
pub struct WetMechanicsSession {
    dry_profile: ThicknessProfile,
    stretch: [f64; 2],
    friction: WetFrictionTable,
    compression: WetCompressionTable,
    channels: WetMechanicsChannels,
    wetness: WetnessSession,
    compression_session: thickness::Session,
    active_compression_wetness: f64,
    base_dry_mass_kg: f64,
    base_solid_thickness_m: f64,
    receipt: WetMechanicsReceipt,
}

impl WetMechanicsSession {
    /// Creates a new validated wet/dry material-point mechanics session.
    pub fn new(
        profile: ThicknessProfile,
        stretch: [f64; 2],
        friction: WetFrictionTable,
        compression: WetCompressionTable,
        channels: WetMechanicsChannels,
        wetness: WetnessSession,
    ) -> Result<Self, String> {
        friction.validate()?;
        compression.validate()?;
        let compression_session =
            thickness::Session::new(profile.clone(), stretch).map_err(str::to_string)?;
        let accepted = compression_session.accepted();
        let initial_provenance = initial_provenance(&profile, &friction, &compression, &wetness);

        let receipt = WetMechanicsReceipt {
            time_s: wetness.current_time_s(),
            dry_mass_kg: accepted.mass_kg,
            solid_thickness_m: accepted.solid_thickness_m,
            thickness_m: accepted.thickness_m,
            closure_m: accepted.closure_m,
            residual_m: accepted.residual_m,
            rebound_m: accepted.rebound_m,
            pressure_pa: accepted.pressure_pa,
            cumulative_slip_m: 0.0,
            slipped_last_step: false,
            effective_mu_static: friction.dry_mu_static,
            effective_mu_kinetic: friction.dry_mu_kinetic,
            compression_net_work_j_m2: 0.0,
            friction_dissipation_j: 0.0,
            history_preserved: false,
            provenance: initial_provenance,
        };

        Ok(Self {
            dry_profile: profile,
            stretch,
            friction,
            compression,
            channels,
            wetness,
            compression_session,
            active_compression_wetness: 0.0,
            base_dry_mass_kg: accepted.mass_kg,
            base_solid_thickness_m: accepted.solid_thickness_m,
            receipt,
        })
    }

    /// Creates a session pre-populated with synthetic coupon tables for `kind`.
    pub fn for_coupon(
        kind: WetCouponKind,
        stretch: [f64; 2],
        channels: WetMechanicsChannels,
        wetness: WetnessSession,
    ) -> Result<Self, String> {
        Self::new(
            kind.thickness_profile(),
            stretch,
            WetFrictionTable::for_coupon(kind),
            WetCompressionTable::for_coupon(kind),
            channels,
            wetness,
        )
    }

    /// Returns the latest accepted mechanics receipt.
    pub fn receipt(&self) -> WetMechanicsReceipt {
        self.receipt
    }

    /// Advances wetness monotonically to `time_s`, samples at `coord`, and applies
    /// a compression control step.
    ///
    /// With compression coupling disabled or a wholly dry history, follows the
    /// dry [thickness session](thickness::Session). Returning to dry preserves past work.
    pub fn step_compression(
        &mut self,
        time_s: f64,
        coord: MaterialCoord,
        control: Control,
    ) -> Result<WetMechanicsReceipt, String> {
        let (preview_wetness, sample) = self.preview_wetness(time_s, coord)?;
        let (mu_s, mu_k) = self.friction.evaluate(&sample, self.channels.friction)?;
        let target_w = if self.channels.compression_recovery && !sample.is_dry() {
            internal_wetness(&sample)?
        } else {
            0.0
        };

        let mut next_comp = self.compression_session.clone();

        if (target_w - self.active_compression_wetness).abs() > 0.0 {
            let old = next_comp.accepted();
            let modulated = self.compression.modulate_profile(&self.dry_profile, target_w)?;
            let max_pa = modulated
                .curve
                .last()
                .map(|k: &Knot| k.pressure_pa)
                .unwrap_or(0.0);
            let mut rebuilt =
                thickness::Session::new(modulated, self.stretch).map_err(str::to_string)?;
            if old.unloading && old.peak_pa > 0.0 {
                let peak = old.peak_pa.min(max_pa);
                rebuilt
                    .apply(Control::PressurePa(peak))
                    .map_err(str::to_string)?;
            }
            if old.pressure_pa > 0.0 || old.unloading {
                let cur_p = old.pressure_pa.min(max_pa);
                rebuilt
                    .apply(Control::PressurePa(cur_p))
                    .map_err(str::to_string)?;
            }
            next_comp = rebuilt;
        }

        let before_work = next_comp.accepted().work_j_m2;
        let after = next_comp.apply(control).map_err(str::to_string)?;
        // Account only for the requested control. Replaying history to change
        // constitutive curves must neither create work nor erase prior work.
        let delta_work = after.work_j_m2 - before_work;
        let next_work = self.receipt.compression_net_work_j_m2 + delta_work;
        validate_finite("compression_net_work_j_m2", next_work)?;

        self.wetness = preview_wetness;
        self.compression_session = next_comp;
        self.active_compression_wetness = target_w;
        self.receipt.time_s = time_s;
        self.receipt.dry_mass_kg = self.base_dry_mass_kg;
        self.receipt.solid_thickness_m = self.base_solid_thickness_m;
        self.receipt.thickness_m = after.thickness_m.max(self.base_solid_thickness_m);
        self.receipt.closure_m = after.closure_m;
        self.receipt.residual_m = after.residual_m;
        self.receipt.rebound_m = after.rebound_m;
        self.receipt.pressure_pa = after.pressure_pa;
        self.receipt.effective_mu_static = mu_s;
        self.receipt.effective_mu_kinetic = mu_k;
        self.receipt.compression_net_work_j_m2 = next_work;
        self.receipt.provenance = self.merged_provenance(sample.provenance);
        Ok(self.receipt)
    }

    /// Advances wetness monotonically to `time_s`, evaluates effective friction at
    /// `coord`, and applies a Coulomb stick/slip contact step.
    pub fn step_contact_slip(
        &mut self,
        time_s: f64,
        coord: MaterialCoord,
        normal_load_n: f64,
        tangential_force_n: f64,
        imposed_displacement_m: f64,
    ) -> Result<WetMechanicsReceipt, String> {
        validate_non_negative("normal_load_n", normal_load_n)?;
        validate_finite("tangential_force_n", tangential_force_n)?;
        validate_non_negative("imposed_displacement_m", imposed_displacement_m)?;

        let (preview_wetness, sample) = self.preview_wetness(time_s, coord)?;
        let (mu_s, mu_k) = self.friction.evaluate(&sample, self.channels.friction)?;

        let threshold = mu_s * normal_load_n;
        validate_finite("static friction threshold", threshold)?;
        let slipped = tangential_force_n.abs() > threshold;
        let mut cumulative_slip_m = self.receipt.cumulative_slip_m;
        let mut friction_dissipation_j = self.receipt.friction_dissipation_j;
        if slipped {
            cumulative_slip_m += imposed_displacement_m;
            friction_dissipation_j += mu_k * normal_load_n * imposed_displacement_m;
            validate_non_negative("cumulative_slip_m", cumulative_slip_m)?;
            validate_non_negative("friction_dissipation_j", friction_dissipation_j)?;
        }

        self.wetness = preview_wetness;
        self.receipt.cumulative_slip_m = cumulative_slip_m;
        self.receipt.friction_dissipation_j = friction_dissipation_j;
        self.receipt.time_s = time_s;
        self.receipt.dry_mass_kg = self.base_dry_mass_kg;
        self.receipt.solid_thickness_m = self.base_solid_thickness_m;
        self.receipt.slipped_last_step = slipped;
        self.receipt.effective_mu_static = mu_s;
        self.receipt.effective_mu_kinetic = mu_k;
        self.receipt.provenance = self.merged_provenance(sample.provenance);
        Ok(self.receipt)
    }

    /// Advances wetness monotonically along a drying trajectory while preserving
    /// accumulated slip, residual, compression work, and friction dissipation.
    pub fn advance_drying(
        &mut self,
        time_s: f64,
        coord: MaterialCoord,
    ) -> Result<WetMechanicsReceipt, String> {
        let (preview_wetness, sample) = self.preview_wetness(time_s, coord)?;
        let (mu_s, mu_k) = self.friction.evaluate(&sample, self.channels.friction)?;

        self.wetness = preview_wetness;
        self.receipt.time_s = time_s;
        self.receipt.dry_mass_kg = self.base_dry_mass_kg;
        self.receipt.solid_thickness_m = self.base_solid_thickness_m;
        self.receipt.effective_mu_static = mu_s;
        self.receipt.effective_mu_kinetic = mu_k;
        self.receipt.history_preserved = true;
        self.receipt.provenance = self.merged_provenance(sample.provenance);
        Ok(self.receipt)
    }

    /// Restores both wetness and mechanical history cleanly to the initial state.
    pub fn reset(&mut self) -> Result<WetMechanicsReceipt, String> {
        let compression_session =
            thickness::Session::new(self.dry_profile.clone(), self.stretch).map_err(str::to_string)?;
        self.wetness.reset();
        self.compression_session = compression_session;
        let accepted = self.compression_session.accepted();
        self.active_compression_wetness = 0.0;
        self.base_dry_mass_kg = accepted.mass_kg;
        self.base_solid_thickness_m = accepted.solid_thickness_m;
        self.receipt = WetMechanicsReceipt {
            time_s: 0.0,
            dry_mass_kg: accepted.mass_kg,
            solid_thickness_m: accepted.solid_thickness_m,
            thickness_m: accepted.thickness_m,
            closure_m: accepted.closure_m,
            residual_m: accepted.residual_m,
            rebound_m: accepted.rebound_m,
            pressure_pa: accepted.pressure_pa,
            cumulative_slip_m: 0.0,
            slipped_last_step: false,
            effective_mu_static: self.friction.dry_mu_static,
            effective_mu_kinetic: self.friction.dry_mu_kinetic,
            compression_net_work_j_m2: 0.0,
            friction_dissipation_j: 0.0,
            history_preserved: false,
            provenance: initial_provenance(
                &self.dry_profile,
                &self.friction,
                &self.compression,
                &self.wetness,
            ),
        };
        Ok(self.receipt)
    }

    fn preview_wetness(
        &self,
        time_s: f64,
        coord: MaterialCoord,
    ) -> Result<(WetnessSession, WetnessSample), String> {
        let mut preview = self.wetness.clone();
        preview.advance_to(time_s)?;
        let sample = preview.sample(coord)?;
        Ok((preview, sample))
    }

    fn merged_provenance(&self, sample_provenance: WetnessProvenance) -> WetnessProvenance {
        self.receipt.provenance.conservative_with(sample_provenance)
    }
}

fn internal_wetness(sample: &WetnessSample) -> Result<f64, String> {
    sample.validate()?;
    if let Some(w) = sample.artistic_wetness {
        return Ok(w);
    }
    if sample.moisture_ratio_kg_per_kg.unwrap_or(0.0) > 0.0 {
        return Err(
            "internal wetness coupling requires artistic_wetness when moisture_ratio_kg_per_kg > 0.0"
                .to_string(),
        );
    }
    Ok(0.0)
}

fn validate_finite(name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() {
        return Err(format!("{name} must be finite, got {value}"));
    }
    Ok(())
}

fn validate_non_negative(name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() || value < 0.0 {
        return Err(format!("{name} must be finite and >= 0.0, got {value}"));
    }
    Ok(())
}

fn initial_provenance(
    profile: &ThicknessProfile,
    friction: &WetFrictionTable,
    compression: &WetCompressionTable,
    wetness: &WetnessSession,
) -> WetnessProvenance {
    let dry_profile = match profile.source {
        Source::Measured => WetnessProvenance::Measured,
        Source::Nominal | Source::Legacy | Source::Unknown => WetnessProvenance::Synthetic,
    };
    dry_profile
        .conservative_with(friction.provenance)
        .conservative_with(compression.provenance)
        .conservative_with(wetness.initial_state().provenance)
}
