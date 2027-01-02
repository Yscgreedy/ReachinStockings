//! Optional relaxed-stitch address and supplied-reference triangle lookup.
//! No production meshing, UV inference, pattern application or material solve.
pub mod patch;

use crate::{
    leg_override::LegSide,
    product::AssetRef,
    sizing::{Region, RestRegion},
};
use serde::Serialize;

pub const STITCH_CHART_SCHEMA_VERSION: u32 = 1;
const MAX_ID_BYTES: usize = 128;
const MAX_COUNT: u32 = 1_000_000;
const MAX_WINDING: i32 = 1_000_000;
const WEIGHT_TOL: f64 = 1e-12;
const REFERENCE_AREA_REL: f64 = 1e-12;
const SURFACE_AREA_REL: f64 = 1e-10;
const SURFACE_DISTANCE_REL: f64 = 1e-9;

/// Producer-assigned anatomical identity. mapping_version is a nonzero
/// revision of the supplied reference, not the schema version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartIdentity {
    pub piece_id: String,
    pub side: LegSide,
    pub chart_id: String,
    pub region: Region,
    pub mapping_version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CourseEnd {
    /// Region start included, region end excluded.
    HalfOpen,
    /// Explicit terminal cut: end included as (course_count, 0).
    Closed,
}

/// Exact positive integer stitch counts are distinct from fractional
/// coordinates. Coordinates do not carry a guessed integer repeat count.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct IndexFraction {
    pub index: u32,
    pub fraction: f64,
}
impl IndexFraction {
    fn valid_fraction(self) -> bool {
        self.fraction.is_finite() && !self.fraction.is_sign_negative()
            && (0.0..1.0).contains(&self.fraction)
    }
}

/// Stable material identity, not a render-UV coordinate. Counts and source
/// revision are repeated on purpose: consuming another chart's samples fails
/// even when its normalized UVs happen to match.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StitchAddress {
    pub schema_version: u32,
    pub chart: ChartIdentity,
    pub rest_pattern: AssetRef,
    pub needle_count: u32,
    pub course_count: u32,
    pub needle: IndexFraction,
    pub course: IndexFraction,
}

/// U winding is a supplied interpolation lift, not part of the canonical
/// material address. The full needle coordinate is winding*N + index + frac.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReferenceCorner {
    pub address: StitchAddress,
    pub u_winding: i32,
}

/// A producer must declare the patch topology, not derive it from the UVs.
/// Even all-equal corner IDs do not legalize a shared crotch or toe hard join.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchKind {
    SingleLegRegion,
    SharedCrotch,
    ToeHardJoin,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TriangleReference {
    pub patch: PatchKind,
    pub corners: [ReferenceCorner; 3],
}

