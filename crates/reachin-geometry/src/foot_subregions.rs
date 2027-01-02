//! Foot-local subregion classification and wrap-start cut provenance (#117B).
//!
//! Operates strictly in `#117` [`LocalFootFrame`] coordinates using
//! [`ForefootTransition`] and [`DistalPeak`] witnesses without relying on
//! global world axes or fixed vertex indices. Diagnostic only: does not modify
//! input meshes, replace existing closed-toe or open-toe generators, authorize
//! a garment cut on its own, or claim anatomical joint/pressure calibration.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use serde::{Serialize, Serializer};

use crate::GeneratedMesh;
use crate::foot_frame::{
    CutLoop, DiagnosticInputError, DistalPeak, FeetObservation, FootFallback, FootObservation,
    FootSide, ForefootTransition, LocalFootFrame, NeutralBodyFrame, TransitionEvidence,
    diagnose_neutral_feet,
};

type Vec3 = [f64; 3];
type Edge = (u32, u32);

const MAX_VERTICES: usize = 250_000;
const MAX_TRIANGLES: usize = 500_000;
const MAX_SECTION_EDGES: usize = 1024;
// Match the #117A distal silhouette witness limit. This also bounds each
// face's peak and span-band scans for a caller-supplied observation.
const MAX_DISTAL_PEAKS: usize = 5;
// #117A accepts referenced body-local coordinates within ±100 m. Even
// after recentering and rotating those coordinates, 1 km is conservative;
// this is a numeric bound, not an anatomical or calibration threshold.
const MAX_LOCAL_COORDINATE_M: f64 = 1_000.0;

/// Schema version for serialized [`FeetSubregionDiagnostic`] payloads.
pub const FOOT_SUBREGIONS_SCHEMA_VERSION: u32 = 1;

/// Explicit provenance tag stating that subregion boundaries and thresholds are
/// uncalibrated engineering diagnostics, not physical or anatomical calibration.
pub const CALIBRATION_STATUS: &str = "uncalibrated_diagnostic_only";

/// Foot-local diagnostic subregion label assigned per triangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FootSubregion {
    Forefoot,
    CutRing,
    ToePeak,
    ToeDorsal,
    ToePlantar,
    ToeMedialMargin,
    ToeLateralMargin,
    InterToeSpan,
    Unclassified,
}

impl FootSubregion {
    pub const ALL: [Self; 9] = [
        Self::Forefoot,
        Self::CutRing,
        Self::ToePeak,
        Self::ToeDorsal,
        Self::ToePlantar,
        Self::ToeMedialMargin,
        Self::ToeLateralMargin,
        Self::InterToeSpan,
        Self::Unclassified,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Forefoot => "forefoot",
            Self::CutRing => "cut_ring",
            Self::ToePeak => "toe_peak",
            Self::ToeDorsal => "toe_dorsal",
            Self::ToePlantar => "toe_plantar",
            Self::ToeMedialMargin => "toe_medial_margin",
            Self::ToeLateralMargin => "toe_lateral_margin",
            Self::InterToeSpan => "inter_toe_span",
            Self::Unclassified => "unclassified",
        }
    }

    pub const fn is_distal_toe(self) -> bool {
        matches!(
            self,
            Self::ToePeak
                | Self::ToeDorsal
                | Self::ToePlantar
                | Self::ToeMedialMargin
                | Self::ToeLateralMargin
                | Self::InterToeSpan
        )
    }
}

/// Serializable mirror of `#117A` [`LocalFootFrame`] for downstream JSON consumers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalFootFrameSummary {
    pub ankle_band_center_m: Vec3,
    pub forward: Vec3,
    pub lateral: Vec3,
    pub medial: Vec3,
    pub up: Vec3,
    pub heel_band_center_m: Vec3,
    pub plantar_band_center_m: Vec3,
    pub heel_s_m: f64,
    pub toe_s_m: f64,
    pub foot_length_m: f64,
    pub axis_variance_ratio: f64,
}

impl LocalFootFrameSummary {
    fn from_frame(f: &LocalFootFrame) -> Self {
        Self {
            ankle_band_center_m: f.ankle_band_center_m,
            forward: f.forward,
            lateral: f.lateral,
            medial: f.medial,
            up: f.up,
            heel_band_center_m: f.heel_band_center_m,
            plantar_band_center_m: f.plantar_band_center_m,
            heel_s_m: f.heel_s_m,
            toe_s_m: f.toe_s_m,
            foot_length_m: f.toe_s_m - f.heel_s_m,
            axis_variance_ratio: f.axis_variance_ratio,
        }
    }
}

/// Origin of the wrap-start body reference, never a garment topology claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WrapStartSource {
    /// The body mesh's section connectivity was independently checked.
    NeutralBodyMesh,
    /// The supplied observation's ring was checked, without access to its body mesh.
    BodyObservation,
}

