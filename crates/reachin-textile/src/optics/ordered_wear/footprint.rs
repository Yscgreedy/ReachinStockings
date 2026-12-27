//! Synthetic planar, common-ray footprint reference for two ordered wear pieces.
//! Optical coefficients are conditional on each *local* yarn hit. The caller
//! supplies independent periodic charts and deterministic binary mask/material
//! samplers; this does not infer a chart from a garment or a measured BSDF.
use super::{
    EnergyBudget, JointCoverage, MAX_ROUND_TRIPS, Piece, Provenance, Radiance, Rgb, StackResponse,
    YarnFace, closes, sample_single, sample_two, valid_radiance,
};

const CONDITION_GUARD: f64 = 1e-12;
// Limit the represented phase before reduction to preserve subcell precision.
const MAX_CYCLES: f64 = 67_108_864.0; // 2^26
pub const MIN_NORMAL_COSINE: f64 = 1e-3;
pub const MAX_FINE_SIDE: usize = 512;
const MAX_TRACE_WORK: usize = 8_388_608;
pub const REFINEMENT_TOLERANCE: f64 = 1e-3;

/// Parallel planes: the outside piece lies at z=0, inner at z=separation_m.
/// The pixel footprint is a parallelogram centered on the outside plane;
/// `axes_m` contains its two *full* edge vectors in plane coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanarFootprint {
    pub center_m: [f64; 2],
    pub axes_m: [[f64; 2]; 2],
    pub separation_m: f64,
    /// Direction into the layers; positive z. Need not be unit length.
    pub ray_direction: [f64; 3],
}

