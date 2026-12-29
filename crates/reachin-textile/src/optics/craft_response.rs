//! Opt-in CPU response for a checked local stitch swatch. Colour, yarn
//! optics, projected support, and the nominal material ledger stay separate.
use super::{Filament, opacity_v1};
use reachin_core::{
    fabric::Role,
    knit_structure::local::LocalSwatch,
    mass_ledger::LedgerReceipt,
    product::{Asset, AssetRef},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialOptics {
    /// Conditional normal transmission for the V1 opacity model.
    pub v1_normal_t: f32,
    /// Conditional Beer factor BEFORE Fresnel, for the alternative filament probe.
    pub filament_beer_normal: f32,
    pub ior: f32,
    pub roughness: f32,
    pub longitudinal_spread: f32,
}

impl MaterialOptics {
    fn valid(self) -> bool {
        [self.v1_normal_t, self.filament_beer_normal, self.roughness]
            .into_iter()
            .all(|v| (0.0..=1.0).contains(&v))
            && self.ior.is_finite()
            && self.ior >= 1.0
            && self.longitudinal_spread.is_finite()
            && self.longitudinal_spread >= 0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CraftResponseError {
    InvalidSwatch,
    MissingMaterial(AssetRef),
    DuplicateMaterial(AssetRef),
    UnreferencedMaterial(AssetRef),
    InvalidMaterial(AssetRef),
    FixedCoverageLength,
    InvalidSupport {
        pixel: usize,
    },
    /// A positive support category would have a mean below the smallest f64.
    UnrepresentableSupportMean,
    InvalidAngle,
    InvalidV1Response,
    UnknownStaticPartition,
    UnrepresentableFilamentCoverage,
    InvalidFilamentResponse,
    /// Packing cannot reproduce the source opacity within one RGB8 LSB
    /// at this angle. The valid packed channels are not a parity receipt.
    QuantizationLoss,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverageBudget {
    geometric: f64,
    dynamic: f64,
    equivalent_aperture: f64,
    fixed: f64,
    hole: f64,
}

impl CoverageBudget {
    pub fn geometric(self) -> f64 {
        self.geometric
    }
    pub fn equivalent_aperture(self) -> f64 {
        self.equivalent_aperture
    }
    pub fn dynamic(self) -> f64 {
        self.dynamic
    }
    /// Explicit static opacity support, placed in the effective open fraction
    /// by the caller. This is a scalar disjoint-area assertion, not geometry.
    pub fn fixed(self) -> f64 {
        self.fixed
    }
    pub fn hole(self) -> f64 {
        self.hole
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VisibleYarn {
    pub key: AssetRef,
    pub role: Role,
    pub axis_rad: f64,
    /// Composited linear tint, not an absorption or density parameter.
    pub linear_rgb: [f64; 3],
    pub optics: MaterialOptics,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftFootprint {
    budget: CoverageBudget,
    visible: Option<VisibleYarn>,
}

impl CraftFootprint {
    pub fn budget(&self) -> CoverageBudget {
        self.budget
    }
    /// A geometrically visible yarn may remain here with zero effective
    /// support (e.g. a full equivalent eyelet). It then emits no yarn response.
    pub fn visible(&self) -> Option<&VisibleYarn> {
        self.visible.as_ref()
    }
    pub fn v1(&self) -> V1Footprint {
        V1Footprint {
            coverage: self.budget.dynamic,
            conditional_t: self
                .visible
                .as_ref()
                .map_or(1.0, |y| f64::from(y.optics.v1_normal_t)),
            fixed: self.budget.fixed,
        }
    }

    /// The alternative filament model, never composed with V1. A static
    /// opacity has no known transmission/reflection/residual partition.
    pub fn sample_filament(
        &self,
        view: [f32; 3],
        light: [f32; 3],
    ) -> Result<FilamentSample, CraftResponseError> {
        if self.budget.fixed > 0.0 {
            return Err(CraftResponseError::UnknownStaticPartition);
        }
        let coverage = self.budget.dynamic as f32;
        let probe_hole = 1.0_f32 - coverage;
        // Preserve the source's open/partial/closed category, including the
        // subtraction performed inside the existing f32 Filament budget.
        if (self.budget.dynamic > 0.0 && probe_hole == 1.0)
            || (self.budget.dynamic < 1.0 && probe_hole == 0.0)
        {
            return Err(CraftResponseError::UnrepresentableFilamentCoverage);
        }
        let probe = if let Some(y) = self.visible.as_ref().filter(|_| coverage > 0.0) {
            Filament {
                coverage,
                beer_normal: y.optics.filament_beer_normal,
                ior: y.optics.ior,
                roughness: y.optics.roughness,
                spread: y.optics.longitudinal_spread,
                axis_rad: Some(y.axis_rad as f32),
            }
        } else {
            Filament {
                coverage: 0.0,
                beer_normal: 1.0,
                ior: 1.0,
                roughness: 0.0,
                spread: 0.0,
                axis_rad: None,
            }
        };
        let response = probe
            .sample(view, light)
            .map_err(|_| CraftResponseError::InvalidAngle)?;
        let budget = response.view;
        let directional = if coverage == 0.0 {
            0.0
        } else {
            response
                .directional
                .ok_or(CraftResponseError::InvalidFilamentResponse)?
        };
        let fractions = [budget.hole, budget.yarn, budget.reflected, budget.residual];
        if fractions.iter().any(|v| !(0.0..=1.0).contains(v))
            || (fractions.iter().sum::<f32>() - 1.0).abs() > 2e-6
            || !directional.is_finite()
            || directional < 0.0
        {
            return Err(CraftResponseError::InvalidFilamentResponse);
        }
        Ok(FilamentSample {
            hole: f64::from(budget.hole),
            yarn: f64::from(budget.yarn),
            reflected: f64::from(budget.reflected),
            residual: f64::from(budget.residual),
            directional: f64::from(directional),
        })
    }
}

/// The V1 footprint stores the original conditional T rather than recomputing
/// it from two small rounded channel values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct V1Footprint {
    coverage: f64,
    conditional_t: f64,
    fixed: f64,
}

impl V1Footprint {
    pub fn linear_channels(self) -> [f64; 3] {
        [
            self.coverage,
            self.coverage * self.conditional_t,
            self.fixed,
        ]
    }

    /// Quantize jointly. Occupied support and normal opacity are rounded once,
    /// then their conserved difference is covered T. This guarantees G<=R,
    /// R+B<=255, fixed and normal-alpha error <=0.5 LSB, and R/G <=1 LSB.
    pub fn packed(self) -> PackedV1 {
        let round = |v: f64| (v * 255.0).round() as u16;
        let occupied = round(self.coverage + self.fixed);
        let alpha = round(self.coverage * (1.0 - self.conditional_t) + self.fixed);
        let fixed = round(self.fixed);
        PackedV1 {
            rgb: [
                (occupied - fixed) as u8,
                (occupied - alpha) as u8,
                fixed as u8,
            ],
            normal_alpha: alpha as u8,
        }
    }

    pub fn opacity(self, ndotv: f32, beta: f32) -> Result<f64, CraftResponseError> {
        if !ndotv.is_finite() || !beta.is_finite() || beta < 0.0 {
            return Err(CraftResponseError::InvalidAngle);
        }
        let path = f64::from(ndotv.abs().clamp(0.09, 1.0)).powf(-f64::from(beta));
        let opacity = self.fixed + self.coverage * (1.0 - self.conditional_t.powf(path));
        if !opacity.is_finite() {
            return Err(CraftResponseError::InvalidV1Response);
        }
        Ok(opacity)
    }

    /// Check the actual existing V1 evaluator against the original source
    /// conditional model; nonlinear grazing error can exceed one byte step.
    /// Never substitute the static fallback for a known but lossy footprint.
    pub fn checked_packed_opacity(self, ndotv: f32, beta: f32) -> Result<f32, CraftResponseError> {
        let source = self.opacity(ndotv, beta)?;
        let packed = self.packed();
        let actual = opacity_v1(
            Some(packed.rgb.map(|x| f32::from(x) / 255.0)),
            f32::from(packed.normal_alpha) / 255.0,
            ndotv,
            beta,
        );
        if !actual.is_finite() {
            return Err(CraftResponseError::InvalidV1Response);
        }
        if (f64::from(actual) - source).abs() > 1.0 / 255.0 {
            return Err(CraftResponseError::QuantizationLoss);
        }
        Ok(actual)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedV1 {
    pub rgb: [u8; 3],
    pub normal_alpha: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilamentSample {
    pub hole: f64,
    pub yarn: f64,
    pub reflected: f64,
    pub residual: f64,
    /// Single-light directional lobe; not part of the energy budget.
    pub directional: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeedCoverage {
    pub key: AssetRef,
    pub role: Role,
    /// Authored parameters for this slot, also retained when fully occluded.
    pub optics: MaterialOptics,
    /// Effective frontmost fraction of the full swatch, not total yarn mass.
    pub visible_fraction: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct AreaSum {
    value: f64,
    correction: f64,
}

impl AreaSum {
    fn add(&mut self, value: f64) {
        let adjusted = value - self.correction;
        let next = self.value + adjusted;
        self.correction = (next - self.value) - adjusted;
        self.value = next;
    }

    fn support_mean(self, count: usize) -> Result<f64, CraftResponseError> {
        // All support inputs are nonnegative. In the subnormal threshold
        // interval their compensated sum is an exact integer of minimum f64
        // steps, so checking before division also rejects values that would
        // round UP to the minimum despite being smaller than it.
        let minimum = f64::from_bits(1) * count as f64;
        if self.value > 0.0 && self.value < minimum {
            return Err(CraftResponseError::UnrepresentableSupportMean);
        }
        Ok(self.value / count as f64)
    }
}

#[derive(Debug)]
pub struct OpticalCraftResponse {
    side: usize,
    size_mm: [f64; 3],
    ledger: LedgerReceipt,
    feeds: Vec<FeedCoverage>,
    footprints: Vec<CraftFootprint>,
    budget: CoverageBudget,
    orientation: Option<[f64; 2]>,
    tint: Option<[f64; 3]>,
}

impl OpticalCraftResponse {
    /// Compile exactly one material entry per actual swatch slot (including
    /// a slot with only back/unused yarn). A fixed map is optional and must
    /// have one support value per source base-atlas texel. It can occupy only
    /// the effective uncovered fraction of that texel.
    pub fn compile(
        swatch: &LocalSwatch,
        materials: &[Asset<MaterialOptics>],
        fixed: Option<&[f64]>,
    ) -> Result<Self, CraftResponseError> {
        use CraftResponseError::*;
        let slots = swatch.slots();
        let geometry = swatch.geometry();
        let source = swatch.footprints();
        let n = source.len();
        let base = geometry.mips.first().ok_or(InvalidSwatch)?;
        if n == 0
            || base.coverage.len() != n
            || base.side.checked_mul(base.side) != Some(n)
            || !geometry
                .size_mm
                .into_iter()
                .all(|v| v.is_finite() && v > 0.0)
            || slots.is_empty()
            || slots.len() > 2
            || slots.len() != geometry.ledger.feeds.len()
        {
            return Err(InvalidSwatch);
        }
        if fixed.is_some_and(|f| f.len() != n) {
            return Err(FixedCoverageLength);
        }
        for (i, material) in materials.iter().enumerate() {
            if materials[..i].iter().any(|other| other.key == material.key) {
                return Err(DuplicateMaterial(material.key.clone()));
            }
            if !slots.iter().any(|slot| slot.key == material.key) {
                return Err(UnreferencedMaterial(material.key.clone()));
            }
            if !material.data.valid() {
                return Err(InvalidMaterial(material.key.clone()));
            }
        }
        let mut feeds = Vec::with_capacity(slots.len());
        for (slot, role) in slots.iter().zip([Role::Ground, Role::Plating]) {
            if geometry.ledger.feeds[feeds.len()].role != role {
                return Err(InvalidSwatch);
            }
            let material = materials
                .iter()
                .find(|material| material.key == slot.key)
                .ok_or_else(|| MissingMaterial(slot.key.clone()))?;
            feeds.push(FeedCoverage {
                key: slot.key.clone(),
                role,
                optics: material.data,
                visible_fraction: 0.0,
            });
        }

        let mut footprints = Vec::with_capacity(n);
        let mut sums = [AreaSum::default(); 5];
        let mut feed_sums = vec![AreaSum::default(); feeds.len()];
        let mut orientation = [AreaSum::default(); 2];
        let mut tint = [AreaSum::default(); 3];
        for (pixel, hit) in source.enumerate() {
            let geometric = f64::from(u8::from(hit.is_some()));
            if base.coverage[pixel] != geometric {
                return Err(InvalidSwatch);
            }
            let dynamic = hit.map_or(0.0, |f| f.coverage);
            let static_support = fixed.map_or(0.0, |f| f[pixel]);
            if !(0.0..=geometric).contains(&dynamic)
                || !(0.0..=1.0 - dynamic).contains(&static_support)
            {
                return Err(InvalidSupport { pixel });
            }
            let visible = if let Some(hit) = hit {
                let index = feeds
                    .iter()
                    .position(|f| f.role == hit.role)
                    .ok_or(InvalidSwatch)?;
                if !hit.axis_rad.is_finite()
                    || !(hit.axis_rad as f32).is_finite()
                    || !hit.linear_rgb.into_iter().all(|v| (0.0..=1.0).contains(&v))
                {
                    return Err(InvalidSwatch);
                }
                feed_sums[index].add(dynamic);
                let (sin, cos) = (2.0 * hit.axis_rad).sin_cos();
                orientation[0].add(dynamic * cos);
                orientation[1].add(dynamic * sin);
                for (sum, v) in tint.iter_mut().zip(hit.linear_rgb) {
                    sum.add(dynamic * v);
                }
                Some(VisibleYarn {
                    key: feeds[index].key.clone(),
                    role: hit.role,
                    linear_rgb: hit.linear_rgb,
                    axis_rad: hit.axis_rad,
                    optics: feeds[index].optics,
                })
            } else {
                None
            };
            let hole = (1.0 - dynamic) - static_support;
            let equivalent_aperture = geometric - dynamic;
            footprints.push(CraftFootprint {
                budget: CoverageBudget {
                    geometric,
                    dynamic,
                    equivalent_aperture,
                    fixed: static_support,
                    hole,
                },
                visible,
            });
            for (sum, v) in sums.iter_mut().zip([
                geometric,
                dynamic,
                equivalent_aperture,
                static_support,
                hole,
            ]) {
                sum.add(v);
            }
        }
        for (feed, sum) in feeds.iter_mut().zip(feed_sums) {
            feed.visible_fraction = sum.support_mean(n)?;
        }
        let [geometric, dynamic, aperture, fixed, hole] = sums.map(|v| v.support_mean(n));
        let (geometric, dynamic, equivalent_aperture, fixed, hole) =
            (geometric?, dynamic?, aperture?, fixed?, hole?);
        // Keep direct compensated means for both kinds of opening. Subtracting
        // independently rounded averages may erase a positive thin aperture.
        if dynamic > geometric
            || (geometric - (dynamic + equivalent_aperture)).abs() > 4.0 * f64::EPSILON
            || (dynamic + fixed + hole - 1.0).abs() > 4.0 * f64::EPSILON
        {
            return Err(InvalidSwatch);
        }
        Ok(Self {
            side: base.side,
            size_mm: geometry.size_mm,
            ledger: geometry.ledger.clone(),
            feeds,
            footprints,
            budget: CoverageBudget {
                geometric,
                dynamic,
                equivalent_aperture,
                fixed,
                hole,
            },
            orientation: (sums[1].value > 0.0)
                .then(|| orientation.map(|v| v.value / sums[1].value)),
            tint: (sums[1].value > 0.0).then(|| tint.map(|v| v.value / sums[1].value)),
        })
    }

    pub fn side(&self) -> usize {
        self.side
    }
    pub fn size_mm(&self) -> [f64; 3] {
        self.size_mm
    }
    pub fn ledger(&self) -> &LedgerReceipt {
        &self.ledger
    }
    pub fn feeds(&self) -> &[FeedCoverage] {
        &self.feeds
    }
    pub fn footprints(&self) -> &[CraftFootprint] {
        &self.footprints
    }
    pub fn budget(&self) -> CoverageBudget {
        self.budget
    }
    /// Axial [cos(2θ), sin(2θ)] average, weighted only by effective yarn.
    pub fn orientation(&self) -> Option<[f64; 2]> {
        self.orientation
    }
    pub fn mean_linear_tint(&self) -> Option<[f64; 3]> {
        self.tint
    }

    /// Average the per-texel alternative filament response, never a response
    /// of averaged materials. Unknown static support refuses the whole probe.
    pub fn sample_filament(
        &self,
        view: [f32; 3],
        light: [f32; 3],
    ) -> Result<FilamentSample, CraftResponseError> {
        let mut sums = [0.0; 5];
        for footprint in &self.footprints {
            let s = footprint.sample_filament(view, light)?;
            for (sum, value) in
                sums.iter_mut()
                    .zip([s.hole, s.yarn, s.reflected, s.residual, s.directional])
            {
                *sum += value;
            }
        }
        let [hole, yarn, reflected, residual, directional] =
            sums.map(|v| v / self.footprints.len() as f64);
        Ok(FilamentSample {
            hole,
            yarn,
            reflected,
            residual,
            directional,
        })
    }
}