/// U-only reflection; never transforms handedness of actual yarn or a leg ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UParity {
    Native,
    ReflectU,
}
impl UParity {
    pub fn toggled(self) -> Self {
        match self {
            Self::Native => Self::ReflectU,
            Self::ReflectU => Self::Native,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartError {
    InvalidChart,
    IdentityMismatch,
    CountMismatch,
    InvalidCoordinate,
    Unrepresentable,
    MissingReference,
    UnsupportedPatch,
    MultiTurnTriangle,
    DegenerateReference,
    InvalidWeights,
    InvalidSurface,
    DegenerateSurface,
    OffSurface,
    OutsideSurface,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MappedSample {
    pub reference: ReferenceCorner,
    /// Canonical region-local design coordinate U=[0,1), V=[0,1) or [0,1].
    /// It is not automatically fed into PatternLayer or any old shader.
    pub canonical_uv: [f64; 2],
    /// From the caller's declared #199 RestRegion only: canonical hoop
    /// distance and absolute relaxed axial position from the toe origin.
    pub declared_rest_mm: [f64; 2],
}

/// Explicit compatibility outcome. A legacy coordinate is carried through
/// untouched if usable, but it has no stitch identity and is not a new layer
/// sample. No substitution of world-X, camera, nearest side or averaged UVs.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MappingOutcome {
    Mapped { sample: MappedSample },
    LegacyUvOnly { reason: ChartError, legacy_uv: [f64; 2] },
    Unmapped { reason: ChartError },
}

impl MappingOutcome {
    pub fn from_lookup(
        result: Result<MappedSample, ChartError>, legacy_uv: Option<[f64; 2]>,
    ) -> Self {
        match result {
            Ok(sample) => Self::Mapped { sample },
            Err(reason) => match legacy_uv.filter(|uv| uv.iter().all(|v| v.is_finite())) {
                Some(legacy_uv) => Self::LegacyUvOnly { reason, legacy_uv },
                None => Self::Unmapped { reason },
            },
        }
    }
}

/// Checked, caller-supplied reference dimensions from #199. No inferred
/// physical size, body measurement or loaded asset bytes. The source key is
/// asserted by the producer; cross-module source resolution is future work.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StitchChart {
    identity: ChartIdentity,
    rest_pattern: AssetRef,
    rest: RestRegion,
    course_end: CourseEnd,
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_BYTES
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}
fn finite2(v: [f64; 2]) -> bool { v.iter().all(|x| x.is_finite()) }

impl StitchChart {
    pub fn try_new(
        identity: ChartIdentity, rest_pattern: AssetRef, rest: RestRegion, course_end: CourseEnd,
    ) -> Result<Self, ChartError> {
        let d = rest.dimensions;
        let end = d.start_mm + d.length_mm;
        let axial_step = d.length_mm / f64::from(rest.courses.get());
        if !valid_id(&identity.piece_id) || !valid_id(&identity.chart_id)
            || identity.mapping_version == 0 || !valid_id(&rest_pattern.id)
            || rest_pattern.revision == 0 || identity.region != d.region
            || rest.needles.get() > MAX_COUNT || rest.courses.get() > MAX_COUNT
            || !d.start_mm.is_finite() || d.start_mm < 0.0
            || !d.length_mm.is_finite() || d.length_mm <= 0.0
            || !end.is_finite() || end <= d.start_mm
            || !d.circumference_mm.is_finite() || d.circumference_mm <= 0.0
            || d.circumference_mm / f64::from(rest.needles.get()) <= 0.0
            || axial_step <= 0.0 || d.start_mm + axial_step <= d.start_mm
            || end - axial_step >= end
        {
            return Err(ChartError::InvalidChart);
        }
        Ok(Self { identity, rest_pattern, rest, course_end })
    }

    pub fn identity(&self) -> &ChartIdentity { &self.identity }
    pub fn rest(&self) -> RestRegion { self.rest }
    pub fn course_end(&self) -> CourseEnd { self.course_end }

    fn needles(&self) -> u32 { self.rest.needles.get() }
    fn courses(&self) -> u32 { self.rest.courses.get() }

    fn valid_course(&self, course: IndexFraction) -> bool {
        course.valid_fraction() && (course.index < self.courses()
            || (self.course_end == CourseEnd::Closed && course.index == self.courses()
                && course.fraction == 0.0))
    }

    fn check_corner(&self, reference: &ReferenceCorner) -> Result<(), ChartError> {
        let a = &reference.address;
        if a.schema_version != STITCH_CHART_SCHEMA_VERSION || a.chart != self.identity
            || a.rest_pattern != self.rest_pattern
        {
            return Err(ChartError::IdentityMismatch);
        }
        if a.needle_count != self.needles() || a.course_count != self.courses() {
            return Err(ChartError::CountMismatch);
        }
        if !a.needle.valid_fraction() || a.needle.index >= self.needles()
            || !self.valid_course(a.course)
            || !(-MAX_WINDING..=MAX_WINDING).contains(&reference.u_winding)
        {
            return Err(ChartError::InvalidCoordinate);
        }
        Ok(())
    }

    /// Signed integer lift plus fraction keeps exact repeat counts across
    /// positive and negative cycles. V is never periodic or clamped.
    pub fn from_indices(
        &self, unwrapped_needle: i64, needle_fraction: f64, course: IndexFraction,
    ) -> Result<ReferenceCorner, ChartError> {
        let n = i64::from(self.needles());
        let winding = unwrapped_needle.div_euclid(n);
        let u_winding = i32::try_from(winding).map_err(|_| ChartError::InvalidCoordinate)?;
        let reference = ReferenceCorner {
            address: StitchAddress {
                schema_version: STITCH_CHART_SCHEMA_VERSION,
                chart: self.identity.clone(),
                rest_pattern: self.rest_pattern.clone(),
                needle_count: self.needles(),
                course_count: self.courses(),
                needle: IndexFraction {
                    index: unwrapped_needle.rem_euclid(n) as u32,
                    fraction: if needle_fraction == 0.0 { 0.0 } else { needle_fraction },
                },
                course: IndexFraction {
                    index: course.index,
                    fraction: if course.fraction == 0.0 { 0.0 } else { course.fraction },
                },
            },
            u_winding,
        };
        self.check_corner(&reference)?;
        Ok(reference)
    }

    fn needle_whole(&self, r: &ReferenceCorner) -> i64 {
        i64::from(r.u_winding) * i64::from(self.needles()) + i64::from(r.address.needle.index)
    }

    /// A pure chart-U reflection around the seam. Source corner IDs, V, side,
    /// rest source and mapping version are retained. For non-dyadic fractions
    /// complement takes ordinary f64 rounding; an unrepresentable complement
    /// fails instead of silently canonicalizing to a neighboring stitch.
    pub fn reflect_u(&self, reference: &ReferenceCorner) -> Result<ReferenceCorner, ChartError> {
        self.check_corner(reference)?;
        let whole = self.needle_whole(reference);
        let f = reference.address.needle.fraction;
        if f == 0.0 {
            self.from_indices(-whole, 0.0, reference.address.course)
        } else {
            let reflected = 1.0 - f;
            if !(0.0..1.0).contains(&reflected) || reflected == 0.0 {
                return Err(ChartError::Unrepresentable);
            }
            self.from_indices(-whole-1, reflected, reference.address.course)
        }
    }

    /// Millimetre conversion uses only explicit declared #199 rest dimensions.
    /// U input may span whole circumference repeats; V is absolute axial mm.
    /// Call from_indices for authoritative exact integer+fraction repeat counts
    /// (millimetre conversions necessarily use floating-point arithmetic).
    pub fn from_declared_rest_mm(
        &self, unwrapped_hoop_mm: f64, absolute_axial_mm: f64,
    ) -> Result<ReferenceCorner, ChartError> {
        let d = self.rest.dimensions;
        let end = d.start_mm + d.length_mm;
        if !unwrapped_hoop_mm.is_finite() || !absolute_axial_mm.is_finite()
            || absolute_axial_mm < d.start_mm || absolute_axial_mm > end
            || (self.course_end == CourseEnd::HalfOpen && absolute_axial_mm == end)
        {
            return Err(ChartError::InvalidCoordinate);
        }
        let turns = unwrapped_hoop_mm / d.circumference_mm;
        if turns == 0.0 && unwrapped_hoop_mm != 0.0 {
            return Err(ChartError::Unrepresentable);
        }
        let winding = turns.floor();
        if !winding.is_finite() || winding.abs() > f64::from(MAX_WINDING) {
            return Err(ChartError::InvalidCoordinate);
        }
        let phase = turns - winding;
        if !(0.0..1.0).contains(&phase) {
            return Err(ChartError::Unrepresentable);
        }
        let needle = phase * f64::from(self.needles());
        let (needle_index, needle_frac) = split_delta(0, 0.0, needle)?;
        if needle_index < 0 || needle_index >= i64::from(self.needles()) {
            return Err(ChartError::Unrepresentable);
        }

        let course = if absolute_axial_mm == end {
            IndexFraction { index: self.courses(), fraction: 0.0 }
        } else {
            let v = ((absolute_axial_mm - d.start_mm) / d.length_mm) * f64::from(self.courses());
            let (course_index, fraction) = split_delta(0, 0.0, v)?;
            if course_index < 0 || course_index >= i64::from(self.courses())
                || (course_index == 0 && fraction == 0.0 && absolute_axial_mm > d.start_mm)
            {
                return Err(ChartError::Unrepresentable);
            }
            IndexFraction { index: course_index as u32, fraction }
        };
        self.from_indices(winding as i64 * i64::from(self.needles()) + needle_index, needle_frac, course)
    }

    pub fn project(&self, reference: &ReferenceCorner) -> Result<MappedSample, ChartError> {
        self.check_corner(reference)?;
        let a = &reference.address;
        let u = (f64::from(a.needle.index) + a.needle.fraction) / f64::from(self.needles());
        let v = (f64::from(a.course.index) + a.course.fraction) / f64::from(self.courses());
        let needle_start = a.needle.index == 0 && a.needle.fraction == 0.0;
        let course_start = a.course.index == 0 && a.course.fraction == 0.0;
        let terminal = a.course.index == self.courses();
        // Both ends must preserve endpoint identity. An interior positive
        // subnormal fraction can round to zero during normalization; that is
        // not an actual seam/start address.
        if !(0.0..1.0).contains(&u) || !(0.0..=1.0).contains(&v)
            || (u == 0.0) != needle_start || (v == 0.0) != course_start
            || (v == 1.0) != terminal
        {
            return Err(ChartError::Unrepresentable);
        }
        let d = self.rest.dimensions;
        let hoop_mm = d.circumference_mm * u;
        let axial_mm = d.start_mm + d.length_mm * v;
        let end = d.start_mm + d.length_mm;
        // Even positive normalized coordinates can collapse to the mm
        // origin (underflow or rounding when adding the declared V start).
        // No manufactured seam/region-boundary aliases in the readback.
        if !finite2([hoop_mm, axial_mm])
            || hoop_mm < 0.0 || hoop_mm >= d.circumference_mm
            || axial_mm < d.start_mm || axial_mm > end
            || (hoop_mm > 0.0) != (u > 0.0)
            || (axial_mm > d.start_mm) != (v > 0.0)
            || (axial_mm == end) != terminal
        {
            return Err(ChartError::Unrepresentable);
        }
        Ok(MappedSample {
            reference: reference.clone(),
            canonical_uv: [u, v],
            declared_rest_mm: [hoop_mm, axial_mm],
        })
    }

    /// Validate each corner independently, then interpolate using the supplied
    /// U lift relative to corner 0. No shortest-path seam inference and no
    /// interpolation of canonical UVs, actual surface size, or leg identity.
    pub fn lookup(
        &self, triangle: &TriangleReference, barycentric: [f64; 3], parity: UParity,
    ) -> Result<MappedSample, ChartError> {
        if triangle.patch != PatchKind::SingleLegRegion {
            return Err(ChartError::UnsupportedPatch);
        }
        for corner in &triangle.corners {
            self.check_corner(corner)?;
        }
        let c = &triangle.corners;
        let origin_u = self.needle_whole(&c[0]);
        let origin_v = i64::from(c[0].address.course.index);
        let fu = c[0].address.needle.fraction;
        let fv = c[0].address.course.fraction;
        let du = c.each_ref().map(|r| (self.needle_whole(r) - origin_u) as f64
            + (r.address.needle.fraction - fu));
        let dv = c.each_ref().map(|r| (i64::from(r.address.course.index) - origin_v) as f64
            + (r.address.course.fraction - fv));
        let min_u = du.iter().copied().fold(f64::INFINITY, f64::min);
        let max_u = du.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if max_u - min_u > f64::from(self.needles()) {
            return Err(ChartError::MultiTurnTriangle);
        }
        let p1 = [du[1] / f64::from(self.needles()), dv[1] / f64::from(self.courses())];
        let p2 = [du[2] / f64::from(self.needles()), dv[2] / f64::from(self.courses())];
        let edge = [p2[0]-p1[0], p2[1]-p1[1]];
        let max_edge2 = squared2(p1).max(squared2(p2)).max(squared2(edge));
        let det = p1[0]*p2[1] - p1[1]*p2[0];
        if max_edge2 == 0.0 || det.abs() <= REFERENCE_AREA_REL*max_edge2 {
            return Err(ChartError::DegenerateReference);
        }

        let b = weights(barycentric)?;
        // Exact vertex and constant-axis preservation. Never quantize exact
        // supplied stitch indices merely because a corner is at a large lift.
        let first = (0..3).find(|&i| b[i] > 0.0).ok_or(ChartError::InvalidWeights)?;
        let same_u = (0..3).filter(|&i| b[i] > 0.0).all(|i|
            self.needle_whole(&c[i]) == self.needle_whole(&c[first])
                && c[i].address.needle.fraction == c[first].address.needle.fraction);
        let same_v = (0..3).filter(|&i| b[i] > 0.0).all(|i|
            c[i].address.course == c[first].address.course);
        let (whole, needle_fraction) = if same_u {
            (self.needle_whole(&c[first]), c[first].address.needle.fraction)
        } else {
            split_delta(origin_u, fu, b[1]*du[1] + b[2]*du[2])?
        };
        let course = if same_v {
            c[first].address.course
        } else {
            let (index, fraction) = split_delta(origin_v, fv, b[1]*dv[1] + b[2]*dv[2])?;
            // A true endpoint of a convex nonperiodic interval requires all
            // positive-weight contributors at that endpoint. Otherwise it
            // would be a rounded-away material interval; fail closed.
            if index == i64::from(self.courses()) || (index == 0 && fraction == 0.0) {
                return Err(ChartError::Unrepresentable);
            }
            IndexFraction {
                index: u32::try_from(index).map_err(|_| ChartError::InvalidCoordinate)?,
                fraction,
            }
        };
        let reference = self.from_indices(whole, needle_fraction, course)?;
        let reference = match parity {
            UParity::Native => reference,
            UParity::ReflectU => self.reflect_u(&reference)?,
        };
        self.project(&reference)
    }

    /// Optional geometric query of one explicitly selected current triangle.
    /// Surface positions only determine barycentrics, never chart identity.
    /// The caller owns face selection and correct corner/reference pairing.
    pub fn lookup_surface(
        &self, triangle: &TriangleReference, positions: [[f64; 3]; 3],
        point: [f64; 3], parity: UParity,
    ) -> Result<MappedSample, ChartError> {
        self.lookup(triangle, surface_barycentric(positions, point)?, parity)
    }

    pub fn resolve(
        &self, triangle: Option<&TriangleReference>, barycentric: [f64; 3],
        parity: UParity, legacy_uv: Option<[f64; 2]>,
    ) -> MappingOutcome {
        MappingOutcome::from_lookup(
            triangle.ok_or(ChartError::MissingReference)
                .and_then(|t| self.lookup(t, barycentric, parity)),
            legacy_uv,
        )
    }
}

/// Add a bounded local floating displacement to an exact integer anchor.
/// This never converts the potentially very large absolute lift to f64.
fn split_delta(whole: i64, fraction: f64, delta: f64) -> Result<(i64, f64), ChartError> {
    let x = fraction + delta;
    if !x.is_finite() || x.abs() > 2.0*f64::from(MAX_COUNT) {
        return Err(ChartError::Unrepresentable);
    }
    let shift = x.floor();
    let f = x - shift;
    if !(0.0..1.0).contains(&f) {
        return Err(ChartError::Unrepresentable);
    }
    Ok((whole.checked_add(shift as i64).ok_or(ChartError::Unrepresentable)?, if f == 0.0 { 0.0 } else { f }))
}

fn squared2(a: [f64; 2]) -> f64 { a[0]*a[0] + a[1]*a[1] }
fn weights(b: [f64; 3]) -> Result<[f64; 3], ChartError> {
    let sum: f64 = b.iter().sum();
    if b.iter().any(|x| !x.is_finite() || !(0.0..=1.0).contains(x))
        || (sum-1.0).abs() > WEIGHT_TOL
    {
        return Err(ChartError::InvalidWeights);
    }
    Ok(b.map(|x| x / sum))
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i]-b[i])
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0]*b[0]+a[1]*b[1]+a[2]*b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]]
}

