//! Multi-pose / multi-LOD audit telemetry, downstream `#121` target-surface
//! contract, and reusable displacement safety validator for opt-in `#119`
//! closed-toe contact fitting. All dimensions are metres.

mod geometry;
mod validator;

pub use self::validator::{
    ToeDisplacementCheck, ToeDisplacementStatus, validate_toe_surface_displacement,
};

use self::geometry::{
    DistortionTracker, finite_or_zero, mean, min_mesh_chords_distance, min_of, quantile,
    triangle_sample_skin_clearance,
};
use crate::{
    GeneratedMesh, StockingAssetSet,
    conformal_clearance::{BodySurface, keeps_orientation},
    foot_frame::FootObservation,
    toe_closure::CapMap,
    toe_contact::{
        CHORD_CLEARANCE, CONVERGENCE_EPS_M, EDGE_REST_SCALE, FIELD_SMOOTH_CUTOFF,
        FIELD_SMOOTH_SIGMA, FitTrace, MAX_ACTIVE_PASSES, MAX_AREA_RATIO, MAX_CORE,
        MAX_INNER_ITERATIONS, MAX_SPAN, MIN_CLEARANCE, MIN_NORMAL_COS, MIN_PROJECTED_AREA_RATIO,
        NORMAL_ALIGNMENT_MIN, NORMAL_SMOOTH_RADIUS, PIN_PASS_THRESHOLD, PIN_TRAVEL_THRESHOLD_M,
        PROBE, Palette, SPATIAL_ENVELOPE_SLOPE, TARGET, TRANSITION_TAPER, ToeFit, WEIGHT_CONTACT,
        WEIGHT_EDGE_EXTENSION, WEIGHT_LAPLACIAN, WEIGHT_TRAVEL_DIFF, WITNESS_DRIFT_MAX,
        WITNESS_EPSILON_M, canonical, point, posed, run_toe_contact_observed,
    },
};
use glam::DVec3;
use reachin_body::BodyProfile;
use reachin_core::{PosePreset, Recipe};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Explicit provenance tag stating that `#119` solver constants are engineering
/// proxies rather than physically measured hosiery tension calibrations.
pub const CALIBRATION_STATUS_UNCALIBRATED_PROXY: &str = "uncalibrated_engineering_proxy";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum AuditPose {
    Neutral,
    APose,
    Seated,
    SeatedCrossed,
    HighHeel,
    Squat,
}

