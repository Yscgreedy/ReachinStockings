//! Material-only CPU references. V1 opacity and the WGSL filament probe
//! are alternative models. Their transmissions must never be multiplied.

pub mod bundle;
pub mod craft_response;
pub mod local_stitch;
pub mod layers;
pub mod ordered_wear;
pub mod wetness;

/// Evaluate a linear Optics V1 footprint (filtered or unpacked RGB8).
/// Missing/invalid V1 data uses the static alpha even at grazing incidence.
/// A non-finite fallback alpha is treated as opaque.
/// The footprint already includes deformation. No stretch input is needed.
pub fn opacity_v1(rgb: Option<[f32; 3]>, alpha: f32, ndotv: f32, beta: f32) -> f32 {
    let fallback = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let Some([coverage, covered_t, fixed]) = rgb else {
        return fallback;
    };
    if ![coverage, covered_t, fixed]
        .into_iter()
        .all(|v| (0.0..=1.0).contains(&v))
        || covered_t > coverage
        // Dynamic and static coverage are disjoint in the source texels.
        || coverage + fixed > 1.0 + 4.0 * f32::EPSILON
        || !ndotv.is_finite()
        || !beta.is_finite()
        || beta < 0.0
    {
        return fallback;
    }
    if coverage == 0.0 {
        return fixed;
    }
    let path = ndotv.abs().clamp(0.09, 1.0).powf(-beta);
    let t0 = (covered_t / coverage.max(1e-6)).clamp(0.0, 1.0);
    (fixed + coverage * (1.0 - t0.powf(path))).clamp(0.0, 1.0)
}

/// Synthetic single-filament probe input, after stretch and footprint filtering.
#[derive(Clone, Copy, Debug)]
pub struct Filament {
    pub coverage: f32,
    /// Beer factor before interface Fresnel, conditional on hitting yarn.
    pub beer_normal: f32,
    pub ior: f32,
    pub roughness: f32,
    /// Standard deviation in the longitudinal direction cosine.
    pub spread: f32,
    /// Signed azimuth from tangent to bitangent, radians. Missing means
    /// that the host must fall back to its isotropic reflection model.
    pub axis_rad: Option<f32>,
}

/// Directional energy fractions sum to one before lobe truncation.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub hole: f32,
    pub yarn: f32,
    pub reflected: f32,
    /// All unreturned energy including ignored higher-order paths.
    pub residual: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Response {
    pub view: Budget,
    /// Unit illumination, incident Fresnel times the filament lobe, including
    /// N.L. Not a fraction, and not to be added to the view energy budget.
    pub directional: Option<f32>,
}

impl Filament {
    /// Estimate a probe from a plain, unfiltered V1 texel. A static override
    /// carries no physical partition. Its only defined response is opacity_v1.
    pub fn from_v1(
        rgb: [u8; 3],
        ior: f32,
        roughness: f32,
        spread: f32,
        axis_rad: Option<f32>,
    ) -> Option<Self> {
        let [r, g, b] = rgb;
        if b != 0 || g > r {
            return None;
        }
        Some(Self {
            coverage: f32::from(r) / 255.0,
            beer_normal: if r == 0 {
                1.0
            } else {
                f32::from(g) / f32::from(r)
            },
            ior,
            roughness,
            spread,
            axis_rad,
        })
    }

    // stocking.wgsl::filament_budget, writing exp(-tau / mu_t) as
    // beer_normal^(1 / mu_t) to keep opaque texels finite without log(0).
    fn budget(self, mu: f32) -> Budget {
        let c = self.coverage;
        let eta = self.ior;
        let mu_t = (1.0 - (1.0 - mu * mu) / (eta * eta)).max(1e-6).sqrt();
        let rs = (mu - eta * mu_t) / (mu + eta * mu_t).max(1e-6);
        let rp = (eta * mu - mu_t) / (eta * mu + mu_t).max(1e-6);
        let f = if eta == 1.0 {
            0.0
        } else {
            0.5 * (rs * rs + rp * rp)
        };
        let beer = self.beer_normal.powf(mu_t.recip());
        let yarn = c * (1.0 - f).powi(2) * beer;
        let reflected = c * f * (1.0 + (1.0 - f).powi(2) * beer * beer);
        Budget {
            hole: 1.0 - c,
            yarn,
            reflected,
            residual: (c - yarn - reflected).max(0.0),
        }
    }

    /// Sample front-facing unit rays expressed in the local T, B, N frame.
    /// Returns an error for unsupported inputs rather than silently inventing
    /// an orientation or returning a non-finite response.
    pub fn sample(self, view: [f32; 3], light: [f32; 3]) -> Result<Response, &'static str> {
        if ![self.coverage, self.beer_normal, self.roughness]
            .into_iter()
            .all(|x| (0.0..=1.0).contains(&x))
            || !self.ior.is_finite()
            || self.ior < 1.0
            || !self.spread.is_finite()
            || self.spread < 0.0
            || self.axis_rad.is_some_and(|a| !a.is_finite())
        {
            return Err("invalid filament parameters");
        }
        for [x, y, z] in [view, light] {
            if !(0.0..=1.0).contains(&z)
                || !x.is_finite()
                || !y.is_finite()
                || (x * x + y * y + z * z - 1.0).abs() > 1e-5
            {
                return Err("expected front-facing unit rays");
            }
        }
        let [vx, vy, vz] = view;
        let [lx, ly, lz] = light;
        let directional = self.axis_rad.map(|axis| {
            if vz == 0.0 || lz == 0.0 {
                return 0.0;
            }
            // stocking.wgsl::filament_lobe in the local frame, R = (-Lx,-Ly,Lz).
            let (ay, ax) = axis.sin_cos();
            let sr = -ax * lx - ay * ly;
            let sv = ax * vx + ay * vy;
            let az = (vz * lz - vx * lx - vy * ly - sv * sr)
                / ((1.0 - sv * sv) * (1.0 - sr * sr)).max(1e-7).sqrt();
            let azimuth =
                (0.5 + 0.5 * az).clamp(0.0, 1.0).powi(4) * 64.0 / (35.0 * std::f32::consts::PI);
            let sigma = (0.025 + 0.45 * self.roughness.powi(2)).hypot(self.spread);
            self.budget(lz).reflected * lz * azimuth * 0.398_942_3 / sigma
                * (-0.5 * ((sv - sr) / sigma).powi(2)).exp()
        });
        Ok(Response {
            view: self.budget(vz),
            directional,
        })
    }
}