/// Validated body reference ring in foot-local and world metres.
/// Even for a closed-toe garment this is not the garment's own seam.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WrapStartSpec {
    pub source: WrapStartSource,
    pub s_cut_m: f64,
    pub s_fraction: f64,
    pub s_interval_m: [f64; 2],
    #[serde(serialize_with = "serialize_transition_evidence")]
    pub evidence: TransitionEvidence,
    /// Non-repeating ordered closed cycle in world metres.
    pub ring_world_m: Vec<Vec3>,
    /// Same ordered closed cycle in foot-local `(lateral, up, forward)` metres.
    pub ring_local_m: Vec<Vec3>,
    pub width_m: f64,
    pub height_m: f64,
    pub perimeter_m: f64,
    pub area_m2: f64,
    /// Body reference's axial plane residual; includes body-mesh shared-edge mismatch
    /// only for `NeutralBodyMesh`. Does not measure a garment seam.
    pub closure_error_m: f64,
    pub max_edge_length_m: f64,
    pub is_simple_closed_ring: bool,
}

/// Distal peak witness ordered medial-to-lateral along `LocalFootFrame::lateral`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PeakWitnessSummary {
    pub witness_world_m: Vec3,
    pub witness_local_m: Vec3,
    pub prominence_fraction: f64,
}

/// Lateral span band between two adjacent distal peak witnesses distal to the transition.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InterToeBandSpec {
    pub medial_peak_index: usize,
    pub lateral_peak_index: usize,
    pub u_min_m: f64,
    pub u_max_m: f64,
    pub s_start_m: f64,
    pub chord_world_m: [Vec3; 2],
    pub chord_local_m: [Vec3; 2],
    pub chord_length_m: f64,
}

/// Per-subregion face count, surface area, and foot-local bounding summary.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SubregionStats {
    pub face_count: usize,
    pub area_m2: f64,
    pub local_bounds_min_m: Option<Vec3>,
    pub local_bounds_max_m: Option<Vec3>,
    pub area_centroid_local_m: Option<Vec3>,
}

/// Per-side subregion classification and wrap-start cut provenance report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootSubregionReport {
    #[serde(serialize_with = "serialize_side")]
    pub side: FootSide,
    #[serde(serialize_with = "serialize_fallback")]
    pub fallback: Option<FootFallback>,
    pub confidence: f64,
    pub frame: Option<LocalFootFrameSummary>,
    pub wrap_start: Option<WrapStartSpec>,
    pub forefoot_start_s_m: Option<f64>,
    pub peaks: Vec<PeakWitnessSummary>,
    pub inter_toe_bands: Vec<InterToeBandSpec>,
    pub subregion_stats: BTreeMap<FootSubregion, SubregionStats>,
    /// One [`FootSubregion`] label per input triangle in exact input triangle order.
    pub face_labels: Vec<FootSubregion>,
}

impl FootSubregionReport {
    pub fn face_count(&self, region: FootSubregion) -> usize {
        self.subregion_stats.get(&region).map_or(0, |s| s.face_count)
    }

    pub fn area_m2(&self, region: FootSubregion) -> f64 {
        self.subregion_stats.get(&region).map_or(0.0, |s| s.area_m2)
    }

    pub fn classified_face_count(&self) -> usize {
        self.face_labels.iter().filter(|&&r| r != FootSubregion::Unclassified).count()
    }
}

/// Bilateral foot subregion diagnostic report consumable by `#118` and `#121`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeetSubregionDiagnostic {
    pub schema_version: u32,
    pub calibration_status: &'static str,
    pub open_toe: bool,
    pub triangle_count: usize,
    pub left: FootSubregionReport,
    pub right: FootSubregionReport,
}

/// Classify a neutral lower-body triangle mesh into foot-local subregions and
/// validate bilateral wrap-start cut-ring provenance. Fails closed per side on
/// any `#117` fallback or invalid cut ring without modifying input geometry.
pub fn classify_neutral_foot_subregions(
    positions_m: &[Vec3],
    triangles: &[[u32; 3]],
    frame: NeutralBodyFrame,
) -> Result<FeetSubregionDiagnostic, DiagnosticInputError> {
    let observed = diagnose_neutral_feet(positions_m, triangles, frame)?;
    let body = BodySpace::new(positions_m, triangles, frame)?;
    Ok(FeetSubregionDiagnostic {
        schema_version: FOOT_SUBREGIONS_SCHEMA_VERSION,
        calibration_status: CALIBRATION_STATUS,
        open_toe: false,
        triangle_count: triangles.len(),
        left: classify_neutral_side(&body, &observed.left),
        right: classify_neutral_side(&body, &observed.right),
    })
}

/// Classify a registered stocking garment mesh (any LOD) in `#117` foot-local
/// coordinates without altering topology. Preserves `open_toe` semantics (no
/// invented `ToePeak`/`InterToeSpan` or closed `WrapStartSpec`) and fails closed
/// whenever a side has `fallback.is_some()` or invalid frame/section witnesses.
/// A closed-toe report's `wrap_start` remains the supplied body reference. The
/// garment need not have a closed cycle at that plane; this API does not test it.
pub fn classify_garment_foot_subregions(
    garment_mesh: &GeneratedMesh,
    open_toe: bool,
    body_observation: &FeetObservation,
) -> Result<FeetSubregionDiagnostic, DiagnosticInputError> {
    if garment_mesh.vertices.len() > MAX_VERTICES {
        return Err(DiagnosticInputError::ResourceLimit);
    }
    let (tris, leftover) = garment_mesh.indices.as_chunks::<3>();
    if !leftover.is_empty() || garment_mesh.vertices.is_empty() || tris.is_empty() {
        return Err(DiagnosticInputError::InvalidMesh);
    }
    if tris.len() > MAX_TRIANGLES {
        return Err(DiagnosticInputError::ResourceLimit);
    }
    let pos: Vec<Vec3> = garment_mesh.vertices.iter().map(|v| v.position.map(f64::from)).collect();
    if pos.iter().any(|&p| !DVec3::from(p).is_finite())
        || tris.iter().flatten().any(|&i| i as usize >= pos.len())
    {
        return Err(DiagnosticInputError::InvalidMesh);
    }
    Ok(FeetSubregionDiagnostic {
        schema_version: FOOT_SUBREGIONS_SCHEMA_VERSION,
        calibration_status: CALIBRATION_STATUS,
        open_toe,
        triangle_count: tris.len(),
        left: classify_garment_side(&pos, tris, open_toe, &body_observation.left, FootSide::Left),
        right: classify_garment_side(&pos, tris, open_toe, &body_observation.right, FootSide::Right),
    })
}