impl AuditPose {
    pub const ALL: [Self; 6] = [
        Self::Neutral,
        Self::APose,
        Self::Seated,
        Self::SeatedCrossed,
        Self::HighHeel,
        Self::Squat,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::APose => "a_pose",
            Self::Seated => "seated",
            Self::SeatedCrossed => "seated_crossed",
            Self::HighHeel => "high_heel",
            Self::Squat => "squat",
        }
    }

    fn from_preset(preset: PosePreset) -> Option<Self> {
        match preset {
            PosePreset::APose => Some(Self::APose),
            PosePreset::Seated => Some(Self::Seated),
            PosePreset::SeatedCrossed => Some(Self::SeatedCrossed),
            PosePreset::HighHeel => Some(Self::HighHeel),
            PosePreset::Squat => Some(Self::Squat),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum FootSideLabel {
    Left,
    Right,
}

impl FootSideLabel {
    fn from_index(side: usize) -> Self {
        if side == 0 { Self::Left } else { Self::Right }
    }
}

/// Complete provenance of the `#119` static toe-contact solver parameters.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToeSolverParameters {
    pub target_gap_m: f64,
    pub probe_offset_m: f64,
    pub max_span_move_m: f64,
    pub max_core_move_m: f64,
    pub min_skin_clearance_m: f64,
    pub chord_clearance_m: f64,
    pub normal_alignment_min: f64,
    pub witness_drift_max_m: f64,
    pub transition_taper_m: f64,
    pub normal_smooth_radius_m: f64,
    pub field_smooth_sigma_m: f64,
    pub field_smooth_cutoff_m: f64,
    pub spatial_envelope_slope: f64,
    pub weight_contact: f64,
    pub weight_edge_extension: f64,
    pub edge_rest_scale: f64,
    pub weight_travel_diff: f64,
    pub weight_laplacian: f64,
    pub convergence_eps_m: f64,
    pub max_inner_iterations: usize,
    pub max_active_passes: usize,
    pub pin_pass_threshold: usize,
    pub pin_travel_threshold_m: f64,
    pub min_projected_area_ratio: f64,
    pub max_area_ratio: f64,
    pub min_normal_cos: f64,
    pub witness_epsilon_m: f64,
    pub calibration_status: &'static str,
}

impl ToeSolverParameters {
    pub const fn current() -> Self {
        Self {
            target_gap_m: TARGET,
            probe_offset_m: PROBE,
            max_span_move_m: MAX_SPAN,
            max_core_move_m: MAX_CORE,
            min_skin_clearance_m: MIN_CLEARANCE,
            chord_clearance_m: CHORD_CLEARANCE,
            normal_alignment_min: NORMAL_ALIGNMENT_MIN,
            witness_drift_max_m: WITNESS_DRIFT_MAX,
            transition_taper_m: TRANSITION_TAPER,
            normal_smooth_radius_m: NORMAL_SMOOTH_RADIUS,
            field_smooth_sigma_m: FIELD_SMOOTH_SIGMA,
            field_smooth_cutoff_m: FIELD_SMOOTH_CUTOFF,
            spatial_envelope_slope: SPATIAL_ENVELOPE_SLOPE,
            weight_contact: WEIGHT_CONTACT,
            weight_edge_extension: WEIGHT_EDGE_EXTENSION,
            edge_rest_scale: EDGE_REST_SCALE,
            weight_travel_diff: WEIGHT_TRAVEL_DIFF,
            weight_laplacian: WEIGHT_LAPLACIAN,
            convergence_eps_m: CONVERGENCE_EPS_M,
            max_inner_iterations: MAX_INNER_ITERATIONS,
            max_active_passes: MAX_ACTIVE_PASSES,
            pin_pass_threshold: PIN_PASS_THRESHOLD,
            pin_travel_threshold_m: PIN_TRAVEL_THRESHOLD_M,
            min_projected_area_ratio: MIN_PROJECTED_AREA_RATIO,
            max_area_ratio: MAX_AREA_RATIO,
            min_normal_cos: MIN_NORMAL_COS,
            witness_epsilon_m: WITNESS_EPSILON_M,
            calibration_status: CALIBRATION_STATUS_UNCALIBRATED_PROXY,
        }
    }
}

/// Final role assigned to each constructor toe-cap site after active-set solve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ToeCapSiteRole {
    ContactCore,
    InterToeSpan,
    FixedBoundary,
    PinnedBacktrack,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToeSiteClassification {
    pub vertex_index: u32,
    pub source_vertex_id: u32,
    pub side: FootSideLabel,
    pub role: ToeCapSiteRole,
    pub initially_contact_core: bool,
    pub initial_gap_m: f64,
    pub final_gap_m: f64,
    pub travel_m: f64,
    pub initial_limit_m: f64,
    pub final_limit_m: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ToeRoleCounts {
    pub contact_core: usize,
    pub inter_toe_span: usize,
    pub fixed_boundary: usize,
    pub pinned_backtrack: usize,
}

impl ToeRoleCounts {
    fn bump(&mut self, role: ToeCapSiteRole) {
        match role {
            ToeCapSiteRole::ContactCore => self.contact_core += 1,
            ToeCapSiteRole::InterToeSpan => self.inter_toe_span += 1,
            ToeCapSiteRole::FixedBoundary => self.fixed_boundary += 1,
            ToeCapSiteRole::PinnedBacktrack => self.pinned_backtrack += 1,
        }
    }

    pub const fn total(&self) -> usize {
        self.contact_core + self.inter_toe_span + self.fixed_boundary + self.pinned_backtrack
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToeLodSiteContract {
    pub lod: usize,
    pub vertex_count: usize,
    pub unique_source_site_count: usize,
    pub role_counts_vertices: ToeRoleCounts,
    pub role_counts_unique_sites: ToeRoleCounts,
    pub sites: Vec<ToeSiteClassification>,
}

/// Protected segment connecting adjacent `#117` distal peak witnesses on one foot.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProtectedPeakChord {
    pub side: FootSideLabel,
    pub chord_index: usize,
    pub neutral_endpoints_m: [[f64; 3]; 2],
    pub neutral_length_m: f64,
    pub endpoint_ancestry_counts: [usize; 2],
    pub verified_pose_count: usize,
}

/// Asymmetric big-toe (medial) vs little-toe (lateral) silhouette profile metrics
/// evaluated on LOD0 distal cap sites in `#117`'s `LocalFootFrame`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToeSilhouetteProfile {
    pub side: FootSideLabel,
    pub transition_s_m: f64,
    pub split_lateral_m: f64,
    pub medial_site_count: usize,
    pub medial_mean_clearance_before_m: f64,
    pub medial_mean_clearance_after_m: f64,
    pub medial_min_clearance_before_m: f64,
    pub medial_min_clearance_after_m: f64,
    pub medial_tip_forward_before_m: f64,
    pub medial_tip_forward_after_m: f64,
    pub medial_extent_before_m: f64,
    pub medial_extent_after_m: f64,
    pub lateral_site_count: usize,
    pub lateral_mean_clearance_before_m: f64,
    pub lateral_mean_clearance_after_m: f64,
    pub lateral_min_clearance_before_m: f64,
    pub lateral_min_clearance_after_m: f64,
    pub lateral_tip_forward_before_m: f64,
    pub lateral_tip_forward_after_m: f64,
    pub lateral_extent_before_m: f64,
    pub lateral_extent_after_m: f64,
    pub body_medial_vs_lateral_peak_forward_delta_m: f64,
    pub tip_forward_asymmetry_before_m: f64,
    pub tip_forward_asymmetry_after_m: f64,
    pub width_before_m: f64,
    pub width_after_m: f64,
    pub asymmetry_preserved: bool,
}

/// Subdivision-ready contract describing `#119`'s fitted toe target surface
/// for downstream `#121` adaptive toe refinement.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToeTargetSurfaceContract {
    pub lods: [ToeLodSiteContract; 3],
    pub protected_peak_chords: Vec<ProtectedPeakChord>,
    pub silhouette_profiles: [ToeSilhouetteProfile; 2],
}

impl ToeTargetSurfaceContract {
    pub fn neutral_peak_chords(&self) -> Vec<[[f64; 3]; 2]> {
        self.protected_peak_chords
            .iter()
            .map(|c| c.neutral_endpoints_m)
            .collect()
    }
}

/// Quantitative baseline-vs-fitted audit for one `(pose, lod)` cell.
///
/// Intersection and self-intersection counts evaluate changed triangles matching
/// `#119`'s guard contract; pre-existing unchanged cap-region overlaps (e.g.
/// untouched LOD1/LOD2 decimation faces) are reported separately for transparency.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToePoseLodAudit {
    pub pose: AuditPose,
    pub lod: usize,
    pub contact_core_site_count: usize,
    pub contact_gap_before_mean_m: f64,
    pub contact_gap_before_p50_m: f64,
    pub contact_gap_before_p95_m: f64,
    pub contact_gap_after_mean_m: f64,
    pub contact_gap_after_p50_m: f64,
    pub contact_gap_after_p95_m: f64,
    pub span_site_count: usize,
    pub span_travel_mean_m: f64,
    pub span_travel_max_m: f64,
    /// Numerical endpoint-distance estimates; swept chord guards are separate.
    pub min_chord_clearance_before_m: f64,
    pub min_chord_clearance_after_m: f64,
    /// Sampled (seven per changed face) unsigned endpoint separation, not a
    /// true surface minimum or a swept-clearance result.
    pub sampled_min_skin_clearance_before_m: Option<f64>,
    pub sampled_min_skin_clearance_after_m: Option<f64>,
    pub cap_triangle_count: usize,
    pub changed_triangle_count: usize,
    pub triangle_body_intersections_before: usize,
    pub triangle_body_intersections_after: usize,
    pub final_incident_self_intersections_before: usize,
    pub final_incident_self_intersections_after: usize,
    pub unchanged_cap_body_intersections: usize,
    pub unchanged_cap_self_intersections: usize,
    pub flipped_or_collapsed_faces: usize,
    pub min_area_ratio: f64,
    pub max_area_ratio: f64,
    pub min_projected_area_ratio: f64,
    pub min_normal_cos: f64,
    pub solve_ms: f64,
    pub audit_ms: f64,
}

