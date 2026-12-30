//! Standalone, energy-conserving CPU optical reference for wet/dry textiles.
//!
//! Consumes [`reachin_core::wetness::WetnessSample`] and evaluates decoupled
//! energy partitions across four orthogonal channels:
//! - internal yarn body Beer absorption (`body_absorption`),
//! - first-surface liquid film Fresnel reflection (`surface_film`),
//! - open-pore liquid film attenuation (`pore_liquid`), and
//! - fuzz/hair clumping reflection reduction and roughness shift (`fuzz_clumping`).
//!
//! Every output component is finite and non-negative, and each RGB channel sums
//! to `1.0` within tight floating-point tolerance (`<= 1e-12` in `f64`).

use reachin_core::wetness::{WetnessProvenance, WetnessSample};

/// Dry baseline optical properties for a textile coupon.
///
/// Geometric yarn [`coverage`](Self::coverage) is strictly independent of any
/// surface liquid film coverage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DryCouponOptics {
    /// Geometric yarn coverage in `[0.0, 1.0]`. Open pore fraction is `1.0 - coverage`.
    pub coverage: f64,
    /// Normal-incidence Beer transmittance in `[0.0, 1.0]`, conditional on hitting yarn.
    pub beer_normal_rgb: [f64; 3],
    /// Effective yarn dielectric index of refraction (`>= 1.0`).
    pub yarn_ior: f64,
    /// Dry surface roughness in `[0.0, 1.0]`.
    pub roughness: f64,
    /// Fraction of yarn-covered area occupied by dry fuzz/hair in `[0.0, 1.0]`.
    pub fuzz_fraction: f64,
    /// Dry fuzz reflectance per RGB channel in `[0.0, 1.0]`.
    pub fuzz_reflectance_rgb: [f64; 3],
    /// Provenance of the dry optical parameters, not of predicted radiance.
    pub provenance: WetnessProvenance,
}

impl DryCouponOptics {
    /// Synthetic sheer 20-denier silk/nylon-like hosiery coupon.
    pub fn thin_silk_20d() -> Self {
        Self {
            coverage: 0.35,
            beer_normal_rgb: [0.58, 0.54, 0.50],
            yarn_ior: 1.52,
            roughness: 0.28,
            fuzz_fraction: 0.06,
            fuzz_reflectance_rgb: [0.18, 0.17, 0.16],
            provenance: WetnessProvenance::Synthetic,
        }
    }

    /// Synthetic plain-weave cotton coupon.
    pub fn plain_cotton() -> Self {
        Self {
            coverage: 0.85,
            beer_normal_rgb: [0.18, 0.16, 0.15],
            yarn_ior: 1.48,
            roughness: 0.65,
            fuzz_fraction: 0.22,
            fuzz_reflectance_rgb: [0.32, 0.30, 0.28],
            provenance: WetnessProvenance::Synthetic,
        }
    }

    /// Synthetic high-coverage terry sole coupon with prominent dry fuzz.
    pub fn terry_sole() -> Self {
        Self {
            coverage: 0.96,
            beer_normal_rgb: [0.04, 0.035, 0.03],
            yarn_ior: 1.46,
            roughness: 0.82,
            fuzz_fraction: 0.40,
            fuzz_reflectance_rgb: [0.38, 0.36, 0.33],
            provenance: WetnessProvenance::Synthetic,
        }
    }

    /// Validates all coupon bounds and finiteness invariants.
    pub fn validate(&self) -> Result<(), String> {
        validate_unit_interval("dry.coverage", self.coverage)?;
        validate_rgb_unit("dry.beer_normal_rgb", self.beer_normal_rgb)?;
        if !self.yarn_ior.is_finite() || self.yarn_ior < 1.0 {
            return Err(format!(
                "dry.yarn_ior must be finite and >= 1.0, got {}",
                self.yarn_ior
            ));
        }
        validate_unit_interval("dry.roughness", self.roughness)?;
        validate_unit_interval("dry.fuzz_fraction", self.fuzz_fraction)?;
        validate_rgb_unit("dry.fuzz_reflectance_rgb", self.fuzz_reflectance_rgb)?;
        Ok(())
    }
}