struct BodySpace<'a> {
    positions_m: &'a [Vec3],
    body_local: Vec<Vec3>,
    triangles: &'a [[u32; 3]],
    low_limit: f64,
    height: f64,
}

impl<'a> BodySpace<'a> {
    fn new(
        positions_m: &'a [Vec3],
        triangles: &'a [[u32; 3]],
        frame: NeutralBodyFrame,
    ) -> Result<Self, DiagnosticInputError> {
        let origin = DVec3::from(frame.sagittal_origin_m);
        let up = unit_vec(frame.up).ok_or(DiagnosticInputError::InvalidFrame)?;
        let left0 = unit_vec(frame.toward_left).ok_or(DiagnosticInputError::InvalidFrame)?;
        let left = unit_vec((left0 - up * up.dot(left0)).to_array())
            .ok_or(DiagnosticInputError::InvalidFrame)?;
        let fwd = left.cross(up);
        let mut used = vec![false; positions_m.len()];
        for &idx in triangles.iter().flatten() {
            used[idx as usize] = true;
        }
        let body_local: Vec<Vec3> = positions_m
            .iter()
            .map(|&p| {
                let d = DVec3::from(p) - origin;
                [d.dot(left), d.dot(up), d.dot(fwd)]
            })
            .collect();
        let (floor, ceiling) =
            span(body_local.iter().zip(&used).filter_map(|(p, &y)| y.then_some(p[1])));
        let height = ceiling - floor;
        Ok(Self { positions_m, body_local, triangles, low_limit: floor + 0.09 * height, height })
    }

    fn in_foot_band(&self, side: FootSide, tri: [u32; 3]) -> bool {
        let sign = if side == FootSide::Left { 1.0 } else { -1.0 };
        let p = tri.map(|i| self.body_local[i as usize]);
        p.iter().all(|q| sign * q[0] > 0.003 * self.height) && p.iter().any(|q| q[1] < self.low_limit)
    }
}

struct PreparedFoot<'a> {
    frame: &'a LocalFootFrame,
    wrap_start: WrapStartSpec,
    peaks: Vec<PeakWitnessSummary>,
    inter_toe_bands: Vec<InterToeBandSpec>,
    forefoot_start_s_m: f64,
    distal_len_m: f64,
    s_cut_m: f64,
    u_cut_mid: f64,
    v_cut_mid: f64,
    half_w: f64,
    half_h: f64,
    peak_u_radius: f64,
    peak_s_depth: f64,
    u_gate: [f64; 2],
    v_gate: [f64; 2],
    s_gate_max: f64,
}

fn fail_closed_report(
    side: FootSide,
    fallback: FootFallback,
    frame: Option<&LocalFootFrame>,
    tri_count: usize,
) -> FootSubregionReport {
    let mut subregion_stats: BTreeMap<_, _> =
        FootSubregion::ALL.into_iter().map(|r| (r, SubregionStats::default())).collect();
    if let Some(slot) = subregion_stats.get_mut(&FootSubregion::Unclassified) {
        slot.face_count = tri_count;
    }
    FootSubregionReport {
        side,
        fallback: Some(fallback),
        confidence: 0.0,
        frame: frame.filter(|f| validate_local_frame(f)).map(LocalFootFrameSummary::from_frame),
        wrap_start: None,
        forefoot_start_s_m: None,
        peaks: Vec::new(),
        inter_toe_bands: Vec::new(),
        subregion_stats,
        face_labels: vec![FootSubregion::Unclassified; tri_count],
    }
}