/// Complete structured telemetry returned by [`generate_with_toe_contact_audited`].
#[derive(Debug, Clone, Serialize)]
pub struct ToeContactAuditReport {
    pub applied: bool,
    pub fallback: Option<&'static str>,
    pub fit: ToeFit,
    pub parameters: ToeSolverParameters,
    pub target_surface_contract: Option<ToeTargetSurfaceContract>,
    pub pose_lod_audits: Vec<ToePoseLodAudit>,
    pub generation_ms: f64,
    pub solve_ms: f64,
    pub audit_ms: f64,
}

/// Opt-in entry point producing meshes bit-identical to
/// [`crate::toe_contact::generate_with_toe_contact`] alongside full solver
/// parameter provenance, subdivision-ready target-surface contract, and
/// 6-pose × 3-LOD baseline-vs-fitted audit telemetry.
pub fn generate_with_toe_contact_audited(
    recipe: &Recipe,
    body: &dyn BodyProfile,
) -> (StockingAssetSet, ToeContactAuditReport) {
    let run = run_toe_contact_observed(recipe, body);
    let audit_start = Instant::now();
    let parameters = ToeSolverParameters::current();
    let (target_surface_contract, pose_lod_audits) = if let Some(trace) = run.trace.as_ref() {
        let fitted = [&run.assets.lod0, &run.assets.lod1, &run.assets.lod2];
        let base = [
            &run.baseline_lods[0],
            &run.baseline_lods[1],
            &run.baseline_lods[2],
        ];
        (
            Some(build_target_surface_contract(trace, &run.map, base, fitted)),
            build_pose_lod_audits(trace, &run.map, base, fitted),
        )
    } else {
        (None, Vec::new())
    };
    let report = ToeContactAuditReport {
        applied: run.fit.fallback.is_none(),
        fallback: run.fit.fallback,
        fit: run.fit,
        parameters,
        target_surface_contract,
        pose_lod_audits,
        generation_ms: run.generation_ms,
        solve_ms: run.solve_ms,
        audit_ms: audit_start.elapsed().as_secs_f64() * 1000.0,
    };
    (run.assets, report)
}