/// Enable flags for the four decoupled wet optical channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WetOpticsChannels {
    /// Modulate internal yarn Beer extinction using internal wetness `w`.
    pub body_absorption: bool,
    /// Add first-surface liquid film Fresnel reflection over yarn body and attenuate yarn paths.
    pub surface_film: bool,
    /// Attenuate open-pore rays passing through liquid film.
    pub pore_liquid: bool,
    /// Reduce dry fuzz scattering and shift effective roughness when wet.
    pub fuzz_clumping: bool,
}

impl WetOpticsChannels {
    /// Enables all four wet optical channels.
    pub const fn all() -> Self {
        Self {
            body_absorption: true,
            surface_film: true,
            pore_liquid: true,
            fuzz_clumping: true,
        }
    }

    /// Disables all four wet optical channels (strict dry A/B/A baseline).
    pub const fn none() -> Self {
        Self {
            body_absorption: false,
            surface_film: false,
            pore_liquid: false,
            fuzz_clumping: false,
        }
    }
}

/// Optical response parameters controlling how wetness modifies the dry coupon.
#[derive(Clone, Debug, PartialEq)]
pub struct WetOpticsResponseTable {
    /// Non-negative gain multiplying internal wetness `w` in the yarn Beer exponent.
    pub body_absorption_gain_rgb: [f64; 3],
    /// Index of refraction of the liquid surface film (`>= 1.0`).
    pub film_ior: f64,
    /// Single-pass RGB transmittance in `(0.0, 1.0]` through the yarn surface film.
    pub film_transmission_rgb: [f64; 3],
    /// Single-pass RGB transmittance in `(0.0, 1.0]` through liquid spanning an open pore.
    pub pore_liquid_transmission_rgb: [f64; 3],
    /// Fractional reduction in dry fuzz scattering in `[0.0, 1.0]` at full wetness.
    pub fuzz_clump_reduction: f64,
    /// Optional explicit scale converting `moisture_ratio_kg_per_kg` to internal wetness `w`.
    /// Never inferred silently when `None`.
    pub use_measured_moisture_scale: Option<f64>,
    /// Provenance tag of this response table.
    pub provenance: WetnessProvenance,
    /// Human-readable description of the table's provenance.
    pub provenance_note: String,
}

impl WetOpticsResponseTable {
    /// Built-in synthetic water-film response table (v1).
    pub fn synthetic_v1() -> Self {
        Self {
            body_absorption_gain_rgb: [1.35, 1.45, 1.60],
            film_ior: 1.333,
            film_transmission_rgb: [0.97, 0.98, 0.99],
            pore_liquid_transmission_rgb: [0.92, 0.94, 0.96],
            fuzz_clump_reduction: 0.70,
            use_measured_moisture_scale: None,
            provenance: WetnessProvenance::Synthetic,
            provenance_note: "synthetic v1 unmeasured water-film response table".to_string(),
        }
    }

    /// Validates all response table invariants.
    pub fn validate(&self) -> Result<(), String> {
        for (idx, val) in self.body_absorption_gain_rgb.into_iter().enumerate() {
            if !val.is_finite() || val < 0.0 {
                return Err(format!(
                    "table.body_absorption_gain_rgb[{idx}] must be finite and >= 0.0, got {val}"
                ));
            }
        }
        if !self.film_ior.is_finite() || self.film_ior < 1.0 {
            return Err(format!(
                "table.film_ior must be finite and >= 1.0, got {}",
                self.film_ior
            ));
        }
        validate_rgb_open_unit("table.film_transmission_rgb", self.film_transmission_rgb)?;
        validate_rgb_open_unit(
            "table.pore_liquid_transmission_rgb",
            self.pore_liquid_transmission_rgb,
        )?;
        validate_unit_interval("table.fuzz_clump_reduction", self.fuzz_clump_reduction)?;
        if let Some(scale) = self.use_measured_moisture_scale
            && (!scale.is_finite() || scale < 0.0)
        {
            return Err(format!(
                "table.use_measured_moisture_scale must be finite and >= 0.0, got {scale}"
            ));
        }
        Ok(())
    }
}