fn prepare_foot<'a>(
    obs: &'a FootObservation,
    mesh_body: Option<(&BodySpace<'_>, FootSide)>,
) -> Result<PreparedFoot<'a>, FootFallback> {
    if let Some(fb) = obs.fallback {
        return Err(fb);
    }
    let frame = obs.frame.as_ref().ok_or(FootFallback::InsufficientSupport)?;
    if !validate_local_frame(frame)
        || !(0.0 < obs.confidence && obs.confidence <= 1.0)
    {
        return Err(FootFallback::AmbiguousAxis);
    }
    let broad = obs.forefoot_section.as_ref().ok_or(FootFallback::NoClosedForefootSection)?;
    let transition =
        obs.transition_candidate.as_ref().ok_or(FootFallback::UnsupportedDistalTransition)?;
    if !(2..=MAX_DISTAL_PEAKS).contains(&obs.distal_peak_candidates.len()) {
        return Err(FootFallback::UnresolvedDistalPeaks);
    }
    let mut wrap_start =
        build_wrap_start_spec(frame, transition).ok_or(FootFallback::NoClosedForefootSection)?;
    let foot_len = frame.toe_s_m - frame.heel_s_m;
    if !(5..=MAX_SECTION_EDGES).contains(&broad.ring_m.len())
        || !(frame.heel_s_m < broad.s_m && broad.s_m <= wrap_start.s_cut_m)
    {
        return Err(FootFallback::NoClosedForefootSection);
    }
    let broad_local: Vec<Vec3> =
        broad.ring_m.iter().map(|&p| frame.local_coordinates_m(p)).collect();
    if broad_local.iter().any(|&q| {
        !bounded_local(q) || (q[2] - broad.s_m).abs() > 1e-9 * foot_len
    }) {
        return Err(FootFallback::NoClosedForefootSection);
    }

    if let Some((body, side)) = mesh_body {
        let seam_err =
            verify_mesh_cut_closure(body, side, frame, wrap_start.s_cut_m, wrap_start.ring_world_m.len())
                .ok_or(FootFallback::NoClosedForefootSection)?;
        wrap_start.closure_error_m = wrap_start.closure_error_m.max(seam_err);
        if !wrap_start.closure_error_m.is_finite() || wrap_start.closure_error_m > 1e-9 * foot_len {
            return Err(FootFallback::NoClosedForefootSection);
        }
        wrap_start.source = WrapStartSource::NeutralBodyMesh;
    }

    let s_cut_m = wrap_start.s_cut_m;
    let distal_len_m = frame.toe_s_m - s_cut_m;
    if !(distal_len_m.is_finite() && distal_len_m > 1e-4) {
        return Err(FootFallback::UnsupportedDistalTransition);
    }
    let peaks = build_sorted_peaks(frame, &obs.distal_peak_candidates)
        .ok_or(FootFallback::UnresolvedDistalPeaks)?;
    let min_gap = peaks
        .windows(2)
        .map(|w| w[1].witness_local_m[0] - w[0].witness_local_m[0])
        .reduce(f64::min)
        .unwrap_or(0.0);
    if peaks.len() < 2 || !(min_gap.is_finite() && min_gap > 1e-4 * foot_len) {
        return Err(FootFallback::UnresolvedDistalPeaks);
    }

    let (u0, u1) = span(wrap_start.ring_local_m.iter().map(|p| p[0]));
    let (v0, v1) = span(wrap_start.ring_local_m.iter().map(|p| p[1]));
    let (half_w, half_h) = (0.5 * (u1 - u0), 0.5 * (v1 - v0));
    if !(half_w > 1e-5 && half_h > 1e-5) {
        return Err(FootFallback::NoClosedForefootSection);
    }
    let peak_u_radius =
        (0.32 * min_gap).clamp(0.08 * (2.0 * half_w), 0.22 * (2.0 * half_w)).min(0.32 * min_gap);
    let s_split_m = transition.s_interval_m[1];
    let inter_toe_bands = peaks
        .windows(2)
        .enumerate()
        .map(|(idx, pair)| InterToeBandSpec {
            medial_peak_index: idx,
            lateral_peak_index: idx + 1,
            u_min_m: pair[0].witness_local_m[0] + peak_u_radius,
            u_max_m: pair[1].witness_local_m[0] - peak_u_radius,
            s_start_m: s_split_m,
            chord_world_m: [pair[0].witness_world_m, pair[1].witness_world_m],
            chord_local_m: [pair[0].witness_local_m, pair[1].witness_local_m],
            chord_length_m: DVec3::from(pair[0].witness_local_m)
                .distance(DVec3::from(pair[1].witness_local_m)),
        })
        .collect();

    let plantar_v = frame.local_coordinates_m(frame.plantar_band_center_m)[1];
    let ring_and_peaks = wrap_start
        .ring_local_m
        .iter()
        .chain(&broad_local)
        .copied()
        .chain(peaks.iter().map(|pk| pk.witness_local_m));
    let (u_min, u_max) = span(ring_and_peaks.clone().map(|p| p[0]));
    let (v_min, v_max) = span(ring_and_peaks.map(|p| p[1]).chain(std::iter::once(plantar_v)));
    let (env_w, env_h) = ((u_max - u_min).max(2.0 * half_w), (v_max - v_min).max(2.0 * half_h));
    let ankle_rise = (-plantar_v).max(env_h);

    Ok(PreparedFoot {
        frame,
        wrap_start,
        peaks,
        inter_toe_bands,
        forefoot_start_s_m: (frame.heel_s_m + 0.45 * foot_len).min(broad.s_m),
        distal_len_m,
        s_cut_m,
        u_cut_mid: 0.5 * (u0 + u1),
        v_cut_mid: 0.5 * (v0 + v1),
        half_w,
        half_h,
        peak_u_radius,
        peak_s_depth: 0.22 * distal_len_m,
        u_gate: [u_min - 0.30 * env_w, u_max + 0.30 * env_w],
        v_gate: [
            v_min - 0.35 * env_h,
            (v_max + 0.75 * env_h).min(plantar_v + 0.80 * ankle_rise),
        ],
        s_gate_max: frame.toe_s_m + 0.25 * foot_len,
    })
}