/// Independent material chart of a wear piece. The physical in-plane vector
/// from origin equals R(rotation) * strain * relaxed-material-vector. `strain`
/// is row-major and must preserve orientation; mirrors are explicit on the
/// material axes, before adding phase. Periods are relaxed metres per cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeriodicChart {
    pub origin_m: [f64; 2],
    pub period_m: [f64; 2],
    pub phase_cycles: [f64; 2],
    pub rotation_rad: f64,
    pub strain: [[f64; 2]; 2],
    pub mirror: [bool; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayMaterial {
    pub hole: bool,
    pub front: YarnFace,
    pub back: YarnFace,
}

pub struct Layer<'a> {
    pub id: &'a str,
    pub chart: PeriodicChart,
    pub provenance: Provenance,
    /// Caller-declared smallest relevant feature width in normalized cycles.
    /// We check the coarse grid against it; an opaque sampler cannot prove it.
    pub minimum_feature_cycles: f64,
    /// Coordinates are reduced independently in [0,1) on both axes.
    /// Sample must be deterministic, with binary geometric hole support.
    pub sample: &'a dyn Fn([f64; 2]) -> Result<RayMaterial, &'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UnknownReason {
    InvalidFootprint,
    InvalidLayerIdentity,
    InvalidChart {
        layer: usize,
    },
    UnresolvablePhase {
        layer: usize,
    },
    NearGrazing {
        normal_cosine: f64,
    },
    SamplingBudget,
    Underresolved {
        layer: usize,
        grid_step_cycles: f64,
        feature_cycles: f64,
    },
    Sample {
        layer: usize,
        reason: &'static str,
    },
    Optical(&'static str),
    NonFiniteMean,
    UnrepresentableEnergyMean,
    UnrepresentableRadianceMean,
    RefinementSupportChanged,
    Unconverged {
        coarse_side: usize,
        fine_side: usize,
        max_delta: f64,
    },
}

/// The accepted numerical mean is the finer grid, not a closed-form bound on
/// arbitrary samplers. A missing inner layer is a single-piece identity, not
/// an actual transparent second garment.
#[derive(Clone, Debug, PartialEq)]
pub struct FootprintMean {
    pub layer_ids: [Option<String>; 2],
    pub outer_hole: f64,
    pub inner_hole: Option<f64>,
    pub both_holes: f64,
    /// Report this approximation only for comparison, never use it to shade.
    pub independent_intersection: Option<f64>,
    pub covariance: Option<f64>,
    pub response: StackResponse,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefinedFootprint {
    pub mean: FootprintMean,
    pub coarse_side: usize,
    pub fine_side: usize,
    pub rays_evaluated: usize,
    /// Largest absolute change in coverage, covariance, RGB energy and
    /// available first-order radiance components. Unknown radiance stays None.
    pub max_delta: f64,
}

fn finite<const N: usize>(a: [f64; N]) -> bool {
    a.into_iter().all(f64::is_finite)
}

fn normalized_matrix(matrix: [[f64; 2]; 2]) -> Option<([[f64; 2]; 2], f64, f64)> {
    if !matrix.into_iter().all(finite) {
        return None;
    }
    let scale = matrix
        .into_iter()
        .flatten()
        .map(f64::abs)
        .fold(0., f64::max);
    if scale == 0. {
        return None;
    }
    let m = matrix.map(|r| r.map(|v| v / scale));
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    (det.abs() > CONDITION_GUARD).then_some((m, scale, det))
}

fn phase(v: f64) -> Option<f64> {
    let r = v.rem_euclid(1.);
    // A tiny negative address may round to 1 rather than remaining below
    // the seam. It is not the same represented address as exact zero.
    (0. ..1.).contains(&r).then_some(r)
}

fn midpoint(x: usize, y: usize, side: usize) -> [f64; 2] {
    [x, y].map(|i| (i as f64 + 0.5) / side as f64 - 0.5)
}

fn phase_representable(v: [f64; 2]) -> bool {
    v.into_iter()
        .all(|x| x.is_finite() && x.abs() <= MAX_CYCLES)
}

// Interval of real arithmetic on the exact represented inputs, carried
// through subtraction, parallax and the inverse chart *before* phase reduction.
// An ULP of a rounded, catastrophically cancelled final center is not a
// precision bound. Outward rounding encloses every finite basic operation.
#[derive(Clone, Copy, Debug)]
struct Bounded {
    value: f64,
    lo: f64,
    hi: f64,
}

impl Bounded {
    const fn exact(value: f64) -> Self {
        Self {
            value,
            lo: value,
            hi: value,
        }
    }

    fn enclosed(value: f64, lo: f64, hi: f64) -> Option<Self> {
        (finite([value, lo, hi]) && lo <= value && value <= hi).then_some(Self { value, lo, hi })
    }

    fn rounded(value: f64, lo: f64, hi: f64) -> Option<Self> {
        Self::enclosed(value, lo.next_down(), hi.next_up())
    }

    fn is_exact(self, v: f64) -> bool {
        self.lo == v && self.hi == v
    }

    fn neg(self) -> Self {
        Self {
            value: -self.value,
            lo: -self.hi,
            hi: -self.lo,
        }
    }

    fn add(self, rhs: Self) -> Option<Self> {
        if self.is_exact(0.) {
            return Some(rhs);
        }
        if rhs.is_exact(0.) {
            return Some(self);
        }
        // Exact equal represented world positions may cancel without losing
        // their local geometry. Do not penalize a common translated origin.
        if self.is_exact(self.value) && rhs.is_exact(-self.value) {
            return Some(Self::exact(0.));
        }
        Self::rounded(self.value + rhs.value, self.lo + rhs.lo, self.hi + rhs.hi)
    }

    fn sub(self, rhs: Self) -> Option<Self> {
        self.add(rhs.neg())
    }

    fn extremes(self, rhs: Self, op: impl Fn(f64, f64) -> f64) -> Option<Self> {
        let v = [
            op(self.lo, rhs.lo),
            op(self.lo, rhs.hi),
            op(self.hi, rhs.lo),
            op(self.hi, rhs.hi),
        ];
        if !finite(v) {
            return None;
        }
        Self::rounded(
            op(self.value, rhs.value),
            v.into_iter().fold(f64::INFINITY, f64::min),
            v.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    fn mul(self, rhs: Self) -> Option<Self> {
        if self.is_exact(0.) || rhs.is_exact(0.) {
            return Some(Self::exact(0.));
        }
        if self.is_exact(1.) {
            return Some(rhs);
        }
        if rhs.is_exact(1.) {
            return Some(self);
        }
        if self.is_exact(-1.) {
            return Some(rhs.neg());
        }
        if rhs.is_exact(-1.) {
            return Some(self.neg());
        }
        self.extremes(rhs, |a, b| a * b)
    }

    fn div(self, rhs: Self) -> Option<Self> {
        if rhs.lo <= 0. && rhs.hi >= 0. {
            return None;
        }
        if self.is_exact(0.) {
            return Some(Self::exact(0.));
        }
        if rhs.is_exact(1.) {
            return Some(self);
        }
        if rhs.is_exact(-1.) {
            return Some(self.neg());
        }
        if self.is_exact(self.value) && rhs.is_exact(self.value) {
            return Some(Self::exact(1.));
        }
        if self.is_exact(self.value) && rhs.is_exact(-self.value) {
            return Some(Self::exact(-1.));
        }
        self.extremes(rhs, |a, b| a / b)
    }

    fn radius(self) -> f64 {
        let error = (self.value - self.lo).max(self.hi - self.value);
        if error == 0. { 0. } else { error.next_up() }
    }
}

/// Enclose sin/cos of the represented angle independently of the platform
/// sin_cos implementation. The nominated coefficients remain the previous
/// reduced-angle sin_cos values; the interval also encloses a rounded Taylor
/// series on [-4,4], with a strict 1e-23 remainder bound for 22 terms.
fn bounded_rotation(angle: f64) -> Option<(Bounded, Bounded)> {
    if angle == 0. {
        return Some((Bounded::exact(0.), Bounded::exact(1.)));
    }
    let tau = std::f64::consts::TAU;
    let turns = (angle / tau).round(); // exact represented integer; any such k is valid
    let tau_bound = Bounded::enclosed(tau, tau.next_down(), tau.next_up())?;
    let x = Bounded::exact(angle).sub(Bounded::exact(turns).mul(tau_bound)?)?;
    if x.lo < -4. || x.hi > 4. {
        return None;
    }
    let x2 = x.mul(x)?;
    let mut st = x;
    let mut ct = Bounded::exact(1.);
    let mut ss = st;
    let mut cs = ct;
    for k in 1..=21 {
        st = st
            .mul(x2)?
            .div(Bounded::exact(-f64::from((2 * k) * (2 * k + 1))))?;
        ct = ct
            .mul(x2)?
            .div(Bounded::exact(-f64::from((2 * k - 1) * (2 * k))))?;
        ss = ss.add(st)?;
        cs = cs.add(ct)?;
    }
    // Taylor polynomials end at degree 43 (sin), 42 (cos); even on |x|<=4
    // the next-order Lagrange remainder is less than 1e-23 in both cases.
    let (sin, cos) = angle.rem_euclid(tau).sin_cos();
    let enclose = |value: f64, series: Bounded| {
        Bounded::enclosed(
            value,
            value.min((series.lo - 1e-23).next_down()),
            value.max((series.hi + 1e-23).next_up()),
        )
    };
    Some((enclose(sin, ss)?, enclose(cos, cs)?))
}

impl PlanarFootprint {
    fn shift(self) -> Result<[Bounded; 2], UnknownReason> {
        if !finite(self.center_m)
            || normalized_matrix(self.axes_m).is_none()
            || !self.separation_m.is_finite()
            || self.separation_m < 0.
            || !finite(self.ray_direction)
            || self.ray_direction[2] <= 0.
        {
            return Err(UnknownReason::InvalidFootprint);
        }
        let max = self
            .ray_direction
            .into_iter()
            .map(f64::abs)
            .fold(0., f64::max);
        let scaled = self.ray_direction.map(|v| v / max);
        let cos = scaled[2] / scaled.into_iter().map(|v| v * v).sum::<f64>().sqrt();
        if cos <= MIN_NORMAL_COSINE {
            return Err(UnknownReason::NearGrazing { normal_cosine: cos });
        }
        // The positive-normal guard bounds the raw ratio, so division need
        // not introduce a second normalized-rounding error. Track ratio and
        // product error in world units, including exact ratios +/-1 and zero.
        let shift = |i: usize| {
            Bounded::exact(self.ray_direction[i])
                .div(Bounded::exact(self.ray_direction[2]))?
                .mul(Bounded::exact(self.separation_m))
        };
        Ok([
            shift(0).ok_or(UnknownReason::InvalidFootprint)?,
            shift(1).ok_or(UnknownReason::InvalidFootprint)?,
        ])
    }
}

#[derive(Clone, Copy)]
struct ProjectedChart {
    center: [f64; 2],
    axes: [[f64; 2]; 2],
    address_ulp: [f64; 2],
    projection_error: [f64; 2],
}

impl ProjectedChart {
    fn new(
        chart: PeriodicChart,
        view: PlanarFootprint,
        shift: [Bounded; 2],
        layer: usize,
    ) -> Result<Self, UnknownReason> {
        let fail = UnknownReason::InvalidChart { layer };
        let Some((_, scale, det)) = normalized_matrix(chart.strain) else {
            return Err(fail);
        };
        if det <= 0.
            || !finite(chart.origin_m)
            || !chart.period_m.into_iter().all(|v| v.is_finite() && v > 0.)
            || !chart.rotation_rad.is_finite()
            || chart.rotation_rad.abs() / std::f64::consts::TAU > MAX_CYCLES
        {
            return Err(fail);
        }
        let fail = UnknownReason::UnresolvablePhase { layer };
        // Bound every term of the normalized inverse and projection, not
        // only their nominal floating residual. Cross-coordinate cancellation
        // can otherwise hide an entire phase offset in a finite small result.
        let project_all = || -> Option<([Bounded; 2], [[Bounded; 2]; 2])> {
            let (sin, cos) = bounded_rotation(chart.rotation_rad)?;
            let scale = Bounded::exact(scale);
            let row = |r: usize| {
                Some([
                    Bounded::exact(chart.strain[r][0]).div(scale)?,
                    Bounded::exact(chart.strain[r][1]).div(scale)?,
                ])
            };
            let m = [row(0)?, row(1)?];
            let det = m[0][0].mul(m[1][1])?.sub(m[0][1].mul(m[1][0])?)?;
            if det.lo <= 0. {
                return None;
            }
            let project = |p: [Bounded; 2]| -> Option<[Bounded; 2]> {
                let q = [
                    cos.mul(p[0])?.add(sin.mul(p[1])?)?.div(scale)?,
                    sin.neg().mul(p[0])?.add(cos.mul(p[1])?)?.div(scale)?,
                ];
                let z = [
                    m[1][1].mul(q[0])?.sub(m[0][1].mul(q[1])?)?.div(det)?,
                    m[1][0].neg().mul(q[0])?.add(m[0][0].mul(q[1])?)?.div(det)?,
                ];
                let axis = |k: usize| {
                    z[k].div(Bounded::exact(chart.period_m[k]))?
                        .mul(Bounded::exact(if chart.mirror[k] { -1. } else { 1. }))
                };
                Some([axis(0)?, axis(1)?])
            };
            let relative = |k: usize| {
                Bounded::exact(view.center_m[k])
                    .sub(Bounded::exact(chart.origin_m[k]))?
                    .add(shift[k])
            };
            let center = project([relative(0)?, relative(1)?])?;
            let axes = [
                project(view.axes_m[0].map(Bounded::exact))?,
                project(view.axes_m[1].map(Bounded::exact))?,
            ];
            Some((center, axes))
        };
        let (center_bound, axes_bound) = project_all().ok_or_else(|| fail.clone())?;
        let center = center_bound.map(|b| b.value);
        let axes = axes_bound.map(|a| a.map(|b| b.value));
        let projection_error = [0, 1].map(|k| {
            let a = (axes_bound[0][k].radius() + axes_bound[1][k].radius()).next_up();
            (center_bound[k].radius() + (0.5 * a).next_up()).next_up()
        });
        if !finite(projection_error)
            || !phase_representable(center)
            || !phase_representable(chart.phase_cycles)
            || !axes.into_iter().all(phase_representable)
            || normalized_matrix(axes).is_none()
            || (0..2)
                .any(|k| center[k].abs() + 0.5 * (axes[0][k].abs() + axes[1][k].abs()) > MAX_CYCLES)
        {
            return Err(fail);
        }
        // Reduce the spatial center and authored phase *separately*. Adding
        // an unbounded cell index to a fine phase before reduction loses it.
        let reduce = |k: usize| phase(phase(center[k])? + phase(chart.phase_cycles[k])?);
        let reduced = [
            reduce(0).ok_or_else(|| fail.clone())?,
            reduce(1).ok_or_else(|| fail.clone())?,
        ];
        let address_ulp = [0, 1].map(|k| {
            let half_span = 0.5 * (axes[0][k].abs() + axes[1][k].abs());
            // Include the original represented phases, local unwrapped reach,
            // and the unit-cell seam. In particular, phase near zero still
            // needs representable addresses near one after negative wrapping.
            let magnitude = 1_f64
                .max(center[k].abs() + half_span)
                .max(chart.phase_cycles[k].abs())
                .max(reduced[k].abs() + half_span);
            magnitude.next_up() - magnitude
        });
        Ok(Self {
            center: reduced,
            axes,
            address_ulp,
            projection_error,
        })
    }

    fn coordinate(self, uv: [f64; 2]) -> Option<[f64; 2]> {
        let address =
            |k: usize| phase(self.center[k] + self.axes[0][k] * uv[0] + self.axes[1][k] * uv[1]);
        Some([address(0)?, address(1)?])
    }

    fn check_sampling(self, side: usize, feature: f64, layer: usize) -> Result<(), UnknownReason> {
        if !(feature.is_finite() && feature > 0. && feature <= 1.) {
            return Err(UnknownReason::InvalidChart { layer });
        }
        // Conservative cell diagonal in each material axis. This is only a
        // declared feature-scale check, not a guarantee for opaque samplers.
        let step = (0..2)
            .map(|k| (self.axes[0][k].abs() + self.axes[1][k].abs()) / side as f64)
            .fold(0., f64::max);
        if step > feature / 4. {
            return Err(UnknownReason::Underresolved {
                layer,
                grid_step_cycles: step,
                feature_cycles: feature,
            });
        }
        // The finest grid must resolve material movement, not merely sample
        // frequently enough relative to the declared feature. Four ULPs
        // leave a conservative guard for two offsets, sums, and periodic
        // address reduction. Check the full projected row, not tiny individual
        // sin/cos cross terms of an otherwise well-resolved rotation.
        let fine_side = 2 * side;
        for k in 0..2 {
            let row_span = self.axes[0][k].abs() + self.axes[1][k].abs();
            // Two addresses may err in opposite directions under the
            // propagated enclosure. Compare twice that bound plus the local
            // four-ULP guard before any callback consumes a nominal phase.
            let guard = (4. * self.address_ulp[k] + 2. * self.projection_error[k]).next_up();
            if !guard.is_finite() || row_span / fine_side as f64 <= guard || feature <= guard {
                return Err(UnknownReason::UnresolvablePhase { layer });
            }
        }
        // Preflight all coarse and fine addresses before any callable mask is
        // touched. Even a single unrepresentable seam address is not rounded
        // onto the opposite side. Along the dominant projected component of
        // each row, a neighbor must remain a distinct periodic address.
        for side in [side, fine_side] {
            for y in 0..side {
                for x in 0..side {
                    let p = self
                        .coordinate(midpoint(x, y, side))
                        .ok_or(UnknownReason::UnresolvablePhase { layer })?;
                    for k in 0..2 {
                        let axis = usize::from(self.axes[1][k].abs() > self.axes[0][k].abs());
                        let coord = [x, y];
                        if coord[axis] == 0 {
                            continue;
                        }
                        let mut prev = coord;
                        prev[axis] -= 1;
                        let q = self
                            .coordinate(midpoint(prev[0], prev[1], side))
                            .ok_or(UnknownReason::UnresolvablePhase { layer })?;
                        if p[k] == q[k] {
                            return Err(UnknownReason::UnresolvablePhase { layer });
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn sum_rgb(dst: &mut Rgb, src: Rgb) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += s;
    }
}

fn sum_energy(dst: &mut EnergyBudget<f64>, src: EnergyBudget<f64>) {
    // The hole term is counted exactly as integers instead. Every other
    // term is nonnegative and bounded by the per-ray energy check, so an
    // unweighted sum cannot overflow our bounded grid. Scaling each ray
    // by 1/N here would erase representable positive subnormal averages.
    sum_rgb(&mut dst.yarn_direct, src.yarn_direct);
    sum_rgb(&mut dst.bounced_transmission, src.bounced_transmission);
    for (d, s) in dst.layers.iter_mut().zip(src.layers) {
        sum_rgb(&mut d.first_reflection, s.first_reflection);
        sum_rgb(&mut d.repeated_reflection, s.repeated_reflection);
        sum_rgb(&mut d.loss, s.loss);
    }
    sum_rgb(&mut dst.untracked, src.untracked);
    sum_rgb(&mut dst.trapped, src.trapped);
    for (d, s) in dst.singular.iter_mut().zip(src.singular) {
        *d |= s;
    }
}

fn mean_energy(budget: &mut EnergyBudget<f64>, count: usize) -> Result<(), UnknownReason> {
    let mean_rgb = |sum: &mut Rgb| {
        for s in sum {
            // count is a small, exactly representable integer. The minimum
            // nonzero total for a representable positive mean is exactly
            // count * the minimum positive subnormal. Test before division.
            if !s.is_finite() || *s < 0. {
                return Err(UnknownReason::NonFiniteMean);
            }
            if *s > 0. && *s < count as f64 * f64::from_bits(1) {
                return Err(UnknownReason::UnrepresentableEnergyMean);
            }
            *s /= count as f64;
        }
        Ok(())
    };
    mean_rgb(&mut budget.yarn_direct)?;
    mean_rgb(&mut budget.bounced_transmission)?;
    for layer in &mut budget.layers {
        mean_rgb(&mut layer.first_reflection)?;
        mean_rgb(&mut layer.repeated_reflection)?;
        mean_rgb(&mut layer.loss)?;
    }
    mean_rgb(&mut budget.untracked)?;
    mean_rgb(&mut budget.trapped)
}

// Sum nonnegative radiance relative to its largest sample, then divide by
// count. Directly summing v/N can erase every positive subnormal sample;
// summing raw v can overflow even if the actual average is representable.
#[derive(Clone, Copy, Default)]
struct ScaledSum {
    scale: f64,
    sum: f64,
}

impl ScaledSum {
    fn add(&mut self, v: f64) {
        if v > self.scale {
            self.sum *= self.scale / v;
            self.scale = v;
        }
        if v > 0. {
            self.sum += v / self.scale;
        }
    }

    fn mean(self, n: usize) -> Result<f64, UnknownReason> {
        if self.scale == 0. {
            return Ok(0.);
        }
        let ratio = self.sum / n as f64;
        // Match the #204 policy: only actual zero input may yield zero.
        // Refuse positive means below the minimum positive representable f64.
        if !ratio.is_finite() || ratio < f64::from_bits(1) / self.scale {
            return Err(UnknownReason::UnrepresentableRadianceMean);
        }
        let value = self.scale * ratio;
        if !value.is_finite() || value <= 0. {
            return Err(UnknownReason::UnrepresentableRadianceMean);
        }
        Ok(value)
    }
}

type RgbSum = [ScaledSum; 3];

fn add_radiance(dst: &mut RgbSum, src: Rgb) {
    for (d, s) in dst.iter_mut().zip(src) {
        d.add(s);
    }
}

fn add_optional(dst: &mut Option<RgbSum>, src: Option<Rgb>) {
    if let (Some(d), Some(s)) = (dst.as_mut(), src) {
        add_radiance(d, s);
    } else {
        *dst = None;
    }
}

fn mean_radiance(sums: RgbSum, count: usize) -> Result<Rgb, UnknownReason> {
    Ok([
        sums[0].mean(count)?,
        sums[1].mean(count)?,
        sums[2].mean(count)?,
    ])
}

struct RadianceAccumulator {
    outer: Option<RgbSum>,
    inner: Option<RgbSum>,
    background: RgbSum,
    combined: Option<RgbSum>,
}

impl Default for RadianceAccumulator {
    fn default() -> Self {
        let zero = [ScaledSum::default(); 3];
        Self {
            outer: Some(zero),
            inner: Some(zero),
            background: zero,
            combined: Some(zero),
        }
    }
}

impl RadianceAccumulator {
    fn add(&mut self, r: Radiance) {
        add_optional(&mut self.outer, r.outer_reflection);
        add_optional(&mut self.inner, r.inner_reflection);
        add_radiance(&mut self.background, r.background_direct);
        add_optional(&mut self.combined, r.combined_first_order);
    }

    fn finish(self, n: usize) -> Result<Radiance, UnknownReason> {
        let optional = |sum: Option<RgbSum>| sum.map(|s| mean_radiance(s, n)).transpose();
        Ok(Radiance {
            outer_reflection: optional(self.outer)?,
            inner_reflection: optional(self.inner)?,
            background_direct: mean_radiance(self.background, n)?,
            combined_first_order: optional(self.combined)?,
        })
    }
}

#[derive(Default)]
struct Accumulator {
    patch_counts: [usize; 4],
    inward: EnergyBudget<f64>,
    outward: EnergyBudget<f64>,
    radiance: RadianceAccumulator,
}

impl Accumulator {
    fn add(&mut self, response: StackResponse, outer: bool, inner: bool) {
        self.patch_counts[match (outer, inner) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        }] += 1;
        sum_energy(&mut self.inward, response.inward);
        sum_energy(&mut self.outward, response.outward);
        self.radiance.add(response.radiance);
    }

    fn finish(
        mut self,
        count: usize,
        outer: &Layer<'_>,
        inner: Option<&Layer<'_>>,
        round_trips: u16,
    ) -> Result<FootprintMean, UnknownReason> {
        if self.patch_counts.iter().sum::<usize>() != count {
            return Err(UnknownReason::NonFiniteMean);
        }
        let mean = |n: usize| n as f64 / count as f64;
        let [both, outer_only, inner_only, yarn] = self.patch_counts.map(mean);
        let h_outer = mean(self.patch_counts[0] + self.patch_counts[1]);
        let h_inner = inner.map(|_| mean(self.patch_counts[0] + self.patch_counts[2]));
        // Direct integer patch receipts avoid a second inference from rounded
        // marginals, especially at exact Fréchet bounds.
        let joint = JointCoverage {
            both_holes: both,
            outer_hole_only: outer_only,
            inner_hole_only: inner_only,
            both_yarn: yarn,
        };
        mean_energy(&mut self.inward, count)?;
        mean_energy(&mut self.outward, count)?;
        self.inward.hole = both;
        self.outward.hole = both;
        if !closes(&self.inward) || !closes(&self.outward) {
            return Err(UnknownReason::NonFiniteMean);
        }
        let radiance = self.radiance.finish(count)?;
        let independent = h_inner.map(|h| h_outer * h);
        Ok(FootprintMean {
            layer_ids: [Some(outer.id.to_owned()), inner.map(|p| p.id.to_owned())],
            outer_hole: h_outer,
            inner_hole: h_inner,
            both_holes: both,
            independent_intersection: independent,
            covariance: independent.map(|i| both - i),
            response: StackResponse {
                joint,
                round_trips,
                inward: self.inward,
                outward: self.outward,
                radiance,
                sources: [Some(outer.provenance), inner.map(|p| p.provenance)],
            },
        })
    }
}

fn piece_at(
    layer: &Layer<'_>,
    chart: ProjectedChart,
    xy: [f64; 2],
    i: usize,
) -> Result<(Piece, bool), UnknownReason> {
    let uv = chart
        .coordinate(xy)
        .ok_or(UnknownReason::UnresolvablePhase { layer: i })?;
    let r = (layer.sample)(uv).map_err(|reason| UnknownReason::Sample { layer: i, reason })?;
    let piece = Piece::new(
        if r.hole { 1. } else { 0. },
        r.front,
        r.back,
        layer.provenance,
    )
    .map_err(UnknownReason::Optical)?;
    Ok((piece, r.hole))
}

struct Evaluation<'a> {
    outer: &'a Layer<'a>,
    inner: Option<&'a Layer<'a>>,
    projected: [Option<ProjectedChart>; 2],
    round_trips: u16,
    external: Rgb,
    background: Rgb,
}

impl Evaluation<'_> {
    fn grid(&self, side: usize) -> Result<FootprintMean, UnknownReason> {
        let count = side * side;
        let mut mean = Accumulator::default();
        for y in 0..side {
            for x in 0..side {
                // The same normalized screen sample drives both layer charts.
                let xy = midpoint(x, y, side);
                let (o, oh) = piece_at(self.outer, self.projected[0].unwrap(), xy, 0)?;
                let (response, ih) = if let Some(inner) = self.inner {
                    let (i, ih) = piece_at(inner, self.projected[1].unwrap(), xy, 1)?;
                    // Common binary ray => exact intersection. No independent
                    // product, conditional coefficients, or aggregate piece
                    // enters the solver before this per-ray evaluation.
                    (
                        sample_two(
                            o,
                            i,
                            if oh && ih { 1. } else { 0. },
                            self.round_trips,
                            self.external,
                            self.background,
                        ),
                        ih,
                    )
                } else {
                    (sample_single(o, self.external, self.background), true)
                };
                mean.add(response.map_err(UnknownReason::Optical)?, oh, ih);
            }
        }
        mean.finish(
            count,
            self.outer,
            self.inner,
            if self.inner.is_some() {
                self.round_trips
            } else {
                0
            },
        )
    }
}

fn compare(a: &FootprintMean, b: &FootprintMean) -> Result<f64, UnknownReason> {
    let mut max: f64 = 0.;
    let mut scalar = |x: f64, y: f64| {
        max = max.max((x - y).abs());
    };
    scalar(a.outer_hole, b.outer_hole);
    scalar(a.both_holes, b.both_holes);
    for (x, y) in [
        (a.inner_hole, b.inner_hole),
        (a.independent_intersection, b.independent_intersection),
        (a.covariance, b.covariance),
    ] {
        match (x, y) {
            (Some(x), Some(y)) => scalar(x, y),
            (None, None) => {}
            _ => return Err(UnknownReason::RefinementSupportChanged),
        }
    }
    for (x, y) in [
        (
            a.response.joint.outer_hole_only,
            b.response.joint.outer_hole_only,
        ),
        (
            a.response.joint.inner_hole_only,
            b.response.joint.inner_hole_only,
        ),
        (a.response.joint.both_yarn, b.response.joint.both_yarn),
    ] {
        scalar(x, y);
    }
    let mut rgb = |x: Rgb, y: Rgb| {
        for (x, y) in x.into_iter().zip(y) {
            scalar(x, y);
        }
    };
    for (x, y) in [
        (a.response.inward, b.response.inward),
        (a.response.outward, b.response.outward),
    ] {
        if x.singular != y.singular {
            return Err(UnknownReason::RefinementSupportChanged);
        }
        for (x, y) in [
            (x.yarn_direct, y.yarn_direct),
            (x.bounced_transmission, y.bounced_transmission),
            (x.untracked, y.untracked),
            (x.trapped, y.trapped),
        ] {
            rgb(x, y);
        }
        for (x, y) in x.layers.into_iter().zip(y.layers) {
            rgb(x.first_reflection, y.first_reflection);
            rgb(x.repeated_reflection, y.repeated_reflection);
            rgb(x.loss, y.loss);
        }
    }
    let (x, y) = (a.response.radiance, b.response.radiance);
    rgb(x.background_direct, y.background_direct);
    for (x, y) in [
        (x.outer_reflection, y.outer_reflection),
        (x.inner_reflection, y.inner_reflection),
        (x.combined_first_order, y.combined_first_order),
    ] {
        match (x, y) {
            (Some(x), Some(y)) => rgb(x, y),
            (None, None) => {}
            _ => return Err(UnknownReason::RefinementSupportChanged),
        }
    }
    Ok(max)
}

/// Uniform midpoint grids of `coarse_side²` and `(2*coarse_side)²` common
/// rays, averaged only after complete per-ray two-stream evaluation. No
/// approximation is returned as accepted if the fixed refinement tolerance
/// fails. Agreement is numerical evidence, not an analytic bound or measured
/// physical accuracy. A single specimen uses sample_single and zero spacing.
pub fn refine(
    view: PlanarFootprint,
    outer: &Layer<'_>,
    inner: Option<&Layer<'_>>,
    coarse_side: usize,
    round_trips: u16,
    external: Rgb,
    background: Rgb,
) -> Result<RefinedFootprint, UnknownReason> {
    let shift = view.shift()?;
    let valid_id = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
    if !valid_id(outer.id) || inner.is_some_and(|i| !valid_id(i.id) || i.id == outer.id) {
        return Err(UnknownReason::InvalidLayerIdentity);
    }
    if inner.is_none() && (view.separation_m != 0. || round_trips != 0) {
        return Err(UnknownReason::InvalidFootprint);
    }
    if !valid_radiance(external) || !valid_radiance(background) {
        return Err(UnknownReason::Optical(
            "invalid illumination or background radiance",
        ));
    }
    let fine_side = coarse_side
        .checked_mul(2)
        .filter(|&n| n != 0 && n <= MAX_FINE_SIDE)
        .ok_or(UnknownReason::SamplingBudget)?;
    let rays = coarse_side * coarse_side + fine_side * fine_side;
    if round_trips > MAX_ROUND_TRIPS || rays * (usize::from(round_trips) + 1) > MAX_TRACE_WORK {
        return Err(UnknownReason::SamplingBudget);
    }
    let o = ProjectedChart::new(outer.chart, view, [Bounded::exact(0.); 2], 0)?;
    o.check_sampling(coarse_side, outer.minimum_feature_cycles, 0)?;
    let i = inner
        .map(|l| {
            let p = ProjectedChart::new(l.chart, view, shift, 1)?;
            p.check_sampling(coarse_side, l.minimum_feature_cycles, 1)?;
            Ok(p)
        })
        .transpose()?;
    let evaluation = Evaluation {
        outer,
        inner,
        projected: [Some(o), i],
        round_trips,
        external,
        background,
    };
    let coarse = evaluation.grid(coarse_side)?;
    let fine = evaluation.grid(fine_side)?;
    let max_delta = compare(&coarse, &fine)?;
    if !max_delta.is_finite() || max_delta > REFINEMENT_TOLERANCE {
        return Err(UnknownReason::Unconverged {
            coarse_side,
            fine_side,
            max_delta,
        });
    }
    Ok(RefinedFootprint {
        mean: fine,
        coarse_side,
        fine_side,
        rays_evaluated: rays,
        max_delta,
    })
}

#[cfg(test)]
mod tests;