/// Capability indicator for whether the evaluated regime is supported by this model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapabilityStatus {
    /// Input state is within the modeled physical/synthetic regime.
    Supported,
    /// Input state falls outside the modeled regime.
    Unsupported {
        /// Human-readable reason explaining the limitation.
        reason: String,
    },
}

/// Energy-conserving per-channel RGB partition summing to `1.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WetOpticalBudget {
    /// Open-pore transmission without liquid film.
    pub hole_direct: [f64; 3],
    /// Open-pore transmission through liquid film (Fresnel + pore liquid attenuation).
    pub hole_through_film: [f64; 3],
    /// Transmitted energy passing through the yarn body (and optional surface film).
    pub yarn_through: [f64; 3],
    /// First-surface liquid film Fresnel reflection over the yarn body.
    pub surface_film_reflected: [f64; 3],
    /// Yarn interface/body reflection (attenuated by overlying film when present).
    pub yarn_reflected: [f64; 3],
    /// Remaining dry fuzz/hair reflection after clumping.
    pub fuzz_reflected: [f64; 3],
    /// Absorbed energy plus untracked higher-order inter-interface paths.
    pub residual: [f64; 3],
}

impl WetOpticalBudget {
    /// Sum of all energy partition components for channel `c` (`0..3`).
    pub fn channel_sum(&self, c: usize) -> f64 {
        self.hole_direct[c]
            + self.hole_through_film[c]
            + self.yarn_through[c]
            + self.surface_film_reflected[c]
            + self.yarn_reflected[c]
            + self.fuzz_reflected[c]
            + self.residual[c]
    }

    /// Total transmitted energy per RGB channel.
    pub fn total_transmission(&self) -> [f64; 3] {
        [
            self.hole_direct[0] + self.hole_through_film[0] + self.yarn_through[0],
            self.hole_direct[1] + self.hole_through_film[1] + self.yarn_through[1],
            self.hole_direct[2] + self.hole_through_film[2] + self.yarn_through[2],
        ]
    }

    /// Total reflected energy per RGB channel.
    pub fn total_reflection(&self) -> [f64; 3] {
        [
            self.surface_film_reflected[0] + self.yarn_reflected[0] + self.fuzz_reflected[0],
            self.surface_film_reflected[1] + self.yarn_reflected[1] + self.fuzz_reflected[1],
            self.surface_film_reflected[2] + self.yarn_reflected[2] + self.fuzz_reflected[2],
        ]
    }
}

/// Result of evaluating the wet/dry decoupled CPU optical reference.
#[derive(Clone, Debug, PartialEq)]
pub struct WetOpticalResponse {
    /// Energy-conserving RGB budget.
    pub budget: WetOpticalBudget,
    /// Effective surface roughness after optional fuzz clumping.
    pub effective_roughness: f64,
    /// Optional unit-illumination radiance observed over `backing_rgb`.
    pub backing_radiance_rgb: Option<[f64; 3]>,
    /// Conservative provenance of dry parameters, wet sample, and response table.
    /// Predicted energy and radiance are numerical model outputs, not measurements.
    pub provenance: WetnessProvenance,
    /// Capability status for the evaluated state.
    pub capability: CapabilityStatus,
}