fn classify_neutral_side(body: &BodySpace<'_>, obs: &FootObservation) -> FootSubregionReport {
    let side = obs.side;
    let prepared = match prepare_foot(obs, Some((body, side))) {
        Ok(p) => p,
        Err(fb) => return fail_closed_report(side, fb, obs.frame.as_ref(), body.triangles.len()),
    };
    classify_triangles(body.positions_m, body.triangles, &prepared, obs.confidence, side, false, |tri, _| {
        body.in_foot_band(side, tri)
    })
}

fn classify_garment_side(
    positions_m: &[Vec3],
    triangles: &[[u32; 3]],
    open_toe: bool,
    obs: &FootObservation,
    side: FootSide,
) -> FootSubregionReport {
    if obs.side != side {
        return fail_closed_report(side, FootFallback::MissingSide, None, triangles.len());
    }
    let prepared = match prepare_foot(obs, None) {
        Ok(p) => p,
        Err(fb) => return fail_closed_report(side, fb, obs.frame.as_ref(), triangles.len()),
    };
    classify_triangles(positions_m, triangles, &prepared, obs.confidence, side, open_toe, |_, q| {
        q.iter().all(|v| v[0] >= prepared.u_gate[0] && v[0] <= prepared.u_gate[1])
            && q.iter().any(|v| v[1] >= prepared.v_gate[0] && v[1] <= prepared.v_gate[1])
            && q.iter().any(|v| v[2] <= prepared.s_gate_max)
    })
}

fn classify_triangles(
    positions_m: &[Vec3],
    triangles: &[[u32; 3]],
    prepared: &PreparedFoot<'_>,
    confidence: f64,
    side: FootSide,
    open_toe: bool,
    in_domain: impl Fn([u32; 3], [Vec3; 3]) -> bool,
) -> FootSubregionReport {
    let frame = prepared.frame;
    let mut face_labels = Vec::with_capacity(triangles.len());
    let mut accum: BTreeMap<_, _> =
        FootSubregion::ALL.into_iter().map(|r| (r, StatsAccum::default())).collect();

    for &tri in triangles {
        let p = tri.map(|i| positions_m[i as usize]);
        let q = p.map(|v| frame.local_coordinates_m(v));
        let centroid =
            ((DVec3::from(q[0]) + DVec3::from(q[1]) + DVec3::from(q[2])) / 3.0).to_array();
        let (label, area) = if q.into_iter().all(bounded_local) && in_domain(tri, q) {
            let raw_n = (DVec3::from(p[1]) - DVec3::from(p[0]))
                .cross(DVec3::from(p[2]) - DVec3::from(p[0]));
            let area = 0.5 * raw_n.length();
            if area.is_finite() && area > 0.0 {
                (classify_single_triangle(prepared, raw_n, q, centroid, open_toe), area)
            } else {
                (FootSubregion::Unclassified, 0.0)
            }
        } else {
            (FootSubregion::Unclassified, 0.0)
        };
        face_labels.push(label);
        if let Some(slot) = accum.get_mut(&label) {
            slot.push(area, q, centroid, label != FootSubregion::Unclassified);
        }
    }

    FootSubregionReport {
        side,
        fallback: None,
        confidence,
        frame: Some(LocalFootFrameSummary::from_frame(frame)),
        // Open-toe garments omit the body wrap-start reference and inter-toe span diagnostics.
        wrap_start: (!open_toe).then(|| prepared.wrap_start.clone()),
        forefoot_start_s_m: Some(prepared.forefoot_start_s_m),
        peaks: if open_toe { Vec::new() } else { prepared.peaks.clone() },
        inter_toe_bands: if open_toe { Vec::new() } else { prepared.inter_toe_bands.clone() },
        subregion_stats: accum.into_iter().map(|(r, a)| (r, a.finish())).collect(),
        face_labels,
    }
}