/// Barycentrics from a caller-supplied current triangle, with relative
/// degeneracy and plane-distance gates. No closest face or projection fallback.
/// Tiny outside barycentric roundoff (<=1e-12) is accepted only after the plane
/// check, then clamped to its edge; larger outside points are rejected.
pub fn surface_barycentric(
    triangle: [[f64; 3]; 3], point: [f64; 3],
) -> Result<[f64; 3], ChartError> {
    if triangle.iter().flatten().chain(point.iter()).any(|x| !x.is_finite()) {
        return Err(ChartError::InvalidSurface);
    }
    let mut e0 = sub(triangle[1], triangle[0]);
    let mut e1 = sub(triangle[2], triangle[0]);
    let mut p = sub(point, triangle[0]);
    let scale = e0.iter().chain(e1.iter()).map(|x| x.abs()).fold(0.0, f64::max);
    if !scale.is_finite() || p.iter().any(|x| !x.is_finite()) {
        return Err(ChartError::InvalidSurface);
    }
    if scale == 0.0 {
        return Err(ChartError::DegenerateSurface);
    }
    for v in [&mut e0, &mut e1, &mut p] {
        for x in v.iter_mut() { *x /= scale; }
    }
    if p.iter().any(|x| !x.is_finite()) {
        return Err(ChartError::InvalidSurface);
    }
    let n = cross(e0,e1);
    let n2 = dot(n,n);
    let e2 = sub(e1,e0);
    let max_e2 = dot(e0,e0).max(dot(e1,e1)).max(dot(e2,e2));
    if n2 <= (SURFACE_AREA_REL*max_e2).powi(2) {
        return Err(ChartError::DegenerateSurface);
    }
    let distance = dot(p,n).abs() / n2.sqrt();
    if !distance.is_finite() || distance > SURFACE_DISTANCE_REL {
        return Err(ChartError::OffSurface);
    }
    let w1 = dot(cross(p,e1),n) / n2;
    let w2 = dot(cross(e0,p),n) / n2;
    let b = [1.0-w1-w2,w1,w2];
    if b.iter().any(|x| !x.is_finite() || *x < -WEIGHT_TOL || *x > 1.0+WEIGHT_TOL) {
        return Err(ChartError::OutsideSurface);
    }
    let clipped = b.map(|x| x.clamp(0.0,1.0));
    let sum: f64 = clipped.iter().sum();
    weights(clipped.map(|x| x/sum))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sizing::Dimensions;
    use serde::Deserialize;
    use std::num::NonZeroU32;

    #[derive(Deserialize)]
    struct ChartFixture {
        piece_id: String,
        chart_id: String,
        region: Region,
        mapping_version: u32,
        rest_id: String,
        rest_revision: u32,
        needle_count: u32,
        course_count: u32,
        start_mm: f64,
        length_mm: f64,
        circumference_mm: f64,
    }
    #[derive(Clone, Copy, Deserialize)]
    struct CornerFixture {
        needle_whole: i64,
        needle_fraction: f64,
        course_index: u32,
        course_fraction: f64,
    }
    #[derive(Deserialize)]
    struct Expect {
        needle_index: u32,
        needle_fraction: f64,
        winding: i32,
        course_index: u32,
        course_fraction: f64,
        uv: [f64;2],
        rest_mm: [f64;2],
    }
    #[derive(Deserialize)]
    struct Case {
        id: String,
        side: LegSide,
        triangle: String,
        cycle_shift: i64,
        reflect_u: bool,
        barycentric: [f64;3],
        expected: Expect,
    }
    #[derive(Deserialize)]
    struct Fixture {
        schema: String,
        chart: ChartFixture,
        base_corners: [CornerFixture;3],
        retessellated_corners: [CornerFixture;3],
        positions: [[f64;3];3],
        point: [f64;3],
        cases: Vec<Case>,
    }

    fn fixture() -> Fixture {
        serde_json::from_str(include_str!("../../../validation/stitch-chart-v1/fixture.json")).unwrap()
    }
    fn chart_from(f: &ChartFixture, side: LegSide, end: CourseEnd) -> StitchChart {
        StitchChart::try_new(
            ChartIdentity {
                piece_id: f.piece_id.clone(), chart_id: f.chart_id.clone(),
                region: f.region, side, mapping_version: f.mapping_version,
            },
            AssetRef { id:f.rest_id.clone(), revision:f.rest_revision },
            RestRegion {
                dimensions: Dimensions {
                    region:f.region, start_mm:f.start_mm, length_mm:f.length_mm,
                    circumference_mm:f.circumference_mm,
                },
                needles:NonZeroU32::new(f.needle_count).unwrap(),
                courses:NonZeroU32::new(f.course_count).unwrap(),
            },
            end,
        ).unwrap()
    }
    fn chart() -> StitchChart {
        chart_from(&fixture().chart, LegSide::Left, CourseEnd::Closed)
    }
    fn coord(index:u32,fraction:f64) -> IndexFraction { IndexFraction {index,fraction} }
    fn tri_from(c:&StitchChart, data:[CornerFixture;3], shift:i64) -> TriangleReference {
        TriangleReference {
            patch:PatchKind::SingleLegRegion,
            corners:data.map(|r|c.from_indices(
                r.needle_whole + shift*i64::from(c.needles()),
                r.needle_fraction,coord(r.course_index,r.course_fraction),
            ).unwrap()),
        }
    }
    fn triangle(c:&StitchChart) -> TriangleReference { tri_from(c,fixture().base_corners,0) }
    fn approx(a:f64,b:f64,eps:f64) { assert!((a-b).abs()<=eps,"{a} vs {b} (eps {eps})"); }
    fn close_address(a:&MappedSample,b:&MappedSample) {
        let aa=&a.reference.address; let bb=&b.reference.address;
        assert_eq!(aa.chart,bb.chart);
        assert_eq!(aa.rest_pattern,bb.rest_pattern);
        assert_eq!(aa.needle_count,bb.needle_count); assert_eq!(aa.course_count,bb.course_count);
        assert_eq!(a.reference.u_winding,b.reference.u_winding);
        assert_eq!(aa.needle.index,bb.needle.index); assert_eq!(aa.course.index,bb.course.index);
        approx(aa.needle.fraction,bb.needle.fraction,1e-6);
        approx(aa.course.fraction,bb.course.fraction,1e-6);
        for i in 0..2 { approx(a.canonical_uv[i],b.canonical_uv[i],1e-6); }
    }

    #[test]
    fn frozen_seam_wrap_repeats_mirror_and_lod_reference() {
        let f=fixture();
        assert_eq!(f.schema,"reachin.stitch-chart-fixture.v1");
        assert_eq!(f.cases.len(),10);
        for case in f.cases {
            let c=chart_from(&f.chart,case.side,CourseEnd::Closed);
            let data=match case.triangle.as_str() {
                "base"=>f.base_corners, "child"=>f.retessellated_corners,
                _=>panic!("unexpected fixture case {}",case.id),
            };
            let t=tri_from(&c,data,case.cycle_shift);
            let parity=if case.reflect_u { UParity::ReflectU } else { UParity::Native };
            let got=c.lookup(&t,case.barycentric,parity).unwrap();
            let a=&got.reference.address;
            assert_eq!(a.chart,c.identity().clone(),"{}",case.id);
            assert_eq!(a.schema_version,STITCH_CHART_SCHEMA_VERSION);
            assert_eq!(a.needle_count,f.chart.needle_count);
            assert_eq!(a.course_count,f.chart.course_count);
            assert_eq!(a.needle,coord(case.expected.needle_index,case.expected.needle_fraction));
            assert_eq!(a.course,coord(case.expected.course_index,case.expected.course_fraction));
            assert_eq!(got.reference.u_winding,case.expected.winding);
            for i in 0..2 {
                approx(got.canonical_uv[i],case.expected.uv[i],1e-12);
                approx(got.declared_rest_mm[i],case.expected.rest_mm[i],1e-12);
            }
        }
    }

    #[test]
    fn supplied_surface_affine_stretch_shear_and_retessellation() {
        let f=fixture();
        let c=chart();
        let t=tri_from(&c,f.base_corners,0);
        let child=tri_from(&c,f.retessellated_corners,0);
        let baseline=c.lookup(&t,[0.125,0.625,0.25],UParity::Native).unwrap();
        let midpoint=|a:[f64;3],b:[f64;3]| std::array::from_fn(|i|(a[i]+b[i])*0.5);
        let child_pos=[midpoint(f.positions[0],f.positions[1]),f.positions[1],midpoint(f.positions[1],f.positions[2])];
        // Transformed world coordinates change neither side nor material chart.
        let motions:[fn([f64;3])->[f64;3];6]=[
            |p|p,
            |[x,y,z]|[x+7.0,y-3.0,z+100.0],
            |[x,y,z]|[-y,x,z],
            |[x,y,z]|[x*0.25,y*2.0,z*0.5],
            |[x,y,z]|[3.0+2.0*x+0.5*y+0.25*z,-5.0+0.125*x+3.0*y+0.125*z,7.0-0.5*x+0.25*y+z],
            |[x,y,z]|[-x+1.0,y,z], // world-X reflection is not a side swap
        ];
        for motion in motions {
            let b=surface_barycentric(f.positions.map(motion),motion(f.point)).unwrap();
            for (got,want) in b.into_iter().zip([0.125,0.625,0.25]) { approx(got,want,1e-10); }
            let parent=c.lookup_surface(&t,f.positions.map(motion),motion(f.point),UParity::Native).unwrap();
            let fine=c.lookup_surface(&child,child_pos.map(motion),motion(f.point),UParity::Native).unwrap();
            close_address(&baseline,&parent);
            close_address(&baseline,&fine);
        }
    }

    #[test]
    fn exact_signed_count_cycles_and_u_only_double_mirror() {
        let c=chart();
        for cycle in [-999999,-17,-1,0,1,17,999999] {
            for index in 0..8i64 {
                for fraction in [0.0,0.25,0.75] {
                    let r=c.from_indices(cycle*8+index,fraction,coord(5,0.5)).unwrap();
                    assert_eq!(r.address.needle,coord(index as u32,fraction));
                    assert_eq!(r.u_winding,cycle as i32);
                    let mirrored=c.reflect_u(&r).unwrap();
                    assert_eq!(c.reflect_u(&mirrored).unwrap(),r);
                    assert_eq!(mirrored.address.chart,r.address.chart);
                    assert_eq!(mirrored.address.course,r.address.course);
                    let orig=c.project(&r).unwrap().canonical_uv;
                    let reflect=c.project(&mirrored).unwrap().canonical_uv;
                    approx(reflect[0],(-orig[0]).rem_euclid(1.0),1e-12);
                    assert_eq!(orig[1],reflect[1]);
                }
            }
        }
        assert_eq!(UParity::Native.toggled().toggled(),UParity::Native);
        assert_eq!(UParity::ReflectU.toggled().toggled(),UParity::ReflectU);
        let r=c.from_indices(-1,0.25,coord(4,0.0)).unwrap();
        assert_eq!((r.u_winding,r.address.needle),(-1,coord(7,0.25)));
        let r=c.from_indices(0,f64::EPSILON/4.0,coord(0,0.0)).unwrap();
        assert_eq!(c.reflect_u(&r),Err(ChartError::Unrepresentable));
        let r=c.from_indices(3,0.123456789,coord(2,0.5)).unwrap();
        let double=c.reflect_u(&c.reflect_u(&r).unwrap()).unwrap();
        assert_eq!(double.address.needle.index,r.address.needle.index);
        approx(double.address.needle.fraction,r.address.needle.fraction,1e-12);
    }

    #[test]
    fn supplied_mm_conversion_and_nonperiodic_course_endpoint() {
        let c=chart();
        for (u,v) in [(0.0,40.0),(80.0,40.0),(-80.0,40.0),(-1.875,85.0),(1.875,85.0),(160.0,200.0)] {
            let r=c.from_declared_rest_mm(u,v).unwrap();
            let m=c.project(&r).unwrap();
            approx(m.declared_rest_mm[0]+f64::from(m.reference.u_winding)*80.0,u,1e-10);
            approx(m.declared_rest_mm[1],v,1e-10);
        }
        let end=c.from_declared_rest_mm(0.0,200.0).unwrap();
        assert_eq!(end.address.course,coord(16,0.0));
        assert_eq!(c.project(&end).unwrap().canonical_uv,[0.0,1.0]);
        let open=chart_from(&fixture().chart,LegSide::Left,CourseEnd::HalfOpen);
        assert_eq!(open.from_declared_rest_mm(0.0,200.0),Err(ChartError::InvalidCoordinate));
        assert_eq!(open.from_indices(0,0.0,coord(16,0.0)),Err(ChartError::InvalidCoordinate));
        for k in [39.99,200.01,360.0,f64::NAN] {
            assert_eq!(c.from_declared_rest_mm(0.0,k),Err(ChartError::InvalidCoordinate));
        }
        assert_eq!(c.from_indices(0,0.0,coord(16,0.01)),Err(ChartError::InvalidCoordinate));
        let zero=c.from_indices(0,-0.0,coord(0,-0.0)).unwrap();
        assert_eq!(zero.address.needle.fraction.to_bits(),0.0f64.to_bits());
        assert_eq!(zero.address.course.fraction.to_bits(),0.0f64.to_bits());
        let edge=TriangleReference {
            patch:PatchKind::SingleLegRegion,
            corners:[c.from_indices(0,0.0,coord(16,0.0)).unwrap(),
                     c.from_indices(1,0.0,coord(16,0.0)).unwrap(),
                     c.from_indices(0,0.0,coord(15,0.0)).unwrap()],
        };
        assert_eq!(c.lookup(&edge,[0.5,0.5,0.0],UParity::Native).unwrap().reference.address.course,coord(16,0.0));
        assert_eq!(open.lookup(&edge,[0.5,0.5,0.0],UParity::Native),Err(ChartError::InvalidCoordinate));
        assert_eq!(c.lookup(&edge,[0.5,0.5,f64::EPSILON/8.0],UParity::Native),Err(ChartError::Unrepresentable));
    }

    #[test]
    fn projected_endpoint_roundoff_rejects_instead_of_aliasing_interior() {
        let c=chart();
        let subnormal=f64::from_bits(1);
        let tiny_v=f64::EPSILON/64.0;
        assert!(subnormal>0.0 && subnormal/8.0==0.0);
        assert!(subnormal/16.0==0.0);
        assert!(tiny_v/16.0>0.0);
        assert_eq!(40.0+160.0*(tiny_v/16.0),40.0);

        // Distinct failure paths: positive U/V normalized to zero, and
        // positive normalized V with absolute mm rounded to start_mm.
        let invalid=[
            c.from_indices(0,subnormal,coord(0,0.0)).unwrap(),
            c.from_indices(0,0.0,coord(0,subnormal)).unwrap(),
            c.from_indices(0,0.0,coord(0,tiny_v)).unwrap(),
        ];
        let a=c.from_indices(1,0.0,coord(0,0.0)).unwrap();
        let b=c.from_indices(0,0.0,coord(1,0.0)).unwrap();
        for bad in invalid {
            assert_eq!(c.project(&bad),Err(ChartError::Unrepresentable));
            let t=TriangleReference {
                patch:PatchKind::SingleLegRegion,
                corners:[bad,a.clone(),b.clone()],
            };
            // This is a nondegenerate triangle. Only the exact vertex's
            // projection fails; a normal interior query must still work.
            assert_eq!(c.lookup(&t,[1.0,0.0,0.0],UParity::Native),Err(ChartError::Unrepresentable));
            assert!(c.lookup(&t,[0.5,0.25,0.25],UParity::Native).is_ok());
        }

        // Independently exercise the mm multiplication underflow guard even
        // when normalized U is representably positive.
        let mut small=c.rest();
        small.dimensions.circumference_mm=1e-300;
        let small=StitchChart::try_new(c.identity.clone(),c.rest_pattern.clone(),small,CourseEnd::Closed).unwrap();
        let tiny_u=8e-100;
        assert!(tiny_u/8.0>0.0);
        assert_eq!(1e-300*(tiny_u/8.0),0.0);
        let bad=small.from_indices(0,tiny_u,coord(0,0.0)).unwrap();
        assert_eq!(small.project(&bad),Err(ChartError::Unrepresentable));
        let t=TriangleReference {
            patch:PatchKind::SingleLegRegion,
            corners:[bad,small.from_indices(1,0.0,coord(0,0.0)).unwrap(),
                     small.from_indices(0,0.0,coord(1,0.0)).unwrap()],
        };
        assert_eq!(small.lookup(&t,[1.0,0.0,0.0],UParity::Native),Err(ChartError::Unrepresentable));
        assert!(small.lookup(&t,[0.5,0.25,0.25],UParity::Native).is_ok());

        // True seam/start/closed end and ordinary nonzero interior readbacks
        // retain their original values. A rounded false upper end rejects.
        let zero=c.from_indices(8,0.0,coord(0,0.0)).unwrap();
        let got=c.project(&zero).unwrap();
        assert_eq!(got.canonical_uv,[0.0,0.0]);
        assert_eq!(got.declared_rest_mm,[0.0,40.0]);
        assert_eq!(got.reference.u_winding,1);
        assert_eq!(c.project(&c.from_indices(0,0.0,coord(16,0.0)).unwrap()).unwrap().declared_rest_mm,[0.0,200.0]);
        let interior=c.project(&c.from_indices(0,0.25,coord(0,0.25)).unwrap()).unwrap();
        assert_eq!(interior.canonical_uv,[0.03125,0.015625]);
        assert_eq!(interior.declared_rest_mm,[2.5,42.5]);
        let almost_one=1.0-f64::EPSILON/2.0;
        assert_eq!(c.project(&c.from_indices(7,almost_one,coord(0,0.0)).unwrap()),Err(ChartError::Unrepresentable));
        assert_eq!(c.project(&c.from_indices(0,0.0,coord(15,almost_one)).unwrap()),Err(ChartError::Unrepresentable));
    }

    #[test]
    fn identity_counts_region_and_unsupported_patch_fail_closed() {
        let c=chart(); let t=triangle(&c); let b=[0.125,0.625,0.25];
        let mut variants=Vec::<(TriangleReference,ChartError)>::new();
        for kind in [PatchKind::SharedCrotch,PatchKind::ToeHardJoin,PatchKind::Unknown] {
            let mut bad=t.clone(); bad.patch=kind;
            variants.push((bad,ChartError::UnsupportedPatch));
        }
        let mut bad=t.clone(); bad.corners[1].address.chart.side=LegSide::Right; variants.push((bad,ChartError::IdentityMismatch));
        let mut bad=t.clone(); bad.corners[1].address.chart.piece_id="piece:other".into(); variants.push((bad,ChartError::IdentityMismatch));
        let mut bad=t.clone(); bad.corners[1].address.chart.chart_id="chart:other".into(); variants.push((bad,ChartError::IdentityMismatch));
        let mut bad=t.clone(); bad.corners[1].address.chart.region=Region::Ankle; variants.push((bad,ChartError::IdentityMismatch));
        let mut bad=t.clone(); bad.corners[1].address.chart.mapping_version=6; variants.push((bad,ChartError::IdentityMismatch));
        let mut bad=t.clone(); bad.corners[1].address.schema_version=2; variants.push((bad,ChartError::IdentityMismatch));
        let mut bad=t.clone(); bad.corners[1].address.rest_pattern.revision=2; variants.push((bad,ChartError::IdentityMismatch));
        let mut bad=t.clone(); bad.corners[1].address.needle_count=9; variants.push((bad,ChartError::CountMismatch));
        let mut bad=t.clone(); bad.corners[1].address.course_count=15; variants.push((bad,ChartError::CountMismatch));
        let mut bad=t.clone(); bad.corners[0].address.needle=coord(8,0.0); variants.push((bad,ChartError::InvalidCoordinate));
        let mut bad=t.clone(); bad.corners[0].address.needle.fraction = -0.0; variants.push((bad,ChartError::InvalidCoordinate));
        let mut bad=t.clone(); bad.corners[0].address.course=coord(17,0.0); variants.push((bad,ChartError::InvalidCoordinate));
        for (bad,reason) in variants {
            assert_eq!(c.lookup(&bad,b,UParity::Native),Err(reason));
            assert_eq!(c.resolve(Some(&bad),b,UParity::Native,Some([0.2,0.4])),
                MappingOutcome::LegacyUvOnly {reason,legacy_uv:[0.2,0.4]});
        }
        assert_eq!(c.resolve(None,b,UParity::Native,Some([0.2,0.4])),
            MappingOutcome::LegacyUvOnly {reason:ChartError::MissingReference,legacy_uv:[0.2,0.4]});
        assert_eq!(c.resolve(None,b,UParity::Native,Some([f64::NAN,0.4])),
            MappingOutcome::Unmapped {reason:ChartError::MissingReference});
        assert_eq!(c.resolve(None,b,UParity::Native,None),
            MappingOutcome::Unmapped {reason:ChartError::MissingReference});
        assert!(matches!(c.resolve(Some(&t),b,UParity::Native,Some([0.2,0.4])),MappingOutcome::Mapped{..}));
    }

    #[test]
    fn reference_degeneracy_multi_turn_and_off_surface_reject() {
        let c=chart(); let t=triangle(&c); let b=[0.125,0.625,0.25];
        let mut bad=t.clone();
        bad.corners[2].address.course=coord(4,0.0);
        assert_eq!(c.lookup(&bad,b,UParity::Native),Err(ChartError::DegenerateReference));
        let mut bad=t.clone(); bad.corners[2]=bad.corners[0].clone();
        assert_eq!(c.lookup(&bad,b,UParity::Native),Err(ChartError::DegenerateReference));
        let mut bad=t.clone(); bad.corners[1].u_winding+=2;
        assert_eq!(c.lookup(&bad,b,UParity::Native),Err(ChartError::MultiTurnTriangle));
        for bad in [[-0.01,0.5,0.51],[0.0,0.2,0.3],[1.01,0.0,0.0],[f64::NAN,0.5,0.5]] {
            assert_eq!(c.lookup(&t,bad,UParity::Native),Err(ChartError::InvalidWeights));
        }
        let flat=[[0.0,0.0,0.0],[1.0,0.0,0.0],[0.0,1.0,0.0]];
        assert_eq!(c.lookup_surface(&t,flat,[0.2,0.2,0.001],UParity::Native),Err(ChartError::OffSurface));
        assert_eq!(c.lookup_surface(&t,flat,[0.75,0.75,0.0],UParity::Native),Err(ChartError::OutsideSurface));
        assert_eq!(c.lookup_surface(&t,[flat[0],flat[1],[2.0,0.0,0.0]],[0.2,0.0,0.0],UParity::Native),Err(ChartError::DegenerateSurface));
        assert_eq!(c.lookup_surface(&t,[flat[0],flat[1],[2.0,1e-12,0.0]],[0.2,0.0,0.0],UParity::Native),Err(ChartError::DegenerateSurface));
        assert_eq!(c.lookup_surface(&t,flat,[0.0,f64::INFINITY,0.0],UParity::Native),Err(ChartError::InvalidSurface));
        assert_eq!(c.lookup_surface(&t,[[-f64::MAX,0.0,0.0],[f64::MAX,0.0,0.0],flat[2]],flat[2],UParity::Native),Err(ChartError::InvalidSurface));
    }

    #[test]
    fn chart_bounds_and_explicit_region_side_are_not_inferred() {
        let c=chart();
        let right=chart_from(&fixture().chart,LegSide::Right,CourseEnd::Closed);
        let b=[0.125,0.625,0.25];
        let left_t=triangle(&c); let right_t=triangle(&right);
        let lhs=c.lookup(&left_t,b,UParity::Native).unwrap();
        let rhs=right.lookup(&right_t,b,UParity::Native).unwrap();
        assert_eq!(lhs.canonical_uv,rhs.canonical_uv);
        assert_ne!(lhs.reference.address,rhs.reference.address);
        assert_eq!(c.lookup(&right_t,b,UParity::Native),Err(ChartError::IdentityMismatch));

        for f in [-1.0,1.0,f64::NAN,f64::INFINITY] {
            assert_eq!(c.from_indices(0,f,coord(0,0.0)),Err(ChartError::InvalidCoordinate));
            assert_eq!(c.from_indices(0,0.0,coord(0,f)),Err(ChartError::InvalidCoordinate));
        }
        for count in [i64::MIN,i64::MAX,(i64::from(MAX_WINDING)+1)*8] {
            assert_eq!(c.from_indices(count,0.0,coord(0,0.0)),Err(ChartError::InvalidCoordinate));
        }
        let new=|id,rest|StitchChart::try_new(id,c.rest_pattern.clone(),rest,CourseEnd::Closed);
        let mut id=c.identity.clone(); id.mapping_version=0;
        assert_eq!(new(id,c.rest()),Err(ChartError::InvalidChart));
        let mut id=c.identity.clone(); id.chart_id="".into();
        assert_eq!(new(id,c.rest()),Err(ChartError::InvalidChart));
        let mut rest=c.rest(); rest.dimensions.region=Region::Foot;
        assert_eq!(new(c.identity.clone(),rest),Err(ChartError::InvalidChart));
        let mut rest=c.rest(); rest.needles=NonZeroU32::new(MAX_COUNT+1).unwrap();
        assert_eq!(new(c.identity.clone(),rest),Err(ChartError::InvalidChart));
        let mut rest=c.rest(); rest.dimensions.start_mm = -1.0;
        assert_eq!(new(c.identity.clone(),rest),Err(ChartError::InvalidChart));
        let mut rest=c.rest(); rest.dimensions.length_mm=f64::NAN;
        assert_eq!(new(c.identity.clone(),rest),Err(ChartError::InvalidChart));
        let mut rest=c.rest(); rest.dimensions.circumference_mm=f64::INFINITY;
        assert_eq!(new(c.identity.clone(),rest),Err(ChartError::InvalidChart));
        let mut rest=c.rest(); rest.dimensions.start_mm=1e20; rest.dimensions.length_mm=1.0;
        assert_eq!(new(c.identity.clone(),rest),Err(ChartError::InvalidChart));
        // Boundary ownership is explicit. A new region starts at its own
        // course zero even at the predecessor's same absolute axial mm.
        let mut id=c.identity.clone(); id.region=Region::Knee; id.chart_id="chart:knee".into();
        let mut rest=c.rest(); rest.dimensions.region=Region::Knee; rest.dimensions.start_mm=200.0;
        let next=new(id,rest).unwrap();
        let end=c.from_declared_rest_mm(0.0,200.0).unwrap();
        let start=next.from_declared_rest_mm(0.0,200.0).unwrap();
        assert_eq!(c.project(&end).unwrap().declared_rest_mm,next.project(&start).unwrap().declared_rest_mm);
        assert_ne!(end.address,start.address);
        assert_eq!(next.project(&end),Err(ChartError::IdentityMismatch));
    }

    #[test]
    fn explicit_status_serialization_cannot_imply_stitch_from_legacy_uv() {
        let c=chart();
        let t=triangle(&c);
        let b=[0.125,0.625,0.25];
        let valid=serde_json::to_value(c.resolve(Some(&t),b,UParity::Native,None)).unwrap();
        assert_eq!(valid["status"],"mapped");
        let addr=&valid["sample"]["reference"]["address"];
        assert_eq!(addr["schema_version"],1);
        assert_eq!(addr["chart"]["piece_id"],"piece:fixture");
        assert_eq!(addr["chart"]["chart_id"],"chart:calf");
        assert_eq!(addr["chart"]["side"],"left");
        assert_eq!(addr["chart"]["region"],"calf");
        assert_eq!(addr["chart"]["mapping_version"],7);
        assert_eq!(addr["needle_count"],8);
        assert_eq!(addr["course_count"],16);
        let legacy=serde_json::to_value(c.resolve(None,b,UParity::Native,Some([0.2,0.4]))).unwrap();
        assert_eq!(legacy["status"],"legacy_uv_only");
        assert_eq!(legacy["reason"],"missing_reference");
        assert_eq!(legacy["legacy_uv"],serde_json::json!([0.2,0.4]));
        assert!(legacy.get("sample").is_none());
    }
}