/// Evaluates the decoupled wet/dry optical reference at viewing cosine `ndotv`.
///
/// Guarantees:
/// - Numeric dry A/B/A parity within this reference when `wetness.is_dry()` or `channels == WetOpticsChannels::none()`.
/// - Internal wetness `w` is never fabricated from `moisture_ratio_kg_per_kg` without an
///   explicit `table.use_measured_moisture_scale`.
/// - All budget terms are finite, non-negative, and sum to `1.0` per channel.
pub fn evaluate_wet_optics(
    dry: &DryCouponOptics,
    wetness: &WetnessSample,
    table: &WetOpticsResponseTable,
    channels: WetOpticsChannels,
    ndotv: f64,
    backing_rgb: Option<[f64; 3]>,
) -> Result<WetOpticalResponse, String> {
    dry.validate()?;
    wetness.validate()?;
    table.validate()?;

    if !ndotv.is_finite() || ndotv <= 0.0 || ndotv > 1.0 {
        return Err(format!("ndotv must be finite and in (0.0, 1.0], got {ndotv}"));
    }
    if let Some(bg) = backing_rgb {
        validate_rgb_unit("backing_rgb", bg)?;
    }

    let internal_w = if let Some(a) = wetness.artistic_wetness {
        a
    } else if let (Some(m), Some(s)) = (
        wetness.moisture_ratio_kg_per_kg,
        table.use_measured_moisture_scale,
    ) {
        (m * s).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let is_dry_eval = wetness.is_dry() || channels == WetOpticsChannels::none();
    let active_body_w = if !is_dry_eval && channels.body_absorption {
        internal_w
    } else {
        0.0
    };
    let active_film_cov = if !is_dry_eval && channels.surface_film {
        wetness.film.coverage
    } else {
        0.0
    };
    let active_pore_cov = if !is_dry_eval && channels.pore_liquid {
        wetness.film.coverage
    } else {
        0.0
    };
    let active_fuzz_w = if !is_dry_eval && channels.fuzz_clumping {
        internal_w
    } else {
        0.0
    };

    let c = dry.coverage;
    let hole = 1.0 - c;
    let c_fuzz = c * dry.fuzz_fraction;
    let c_body = c * (1.0 - dry.fuzz_fraction);

    // Air -> film and air -> yarn unpolarized dielectric Fresnel.
    let (f_film, mu_f) = dielectric_fresnel(ndotv, 1.0, table.film_ior);
    let (f_yarn_air, mu_ty_air) = dielectric_fresnel(ndotv, 1.0, dry.yarn_ior);
    // Film -> yarn interface for the film-covered yarn body partition.
    let (f_yarn_film, mu_ty_film) = dielectric_fresnel(mu_f, table.film_ior, dry.yarn_ior);

    let clump_factor = (1.0 - active_fuzz_w * table.fuzz_clump_reduction).clamp(0.0, 1.0);
    let effective_roughness =
        (dry.roughness * (1.0 - active_fuzz_w * table.fuzz_clump_reduction * 0.5)).clamp(0.0, 1.0);

    let mut hole_direct = [0.0; 3];
    let mut hole_through_film = [0.0; 3];
    let mut yarn_through = [0.0; 3];
    let mut surface_film_reflected = [0.0; 3];
    let mut yarn_reflected = [0.0; 3];
    let mut fuzz_reflected = [0.0; 3];
    let mut residual = [0.0; 3];

    for ch in 0..3 {
        // 1. Open pore partition (independent of film coverage on yarn body).
        if active_pore_cov > 0.0 {
            let t_pore = table.pore_liquid_transmission_rgb[ch].powf(1.0 / mu_f);
            let t_hole_film = (1.0 - f_film).powi(2) * t_pore;
            hole_direct[ch] = hole * (1.0 - active_pore_cov);
            hole_through_film[ch] = hole * active_pore_cov * t_hole_film;
        } else {
            hole_direct[ch] = hole;
            hole_through_film[ch] = 0.0;
        }

        // 2. Yarn body partition: bare fraction + optional film-covered fraction.
        let beer_0 = dry.beer_normal_rgb[ch];
        let abs_scale = 1.0 + active_body_w * table.body_absorption_gain_rgb[ch];

        let beer_air = beer_0.powf(abs_scale / mu_ty_air);
        let t_yarn_bare = (1.0 - f_yarn_air).powi(2) * beer_air;
        let r_yarn_bare = f_yarn_air * (1.0 + (1.0 - f_yarn_air).powi(2) * beer_air * beer_air);

        let bare_area = c_body * (1.0 - active_film_cov);
        let film_area = c_body * active_film_cov;

        if film_area > 0.0 {
            let t_film = table.film_transmission_rgb[ch].powf(1.0 / mu_f);
            let beer_film = beer_0.powf(abs_scale / mu_ty_film);
            let t_yarn_under = (1.0 - f_yarn_film).powi(2) * beer_film;
            let r_yarn_under =
                f_yarn_film * (1.0 + (1.0 - f_yarn_film).powi(2) * beer_film * beer_film);

            surface_film_reflected[ch] = film_area * f_film;
            yarn_through[ch] =
                bare_area * t_yarn_bare + film_area * (1.0 - f_film) * t_film * t_yarn_under;
            yarn_reflected[ch] = bare_area * r_yarn_bare
                + film_area * (1.0 - f_film).powi(2) * t_film * t_film * r_yarn_under;
        } else {
            surface_film_reflected[ch] = 0.0;
            yarn_through[ch] = bare_area * t_yarn_bare;
            yarn_reflected[ch] = bare_area * r_yarn_bare;
        }

        // 3. Fuzz/hair reflection partition.
        fuzz_reflected[ch] = c_fuzz * dry.fuzz_reflectance_rgb[ch] * clump_factor;

        // 4. Residual holds absorption plus untracked higher-order inter-interface paths.
        let used = hole_direct[ch]
            + hole_through_film[ch]
            + yarn_through[ch]
            + surface_film_reflected[ch]
            + yarn_reflected[ch]
            + fuzz_reflected[ch];
        residual[ch] = (1.0 - used).max(0.0);
    }

    let budget = WetOpticalBudget {
        hole_direct,
        hole_through_film,
        yarn_through,
        surface_film_reflected,
        yarn_reflected,
        fuzz_reflected,
        residual,
    };

    let backing_radiance_rgb = backing_rgb.map(|bg| {
        let t = budget.total_transmission();
        let r = budget.total_reflection();
        [
            t[0] * bg[0] + r[0],
            t[1] * bg[1] + r[1],
            t[2] * bg[2] + r[2],
        ]
    });

    Ok(WetOpticalResponse {
        budget,
        effective_roughness,
        backing_radiance_rgb,
        provenance: dry
            .provenance
            .conservative_with(wetness.provenance)
            .conservative_with(table.provenance),
        capability: CapabilityStatus::Supported,
    })
}

/// Unpolarized dielectric Fresnel reflectance and refracted cosine `mu_t`.
///
/// Returns `(1.0, 1e-12)` on total internal reflection (`sin^2(theta_t) >= 1.0`).
fn dielectric_fresnel(mu: f64, n1: f64, n2: f64) -> (f64, f64) {
    let eta = n2 / n1;
    if (eta - 1.0).abs() <= 1e-15 {
        return (0.0, mu.max(1e-12));
    }
    let sin2_t = (1.0 - mu * mu) / (eta * eta);
    if sin2_t >= 1.0 {
        return (1.0, 1e-12);
    }
    let mu_t = (1.0 - sin2_t).max(1e-12).sqrt();
    let rs = (mu - eta * mu_t) / (mu + eta * mu_t).max(1e-12);
    let rp = (eta * mu - mu_t) / (eta * mu + mu_t).max(1e-12);
    let f = (0.5 * (rs * rs + rp * rp)).clamp(0.0, 1.0);
    (f, mu_t)
}

fn validate_unit_interval(name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!(
            "{name} must be finite and in [0.0, 1.0], got {value}"
        ));
    }
    Ok(())
}

fn validate_rgb_unit(name: &str, rgb: [f64; 3]) -> Result<(), String> {
    for (idx, val) in rgb.into_iter().enumerate() {
        validate_unit_interval(&format!("{name}[{idx}]"), val)?;
    }
    Ok(())
}

fn validate_rgb_open_unit(name: &str, rgb: [f64; 3]) -> Result<(), String> {
    for (idx, val) in rgb.into_iter().enumerate() {
        if !val.is_finite() || val <= 0.0 || val > 1.0 {
            return Err(format!(
                "{name}[{idx}] must be finite and in (0.0, 1.0], got {val}"
            ));
        }
    }
    Ok(())
}