fn classify_single_triangle(
    prepared: &PreparedFoot<'_>,
    raw_n: DVec3,
    local: [Vec3; 3],
    centroid: Vec3,
    open_toe: bool,
) -> FootSubregion {
    let s_min = local[0][2].min(local[1][2]).min(local[2][2]);
    let s_max = local[0][2].max(local[1][2]).max(local[2][2]);
    let s_cut = prepared.s_cut_m;
    if s_min <= s_cut && s_max >= s_cut {
        return FootSubregion::CutRing;
    }
    if centroid[2] < s_cut {
        return if centroid[2] >= prepared.forefoot_start_s_m {
            FootSubregion::Forefoot
        } else {
            FootSubregion::Unclassified
        };
    }

    // Strictly distal to wrap-start cut plane (`s_min > s_cut`).
    let frame = prepared.frame;
    let u_norm = (centroid[0] - prepared.u_cut_mid) / prepared.half_w;
    let v_norm = (centroid[1] - prepared.v_cut_mid) / prepared.half_h;
    let s_norm = (centroid[2] - s_cut) / prepared.distal_len_m;
    // Aspect-normalized outward normal: invariant under SE(3) and horizontal scaling.
    let n_hat = unit_vec(raw_n.to_array())
        .and_then(|n| {
            unit_vec([
                n.dot(DVec3::from(frame.lateral)) * prepared.half_w,
                n.dot(DVec3::from(frame.up)) * prepared.half_h,
                n.dot(DVec3::from(frame.forward)) * prepared.distal_len_m,
            ])
        })
        .or_else(|| unit_vec([u_norm, v_norm, s_norm]))
        .unwrap_or(DVec3::Y);

    if !open_toe {
        let near_peak = prepared.peaks.iter().any(|pk| {
            let s_tip = pk.witness_local_m[2];
            (centroid[0] - pk.witness_local_m[0]).abs() <= prepared.peak_u_radius
                && (centroid[2] >= s_tip - 0.12 * prepared.distal_len_m
                    || (centroid[2] >= s_tip - prepared.peak_s_depth && n_hat.z >= 0.25))
        });
        if near_peak {
            return FootSubregion::ToePeak;
        }
        if prepared.inter_toe_bands.iter().any(|b| {
            centroid[2] >= b.s_start_m && centroid[0] >= b.u_min_m && centroid[0] <= b.u_max_m
        }) {
            return FootSubregion::InterToeSpan;
        }
    }

    // Peripheral margins guarded by lateral side so inner cleft walls stay distinct.
    if u_norm < -0.35
        && ((n_hat.x <= -0.50 && n_hat.x.abs() >= n_hat.y.abs())
            || (u_norm <= -0.78 && n_hat.x < -0.15))
    {
        return FootSubregion::ToeMedialMargin;
    }
    if u_norm > 0.35
        && ((n_hat.x >= 0.50 && n_hat.x.abs() >= n_hat.y.abs())
            || (u_norm >= 0.78 && n_hat.x > 0.15))
    {
        return FootSubregion::ToeLateralMargin;
    }
    if n_hat.y > 1e-6 || (n_hat.y.abs() <= 1e-6 && v_norm >= 0.0) {
        FootSubregion::ToeDorsal
    } else {
        FootSubregion::ToePlantar
    }
}

#[derive(Default)]
struct StatsAccum {
    face_count: usize,
    area_m2: f64,
    bounds_min: Option<DVec3>,
    bounds_max: Option<DVec3>,
    weighted_centroid: DVec3,
    has_bounds: bool,
}

impl StatsAccum {
    fn push(&mut self, area: f64, verts_local: [Vec3; 3], centroid_local: Vec3, classified: bool) {
        self.face_count += 1;
        if classified {
            self.area_m2 += area;
            self.weighted_centroid += DVec3::from(centroid_local) * area;
            for q in verts_local.map(DVec3::from) {
                self.bounds_min = Some(self.bounds_min.map_or(q, |c| c.min(q)));
                self.bounds_max = Some(self.bounds_max.map_or(q, |c| c.max(q)));
            }
            self.has_bounds = true;
        }
    }

    fn finish(self) -> SubregionStats {
        SubregionStats {
            face_count: self.face_count,
            area_m2: self.area_m2,
            local_bounds_min_m: self.bounds_min.map(|v| v.to_array()),
            local_bounds_max_m: self.bounds_max.map(|v| v.to_array()),
            area_centroid_local_m: (self.has_bounds && self.area_m2 > 0.0)
                .then(|| (self.weighted_centroid / self.area_m2).to_array()),
        }
    }
}

fn validate_local_frame(f: &LocalFootFrame) -> bool {
    let vecs = [
        f.ankle_band_center_m,
        f.forward,
        f.lateral,
        f.medial,
        f.up,
        f.heel_band_center_m,
        f.plantar_band_center_m,
    ];
    if vecs.iter().any(|&v| !DVec3::from(v).is_finite())
        || !bounded_local([f.heel_s_m, f.toe_s_m, f.toe_s_m - f.heel_s_m])
        || !f.axis_variance_ratio.is_finite()
        || f.toe_s_m - f.heel_s_m <= 1e-4
    {
        return false;
    }
    let [fwd, lat, med, up] = [f.forward, f.lateral, f.medial, f.up].map(DVec3::from);
    [fwd, lat, med, up].iter().all(|v| (v.length() - 1.0).abs() < 1e-6)
        && fwd.dot(up).abs() < 1e-6
        && lat.dot(up).abs() < 1e-6
        && fwd.dot(lat).abs() < 1e-6
        && lat.dot(med) < -1.0 + 1e-6
        && bounded_local(f.local_coordinates_m(f.heel_band_center_m))
        && bounded_local(f.local_coordinates_m(f.plantar_band_center_m))
}

fn bounded_local(p: Vec3) -> bool {
    p.into_iter().all(|v| v.is_finite() && v.abs() <= MAX_LOCAL_COORDINATE_M)
}