fn classify_site_role(initial_limit: f64, final_limit: f64, contact: bool) -> ToeCapSiteRole {
    if initial_limit <= 0.0 {
        ToeCapSiteRole::FixedBoundary
    } else if final_limit <= 0.0 {
        ToeCapSiteRole::PinnedBacktrack
    } else if contact {
        ToeCapSiteRole::ContactCore
    } else {
        ToeCapSiteRole::InterToeSpan
    }
}

fn build_target_surface_contract(
    trace: &FitTrace,
    map: &CapMap,
    baseline_lods: [&GeneratedMesh; 3],
    fitted_lods: [&GeneratedMesh; 3],
) -> ToeTargetSurfaceContract {
    let lods = std::array::from_fn(|lod| {
        let mut role_counts_vertices = ToeRoleCounts::default();
        let mut role_counts_unique_sites = ToeRoleCounts::default();
        let mut seen_sites = BTreeSet::new();
        let mut sites = Vec::with_capacity(map.levels[lod].len());
        for (&v, &(source_id, side)) in &map.levels[lod] {
            let site_idx = trace.lookup[&source_id];
            let (init, fin) = (trace.initial_sites[site_idx], trace.final_sites[site_idx]);
            let role = classify_site_role(init.limit, fin.limit, init.contact);
            let (p_before, p_after) = (point(baseline_lods[lod], v), point(fitted_lods[lod], v));
            role_counts_vertices.bump(role);
            if seen_sites.insert(site_idx) {
                role_counts_unique_sites.bump(role);
            }
            sites.push(ToeSiteClassification {
                vertex_index: v,
                source_vertex_id: source_id,
                side: FootSideLabel::from_index(side),
                role,
                initially_contact_core: init.limit > 0.0 && init.contact,
                initial_gap_m: p_before.distance(trace.neutral_surface.closest(p_before).0),
                final_gap_m: p_after.distance(trace.neutral_surface.closest(p_after).0),
                travel_m: p_before.distance(p_after),
                initial_limit_m: init.limit,
                final_limit_m: fin.limit,
            });
        }
        ToeLodSiteContract {
            lod,
            vertex_count: sites.len(),
            unique_source_site_count: seen_sites.len(),
            role_counts_vertices,
            role_counts_unique_sites,
            sites,
        }
    });

    let verified_pose_count = 1 + trace.posed_contexts.len();
    let mut per_side_counter = [0usize; 2];
    let protected_peak_chords = trace
        .neutral_bridges
        .iter()
        .enumerate()
        .map(|(i, &[a, b])| {
            let side = trace.bridge_sides[i];
            let chord_index = per_side_counter[side];
            per_side_counter[side] += 1;
            ProtectedPeakChord {
                side: FootSideLabel::from_index(side),
                chord_index,
                neutral_endpoints_m: [a.to_array(), b.to_array()],
                neutral_length_m: a.distance(b),
                endpoint_ancestry_counts: trace.bridge_ancestry_counts[i],
                verified_pose_count,
            }
        })
        .collect();

    let silhouette_profiles = [
        build_silhouette_profile(
            0,
            &trace.observation.left,
            trace,
            &map.levels[0],
            baseline_lods[0],
            fitted_lods[0],
        ),
        build_silhouette_profile(
            1,
            &trace.observation.right,
            trace,
            &map.levels[0],
            baseline_lods[0],
            fitted_lods[0],
        ),
    ];

    ToeTargetSurfaceContract {
        lods,
        protected_peak_chords,
        silhouette_profiles,
    }
}