fn build_wrap_start_spec(
    frame: &LocalFootFrame,
    transition: &ForefootTransition,
) -> Option<WrapStartSpec> {
    let section: &CutLoop = &transition.candidate_section;
    let foot_len = frame.toe_s_m - frame.heel_s_m;
    let [s_lower, s_upper] = transition.s_interval_m;
    // #117A measures a bracket from the candidate closed section to the next
    // supported transition section; the candidate is exactly the lower endpoint.
    if !(5..=MAX_SECTION_EDGES).contains(&section.ring_m.len())
        || !section.area_m2.is_finite()
        || section.area_m2 <= 0.0
        || !(frame.heel_s_m < section.s_m
            && section.s_m == s_lower
            && s_lower < s_upper
            && s_upper < frame.toe_s_m)
        || !(0.0..=1.0).contains(&transition.width_drop_fraction)
    {
        return None;
    }
    let ring_local_m: Vec<Vec3> =
        section.ring_m.iter().map(|&p| frame.local_coordinates_m(p)).collect();
    if ring_local_m.iter().any(|&q| !bounded_local(q)) {
        return None;
    }
    let plane_dev = ring_local_m.iter().map(|q| (q[2] - section.s_m).abs()).fold(0.0_f64, f64::max);
    let flat: Vec<[f64; 2]> = ring_local_m.iter().map(|q| [q[0], q[1]]).collect();
    let area_m2 = polygon_area(&flat).abs();
    if !area_m2.is_finite()
        || area_m2 < 0.00005 * foot_len * foot_len
        || (area_m2 - section.area_m2).abs() > 1e-5 * foot_len * foot_len
        || !simple_ring(&flat, foot_len)
        || plane_dev > 1e-9 * foot_len
    {
        return None;
    }
    let (mut perimeter_m, mut max_edge_length_m) = (0.0, 0.0_f64);
    for i in 0..ring_local_m.len() {
        let len = DVec3::from(ring_local_m[i])
            .distance(DVec3::from(ring_local_m[(i + 1) % ring_local_m.len()]));
        if !len.is_finite() || len <= 1e-9 * foot_len {
            return None;
        }
        perimeter_m += len;
        max_edge_length_m = max_edge_length_m.max(len);
    }
    let (u0, u1) = span(flat.iter().map(|p| p[0]));
    let (v0, v1) = span(flat.iter().map(|p| p[1]));
    Some(WrapStartSpec {
        source: WrapStartSource::BodyObservation,
        s_cut_m: section.s_m,
        s_fraction: (section.s_m - frame.heel_s_m) / foot_len,
        s_interval_m: transition.s_interval_m,
        evidence: transition.evidence,
        ring_world_m: section.ring_m.clone(),
        ring_local_m,
        width_m: u1 - u0,
        height_m: v1 - v0,
        perimeter_m,
        area_m2,
        closure_error_m: plane_dev,
        max_edge_length_m,
        is_simple_closed_ring: true,
    })
}

fn verify_mesh_cut_closure(
    body: &BodySpace<'_>,
    side: FootSide,
    frame: &LocalFootFrame,
    s_cut_m: f64,
    expected_ring_len: usize,
) -> Option<f64> {
    let foot_len = frame.toe_s_m - frame.heel_s_m;
    let mut locations = BTreeMap::<Edge, DVec3>::new();
    let mut adjacency = BTreeMap::<Edge, Vec<Edge>>::new();
    let mut segments = BTreeSet::new();
    let mut max_seam_err = 0.0_f64;

    for &tri in body.triangles {
        if !body.in_foot_band(side, tri) {
            continue;
        }
        let world_p = tri.map(|i| body.positions_m[i as usize]);
        let body_p = tri.map(|i| body.body_local[i as usize]);
        let axial = world_p.map(|q| frame.local_coordinates_m(q)[2] - s_cut_m);
        if axial.iter().all(|&v| v < 0.0) || axial.iter().all(|&v| v > 0.0) {
            continue;
        }
        if body_p.iter().zip(axial).any(|(q, v)| q[1] < body.low_limit && v.abs() < 1e-9 * foot_len) {
            return None;
        }
        let mut hits = Vec::with_capacity(2);
        for i in 0..3 {
            let j = (i + 1) % 3;
            if (axial[i] < 0.0) == (axial[j] < 0.0) {
                continue;
            }
            let (a, b) = ordered(tri[i], tri[j]);
            let (a_w, b_w) = (DVec3::from(body.positions_m[a as usize]), DVec3::from(body.positions_m[b as usize]));
            let (a_s, b_s) = (
                frame.local_coordinates_m(a_w.to_array())[2],
                frame.local_coordinates_m(b_w.to_array())[2],
            );
            let t = (s_cut_m - a_s) / (b_s - a_s);
            let q_y = body.body_local[a as usize][1]
                + (body.body_local[b as usize][1] - body.body_local[a as usize][1]) * t;
            if q_y < body.low_limit {
                hits.push(((a, b), a_w + (b_w - a_w) * t));
            }
        }
        if hits.is_empty() {
            continue;
        }
        let [(a, p), (b, q)] = hits.as_slice() else {
            return None;
        };
        if a == b || !segments.insert(ordered(*a, *b)) || segments.len() > MAX_SECTION_EDGES {
            return None;
        }
        adjacency.entry(*a).or_default().push(*b);
        adjacency.entry(*b).or_default().push(*a);
        for &(edge, pt) in &[(a, p), (b, q)] {
            if let Some(prev) = locations.insert(*edge, *pt) {
                max_seam_err = max_seam_err.max(prev.distance(*pt));
            }
        }
    }
    if adjacency.len() < 8
        || adjacency.len() != expected_ring_len
        || adjacency.values().any(|v| v.len() != 2)
    {
        return None;
    }
    let start = *adjacency.keys().next()?;
    let (mut visited, mut prior, mut current) = (BTreeSet::new(), start, start);
    loop {
        if !visited.insert(current) {
            return None;
        }
        let links = &adjacency[&current];
        let next = if links[0] == prior { links[1] } else { links[0] };
        if next == start {
            break;
        }
        (prior, current) = (current, next);
    }
    (visited.len() == adjacency.len()).then_some(max_seam_err)
}