fn build_silhouette_profile(
    side: usize,
    foot: &FootObservation,
    trace: &FitTrace,
    lod0_map: &BTreeMap<u32, (u32, usize)>,
    baseline_lod0: &GeneratedMesh,
    fitted_lod0: &GeneratedMesh,
) -> ToeSilhouetteProfile {
    let frame = foot.frame.as_ref().expect("fitted side has local frame");
    let transition_s_m = foot
        .transition_candidate
        .as_ref()
        .expect("fitted side has transition")
        .s_interval_m[1];

    let mut peak_locals: Vec<[f64; 3]> = foot
        .distal_peak_candidates
        .iter()
        .map(|p| frame.local_coordinates_m(p.surface_witness_m))
        .collect();
    peak_locals.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let medial_peak = peak_locals.first().copied().unwrap_or([0.0; 3]);
    let lateral_peak = peak_locals.last().copied().unwrap_or([0.0; 3]);
    let split_lateral_m = 0.5 * (medial_peak[0] + lateral_peak[0]);
    let body_delta = medial_peak[2] - lateral_peak[2];

    let mut seen_sites = BTreeSet::new();
    let (mut medial_before, mut medial_after) = (Vec::new(), Vec::new());
    let (mut lateral_before, mut lateral_after) = (Vec::new(), Vec::new());
    let (mut medial_tip_b, mut medial_tip_a) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    let (mut lateral_tip_b, mut lateral_tip_a) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    let (mut min_lat_b, mut min_lat_a) = (f64::INFINITY, f64::INFINITY);
    let (mut max_lat_b, mut max_lat_a) = (f64::NEG_INFINITY, f64::NEG_INFINITY);

    for (&v, &(source_id, vertex_side)) in lod0_map {
        if vertex_side != side || !seen_sites.insert(trace.lookup[&source_id]) {
            continue;
        }
        let (p_before, p_after) = (point(baseline_lod0, v), point(fitted_lod0, v));
        let loc_b = frame.local_coordinates_m(p_before.to_array());
        if loc_b[2] <= transition_s_m {
            continue;
        }
        let loc_a = frame.local_coordinates_m(p_after.to_array());
        let gap_b = p_before.distance(trace.neutral_surface.closest(p_before).0);
        let gap_a = p_after.distance(trace.neutral_surface.closest(p_after).0);
        min_lat_b = min_lat_b.min(loc_b[0]);
        min_lat_a = min_lat_a.min(loc_a[0]);
        max_lat_b = max_lat_b.max(loc_b[0]);
        max_lat_a = max_lat_a.max(loc_a[0]);
        if loc_b[0] <= split_lateral_m {
            medial_before.push(gap_b);
            medial_after.push(gap_a);
            medial_tip_b = medial_tip_b.max(loc_b[2]);
            medial_tip_a = medial_tip_a.max(loc_a[2]);
        } else {
            lateral_before.push(gap_b);
            lateral_after.push(gap_a);
            lateral_tip_b = lateral_tip_b.max(loc_b[2]);
            lateral_tip_a = lateral_tip_a.max(loc_a[2]);
        }
    }

    let (medial_tip_forward_before_m, medial_tip_forward_after_m) =
        (finite_or_zero(medial_tip_b), finite_or_zero(medial_tip_a));
    let (lateral_tip_forward_before_m, lateral_tip_forward_after_m) =
        (finite_or_zero(lateral_tip_b), finite_or_zero(lateral_tip_a));
    let tip_forward_asymmetry_before_m =
        medial_tip_forward_before_m - lateral_tip_forward_before_m;
    let tip_forward_asymmetry_after_m = medial_tip_forward_after_m - lateral_tip_forward_after_m;
    let asymmetry_preserved = !medial_before.is_empty()
        && !lateral_before.is_empty()
        && body_delta.abs() > 1e-4
        && tip_forward_asymmetry_before_m.signum() == body_delta.signum()
        && tip_forward_asymmetry_after_m.signum() == body_delta.signum()
        && tip_forward_asymmetry_after_m.abs() > 0.001;

    ToeSilhouetteProfile {
        side: FootSideLabel::from_index(side),
        transition_s_m,
        split_lateral_m,
        medial_site_count: medial_before.len(),
        medial_mean_clearance_before_m: mean(&medial_before),
        medial_mean_clearance_after_m: mean(&medial_after),
        medial_min_clearance_before_m: min_of(&medial_before),
        medial_min_clearance_after_m: min_of(&medial_after),
        medial_tip_forward_before_m,
        medial_tip_forward_after_m,
        medial_extent_before_m: finite_or_zero(-min_lat_b),
        medial_extent_after_m: finite_or_zero(-min_lat_a),
        lateral_site_count: lateral_before.len(),
        lateral_mean_clearance_before_m: mean(&lateral_before),
        lateral_mean_clearance_after_m: mean(&lateral_after),
        lateral_min_clearance_before_m: min_of(&lateral_before),
        lateral_min_clearance_after_m: min_of(&lateral_after),
        lateral_tip_forward_before_m,
        lateral_tip_forward_after_m,
        lateral_extent_before_m: finite_or_zero(max_lat_b),
        lateral_extent_after_m: finite_or_zero(max_lat_a),
        body_medial_vs_lateral_peak_forward_delta_m: body_delta,
        tip_forward_asymmetry_before_m,
        tip_forward_asymmetry_after_m,
        width_before_m: finite_or_zero(max_lat_b - min_lat_b),
        width_after_m: finite_or_zero(max_lat_a - min_lat_a),
        asymmetry_preserved,
    }
}