fn build_sorted_peaks(
    frame: &LocalFootFrame,
    candidates: &[DistalPeak],
) -> Option<Vec<PeakWitnessSummary>> {
    let mut peaks = Vec::with_capacity(candidates.len());
    for c in candidates {
        if !DVec3::from(c.surface_witness_m).is_finite()
            || !c.prominence_fraction.is_finite()
            || c.prominence_fraction <= 0.0
        {
            return None;
        }
        let local = frame.local_coordinates_m(c.surface_witness_m);
        if !bounded_local(local) {
            return None;
        }
        peaks.push(PeakWitnessSummary {
            witness_world_m: c.surface_witness_m,
            witness_local_m: local,
            prominence_fraction: c.prominence_fraction,
        });
    }
    peaks.sort_by(|a, b| {
        a.witness_local_m[0]
            .total_cmp(&b.witness_local_m[0])
            .then_with(|| b.witness_local_m[2].total_cmp(&a.witness_local_m[2]))
            .then_with(|| a.witness_local_m[1].total_cmp(&b.witness_local_m[1]))
    });
    Some(peaks)
}

fn polygon_area(p: &[[f64; 2]]) -> f64 {
    (1..p.len() - 1).map(|i| orient(p[0], p[i], p[i + 1])).sum::<f64>() * 0.5
}

fn simple_ring(p: &[[f64; 2]], length: f64) -> bool {
    let (eps, area_eps, n) = (1e-9 * length, 1e-9 * length * length, p.len());
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        if (a[0] - b[0]).hypot(a[1] - b[1]) < eps {
            return false;
        }
        for j in i + 2..n {
            if !(i == 0 && j + 1 == n)
                && segments_intersect(a, b, p[j], p[(j + 1) % n], eps, area_eps)
            {
                return false;
            }
        }
    }
    true
}

fn segments_intersect(
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    d: [f64; 2],
    eps: f64,
    area_eps: f64,
) -> bool {
    let in_seg = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (0..2).all(|i| r[i] >= p[i].min(q[i]) - eps && r[i] <= p[i].max(q[i]) + eps)
    };
    let [x, y, z, w] = [orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b)];
    let crosses = |u: f64, v: f64| (u < -area_eps && v > area_eps) || (v < -area_eps && u > area_eps);
    (crosses(x, y) && crosses(z, w))
        || (x.abs() <= area_eps && in_seg(a, b, c))
        || (y.abs() <= area_eps && in_seg(a, b, d))
        || (z.abs() <= area_eps && in_seg(c, d, a))
        || (w.abs() <= area_eps && in_seg(c, d, b))
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn ordered<T: Ord>(a: T, b: T) -> (T, T) {
    if a < b { (a, b) } else { (b, a) }
}

fn span(values: impl IntoIterator<Item = f64>) -> (f64, f64) {
    values.into_iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

fn unit_vec(a: Vec3) -> Option<DVec3> {
    let v = DVec3::from(a);
    let len = v.length();
    (v.is_finite() && len.is_finite() && len > 1e-12).then(|| v / len)
}

fn serialize_side<S: Serializer>(side: &FootSide, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(match side { FootSide::Left => "left", FootSide::Right => "right" })
}

fn serialize_fallback<S: Serializer>(fb: &Option<FootFallback>, s: S) -> Result<S::Ok, S::Error> {
    match fb {
        None => s.serialize_none(),
        Some(reason) => s.serialize_str(match reason {
            FootFallback::MissingSide => "missing_side",
            FootFallback::InsufficientSupport => "insufficient_support",
            FootFallback::AmbiguousAxis => "ambiguous_axis",
            FootFallback::InsufficientForwardProtrusion => "insufficient_forward_protrusion",
            FootFallback::AmbiguousMedialDirection => "ambiguous_medial_direction",
            FootFallback::NoClosedForefootSection => "no_closed_forefoot_section",
            FootFallback::UnsupportedDistalTransition => "unsupported_distal_transition",
            FootFallback::UnresolvedDistalPeaks => "unresolved_distal_peaks",
        }),
    }
}

fn serialize_transition_evidence<S: Serializer>(ev: &TransitionEvidence, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(match ev {
        TransitionEvidence::WidthShoulder => "width_shoulder",
        TransitionEvidence::ClosedSectionSplit => "closed_section_split",
    })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bow_tie_fails_the_topology_check_despite_a_positive_area() {
        let bow_tie = [
            [-0.04, -0.02],
            [0.04, 0.02],
            [0.04, -0.02],
            [-0.04, 0.02],
            [0.0, 0.03],
        ];
        // Shoelace oracle, independent of the polygon-area triangulation.
        let area = bow_tie
            .iter()
            .zip(bow_tie.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
            .sum::<f64>()
            .abs()
            * 0.5;
        assert!((area - 0.0008).abs() < 1e-15);
        let simple = [bow_tie[0], bow_tie[2], bow_tie[1], bow_tie[4], bow_tie[3]];
        assert!(simple_ring(&simple, 0.2));
        assert!(!simple_ring(&bow_tie, 0.2));
    }
}