struct PoseAuditTarget<'a> {
    pose_idx: usize,
    pose: AuditPose,
    palette: Option<&'a Palette>,
    surface: &'a BodySurface,
    bridges: &'a [[DVec3; 2]],
}

fn build_pose_lod_audits(
    trace: &FitTrace,
    map: &CapMap,
    baseline_lods: [&GeneratedMesh; 3],
    fitted_lods: [&GeneratedMesh; 3],
) -> Vec<ToePoseLodAudit> {
    let mut entries = Vec::with_capacity(6);
    entries.push(PoseAuditTarget {
        pose_idx: 0,
        pose: AuditPose::Neutral,
        palette: None,
        surface: &trace.neutral_surface,
        bridges: &trace.neutral_bridges,
    });
    for (idx, ctx) in trace.posed_contexts.iter().enumerate() {
        if let Some(pose) = AuditPose::from_preset(ctx.preset) {
            entries.push(PoseAuditTarget {
                pose_idx: idx + 1,
                pose,
                palette: Some(&ctx.palette),
                surface: &ctx.surface,
                bridges: &ctx.bridges,
            });
        }
    }

    let mut audits = Vec::with_capacity(entries.len() * 3);
    for target in entries {
        for lod in 0..3 {
            audits.push(audit_one_pose_lod(
                target.pose,
                lod,
                target.palette,
                target.surface,
                target.bridges,
                trace,
                &map.levels[lod],
                baseline_lods[lod],
                fitted_lods[lod],
                trace.pose_lod_solve_ms[target.pose_idx][lod],
            ));
        }
    }
    audits
}

#[allow(clippy::too_many_arguments)]
fn audit_one_pose_lod(
    pose: AuditPose,
    lod: usize,
    pal: Option<&Palette>,
    body_surface: &BodySurface,
    bridges: &[[DVec3; 2]],
    trace: &FitTrace,
    lod_map: &BTreeMap<u32, (u32, usize)>,
    baseline: &GeneratedMesh,
    fitted: &GeneratedMesh,
    solve_ms: f64,
) -> ToePoseLodAudit {
    let start = Instant::now();
    let (old_posed, new_posed) = (posed(baseline, pal), posed(fitted, pal));
    let (mut old_canon, mut new_canon) = (old_posed.clone(), new_posed.clone());
    canonical(&mut old_canon);
    canonical(&mut new_canon);

    let mut seen_sites = BTreeSet::new();
    let (mut contact_before, mut contact_after, mut span_travels) =
        (Vec::new(), Vec::new(), Vec::new());
    for (&v, &(source_id, _)) in lod_map {
        let site_idx = trace.lookup[&source_id];
        if !seen_sites.insert(site_idx) {
            continue;
        }
        let init = trace.initial_sites[site_idx];
        if init.limit <= 0.0 {
            continue;
        }
        let (p_old, p_new) = (point(&old_posed, v), point(&new_posed, v));
        if init.contact {
            contact_before.push(p_old.distance(body_surface.closest(p_old).0));
            contact_after.push(p_new.distance(body_surface.closest(p_new).0));
        } else {
            span_travels.push(p_old.distance(p_new));
        }
    }
    contact_before.sort_by(f64::total_cmp);
    contact_after.sort_by(f64::total_cmp);

    let old_shell = BodySurface::new(&old_canon);
    let new_shell = BodySurface::new(&new_canon);
    let mut distortion = DistortionTracker::new();
    let (mut cap_triangle_count, mut flipped_or_collapsed_faces) = (0usize, 0usize);
    let (mut body_hits_before, mut body_hits_after) = (0usize, 0usize);
    let (mut self_hits_before, mut self_hits_after) = (0usize, 0usize);
    let (mut unchanged_cap_body_intersections, mut unchanged_cap_self_intersections) = (0usize, 0usize);
    let (mut min_skin_before, mut min_skin_after) = (f64::INFINITY, f64::INFINITY);

    let orig_tris = fitted.indices.as_chunks::<3>().0;
    let old_tris = old_canon.indices.as_chunks::<3>().0;
    let new_tris = new_canon.indices.as_chunks::<3>().0;
    for (ordinal, ((&orig_ids, &old_ids), &new_ids)) in orig_tris
        .iter()
        .zip(old_tris.iter())
        .zip(new_tris.iter())
        .enumerate()
    {
        if !orig_ids.iter().any(|v| lod_map.contains_key(v)) {
            continue;
        }
        cap_triangle_count += 1;
        let tri_old = old_ids.map(|i| point(&old_canon, i));
        let tri_new = new_ids.map(|i| point(&new_canon, i));
        if tri_old == tri_new {
            if body_surface.intersects_triangle(tri_new.map(|p| p.as_vec3())) {
                unchanged_cap_body_intersections += 1;
            }
            if new_shell.final_triangle_hit(ordinal, new_ids, tri_new) {
                unchanged_cap_self_intersections += 1;
            }
            continue;
        }
        if body_surface.intersects_triangle(tri_old.map(|p| p.as_vec3())) {
            body_hits_before += 1;
        }
        if body_surface.intersects_triangle(tri_new.map(|p| p.as_vec3())) {
            body_hits_after += 1;
        }
        if old_shell.final_triangle_hit(ordinal, old_ids, tri_old) {
            self_hits_before += 1;
        }
        if new_shell.final_triangle_hit(ordinal, new_ids, tri_new) {
            self_hits_after += 1;
        }
        min_skin_before =
            min_skin_before.min(triangle_sample_skin_clearance(body_surface, tri_old));
        min_skin_after = min_skin_after.min(triangle_sample_skin_clearance(body_surface, tri_new));
        let (n, new_n, _, new_n_len) = distortion.record(tri_old, tri_new);
        if !keeps_orientation(tri_old, tri_new) || new_n.dot(n) <= 0.0 || new_n_len <= 1e-18 {
            flipped_or_collapsed_faces += 1;
        }
    }

    let (min_area_ratio, max_area_ratio, min_projected_area_ratio, min_normal_cos) =
        distortion.finish();
    ToePoseLodAudit {
        pose,
        lod,
        contact_core_site_count: contact_before.len(),
        contact_gap_before_mean_m: mean(&contact_before),
        contact_gap_before_p50_m: quantile(&contact_before, 0.50),
        contact_gap_before_p95_m: quantile(&contact_before, 0.95),
        contact_gap_after_mean_m: mean(&contact_after),
        contact_gap_after_p50_m: quantile(&contact_after, 0.50),
        contact_gap_after_p95_m: quantile(&contact_after, 0.95),
        span_site_count: span_travels.len(),
        span_travel_mean_m: mean(&span_travels),
        span_travel_max_m: span_travels.iter().copied().fold(0.0f64, f64::max),
        min_chord_clearance_before_m: min_mesh_chords_distance(&old_posed, bridges),
        min_chord_clearance_after_m: min_mesh_chords_distance(&new_posed, bridges),
        sampled_min_skin_clearance_before_m: min_skin_before.is_finite().then_some(min_skin_before),
        sampled_min_skin_clearance_after_m: min_skin_after.is_finite().then_some(min_skin_after),
        cap_triangle_count,
        changed_triangle_count: distortion.count,
        triangle_body_intersections_before: body_hits_before,
        triangle_body_intersections_after: body_hits_after,
        final_incident_self_intersections_before: self_hits_before,
        final_incident_self_intersections_after: self_hits_after,
        unchanged_cap_body_intersections,
        unchanged_cap_self_intersections,
        flipped_or_collapsed_faces,
        min_area_ratio,
        max_area_ratio,
        min_projected_area_ratio,
        min_normal_cos,
        solve_ms,
        audit_ms: start.elapsed().as_secs_f64() * 1000.0,
    }
}
