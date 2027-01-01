//! Opt-in regular shaft/cuff control mesh generator (B2), watertight
//! mixed-resolution transition triangulation (B3), and explicit anomaly
//! fallback gating (B5) for #422.
//!
//! Does not alter default production mesh generation, LODs, exports, or ABI.

use std::f32::consts::TAU;

use glam::{DVec2, DVec3, Vec2, Vec3};
use reachin_body::{BodyProfile, BodySource, LegSide};
use reachin_core::{CutType, GarmentCutTemplate, Recipe};

use crate::{
    GarmentVertex, GeneratedMesh,
    material_field::FaceDomain,
    quad_control::{ControlError, ControlMesh, Rejection, extract, regular},
};

pub const CHART_FOOT: u32 = 0;
pub const CHART_ANKLE: u32 = 1;
pub const CHART_CALF: u32 = 2;
pub const CHART_KNEE: u32 = 3;
pub const CHART_SHAFT: u32 = 4;
pub const CHART_CUFF: u32 = 5;
pub const CHART_WAIST: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlZone {
    ToeCap,
    Foot,
    Heel,
    Ankle,
    Shaft,
    Cuff,
    Waist,
    CutBoundary,
    Transition,
    Fallback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FallbackReason {
    ToeRegion,
    HeelRegion,
    FootOrAnkleRegion,
    WaistOrCrotchRegion,
    CutBoundary,
    TransitionStrip,
    NonFiniteVertex,
    IrregularGeometry,
    IrregularChart,
    ExtremeAspectOrSkew,
    ExcessivePlanarityWarp,
    CrossSeamRejected,
    DomainMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadQualityLimits {
    pub max_aspect_ratio: f64,
    pub min_corner_sin: f64,
    pub min_dihedral_cos: f64,
    pub min_3d_area: f64,
    pub min_uv_area: f64,
}

impl Default for QuadQualityLimits {
    fn default() -> Self {
        Self {
            max_aspect_ratio: 12.0,
            min_corner_sin: 0.20,
            min_dihedral_cos: 0.35,
            min_3d_area: 1e-10,
            min_uv_area: 1e-10,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlMeshConfig {
    pub lower_segments: usize,
    pub shaft_segments: usize,
    pub cuff_segments: usize,
    pub rings: usize,
    pub cuff_rings: usize,
    pub normal_offset: f32,
    pub preserve_cut_edge_triangles: bool,
    pub quality: QuadQualityLimits,
    /// `[Left, Right]` active leg flags.
    pub sides: [bool; 2],
}

impl Default for ControlMeshConfig {
    fn default() -> Self {
        Self {
            lower_segments: 24,
            shaft_segments: 24,
            cuff_segments: 24,
            rings: 32,
            cuff_rings: 3,
            normal_offset: 0.0016,
            preserve_cut_edge_triangles: true,
            quality: QuadQualityLimits::default(),
            sides: [true, true],
        }
    }
}

impl ControlMeshConfig {
    pub fn from_recipe(recipe: &Recipe) -> Self {
        let segs = (recipe.silhouette.lod0_segments as usize).clamp(10, 64);
        let rings = (recipe.silhouette.lod0_rings as usize).clamp(12, 96);
        Self {
            lower_segments: segs,
            shaft_segments: segs,
            cuff_segments: segs,
            rings,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeamPair {
    pub side: LegSide,
    pub lower_u_vertex: u32,
    pub upper_u_vertex: u32,
    pub ring_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FallbackEvent {
    pub side: LegSide,
    pub chart: u32,
    pub zone: ControlZone,
    pub reason: FallbackReason,
    pub triangles: [usize; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlBuildReport {
    pub total_quads: usize,
    pub shaft_quads: usize,
    pub cuff_quads: usize,
    pub remaining_triangles: usize,
    pub transition_triangles: usize,
    pub cut_boundary_triangles: usize,
    pub foot_ankle_triangles: usize,
    pub waist_triangles: usize,
    pub anomaly_fallback_cells: usize,
    pub fallbacks: Vec<FallbackEvent>,
    pub seam_pairs: usize,
}

#[derive(Debug)]
pub struct BuiltControlMesh {
    pub mesh: GeneratedMesh,
    pub control: ControlMesh,
    pub face_domains: Vec<FaceDomain>,
    pub face_zones: Vec<ControlZone>,
    pub quad_zones: Vec<ControlZone>,
    pub seam_pairs: Vec<SeamPair>,
    pub report: ControlBuildReport,
}

fn vertex_is_finite(v: &GarmentVertex) -> bool {
    v.position
        .iter()
        .chain(&v.normal)
        .chain(&v.tangent)
        .chain(&v.uv)
        .chain([&v.stretch, &v.s_param])
        .chain(&v.weights)
        .all(|x| x.is_finite())
}

/// Validate a candidate control quad against finiteness, UV-seam non-crossing,
/// B1 3D/UV regularity, edge aspect ratio, corner skew, and planarity warp.
pub fn validate_quad_quality(
    mesh: &GeneratedMesh,
    corners: [u32; 4],
    limits: &QuadQualityLimits,
) -> Result<(), FallbackReason> {
    if corners
        .iter()
        .enumerate()
        .any(|(i, &id)| id as usize >= mesh.vertices.len() || corners[..i].contains(&id))
    {
        return Err(FallbackReason::IrregularGeometry);
    }
    let verts = corners.map(|i| &mesh.vertices[i as usize]);
    if verts.iter().any(|v| !vertex_is_finite(v)) {
        return Err(FallbackReason::NonFiniteVertex);
    }

    let u_vals = verts.map(|v| f64::from(v.uv[0]));
    let u_min = u_vals.into_iter().fold(f64::INFINITY, f64::min);
    let u_max = u_vals.into_iter().fold(f64::NEG_INFINITY, f64::max);
    let u_span = u_max - u_min;
    if u_span >= 0.5 {
        return Err(FallbackReason::CrossSeamRejected);
    }
    if u_span <= 0.0 {
        return Err(FallbackReason::IrregularChart);
    }

    let p = verts.map(|v| DVec3::from(v.position.map(f64::from)));
    let uv = verts.map(|v| DVec2::from(v.uv.map(f64::from)));

    let quad_normal = (p[2] - p[0]).cross(p[3] - p[1]);
    let quad_normal_len = quad_normal.length();
    if !quad_normal_len.is_finite() || quad_normal_len <= limits.min_3d_area {
        return Err(FallbackReason::IrregularGeometry);
    }
    let unit_normal = quad_normal / quad_normal_len;

    let uv_orientation = (uv[2] - uv[0]).perp_dot(uv[3] - uv[1]);
    if !uv_orientation.is_finite() || uv_orientation.abs() <= limits.min_uv_area {
        return Err(FallbackReason::IrregularChart);
    }
    let uv_sign = uv_orientation.signum();

    for i in 0..4 {
        let next = (i + 1) % 4;
        let prev = (i + 3) % 4;
        let signed_3d = (p[next] - p[i]).cross(p[prev] - p[i]).dot(unit_normal);
        if !signed_3d.is_finite() || signed_3d <= limits.min_3d_area {
            return Err(FallbackReason::IrregularGeometry);
        }
        let signed_uv = (uv[next] - uv[i]).perp_dot(uv[prev] - uv[i]) * uv_sign;
        if !signed_uv.is_finite() || signed_uv <= limits.min_uv_area {
            return Err(FallbackReason::IrregularChart);
        }
    }

    if !regular(mesh, corners) {
        return Err(FallbackReason::IrregularGeometry);
    }

    let mut min_edge = f64::INFINITY;
    let mut max_edge = 0.0_f64;
    for i in 0..4 {
        let next = (i + 1) % 4;
        let prev = (i + 3) % 4;
        let e_next = p[next] - p[i];
        let e_prev = p[prev] - p[i];
        let len_next = e_next.length();
        let len_prev = e_prev.length();
        if !len_next.is_finite() || !len_prev.is_finite() || len_next <= 0.0 || len_prev <= 0.0 {
            return Err(FallbackReason::IrregularGeometry);
        }
        min_edge = min_edge.min(len_next);
        max_edge = max_edge.max(len_next);
        let sin_angle = e_next.cross(e_prev).length() / (len_next * len_prev);
        if !sin_angle.is_finite() || sin_angle < limits.min_corner_sin {
            return Err(FallbackReason::ExtremeAspectOrSkew);
        }
    }
    if min_edge <= 0.0 || max_edge / min_edge > limits.max_aspect_ratio {
        return Err(FallbackReason::ExtremeAspectOrSkew);
    }

    let n0 = (p[1] - p[0]).cross(p[2] - p[0]);
    let n1 = (p[2] - p[0]).cross(p[3] - p[0]);
    let l0 = n0.length();
    let l1 = n1.length();
    if !l0.is_finite() || !l1.is_finite() || l0 <= limits.min_3d_area || l1 <= limits.min_3d_area {
        return Err(FallbackReason::IrregularGeometry);
    }
    let dihedral_cos = (n0 / l0).dot(n1 / l1);
    if !dihedral_cos.is_finite() || dihedral_cos < limits.min_dihedral_cos {
        return Err(FallbackReason::ExcessivePlanarityWarp);
    }

    Ok(())
}

/// Build an opt-in regular shaft/cuff control mesh using the recipe's configured body source.
pub fn build_control_mesh(
    recipe: &Recipe,
    config: &ControlMeshConfig,
) -> Result<BuiltControlMesh, String> {
    let body = BodySource::from_recipe(recipe)?.load()?;
    build_control_mesh_for_body(recipe, body.as_ref(), config)
}

fn plan_rings(
    s_start: f32,
    s_end: f32,
    has_welt: bool,
    s_cuff_start: f32,
    is_pantyhose: bool,
    s_waist_start: f32,
    config: &ControlMeshConfig,
) -> Vec<f32> {
    let lower_segs = config.lower_segments.max(8);
    let shaft_segs = config.shaft_segments.max(8);
    let cuff_segs = config.cuff_segments.max(8);
    let target_rings = config.rings.max(8);
    let cuff_rings = config.cuff_rings.max(1);

    let mut stops = vec![s_start, s_end];
    let mut push_stop = |value: f32, mandatory: bool| {
        if value <= s_start + 1e-4 || value >= s_end - 1e-4 {
            return;
        }
        if let Some(pos) = stops.iter().position(|&s| (s - value).abs() < 1e-4) {
            if mandatory && stops[pos] != s_start && stops[pos] != s_end {
                stops[pos] = value;
            }
        } else {
            stops.push(value);
        }
    };
    for landmark in [0.14_f32, 0.25, 0.45, 0.58] {
        push_stop(landmark, false);
    }
    if has_welt {
        push_stop(s_cuff_start, true);
    }
    if is_pantyhose {
        push_stop(s_waist_start, true);
    }
    stops.sort_by(|a, b| a.total_cmp(b));

    let total_span = (s_end - s_start).max(1e-4);
    let mut rings = vec![s_start];
    for pair in stops.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let span = b - a;
        if span <= 1e-6 {
            continue;
        }
        let mid = 0.5 * (a + b);
        let in_cuff = has_welt && mid >= s_cuff_start - 1e-5;
        let in_waist = is_pantyhose && mid >= s_waist_start - 1e-5;
        let in_shaft = !in_cuff && !in_waist && mid >= 0.25 - 1e-5;
        let in_lower = !in_cuff && !in_waist && !in_shaft;

        let mut divs = ((span / total_span) * target_rings as f32).round() as usize;
        divs = divs.max(1);
        if in_cuff && span > 1e-3 {
            divs = divs.max(cuff_rings);
        }
        let is_quad_interval = in_cuff || in_shaft;
        let borders_lower_cut = config.preserve_cut_edge_triangles
            && s_start > 1e-4
            && (a - s_start).abs() <= 1e-5;
        let borders_upper_cut = config.preserve_cut_edge_triangles
            && !has_welt
            && (b - s_end).abs() <= 1e-5;
        if is_quad_interval && (borders_lower_cut || borders_upper_cut) {
            divs = divs.max(2);
        }
        let next_is_cuff = has_welt && (b - s_cuff_start).abs() <= 1e-4;
        let next_is_shaft = !next_is_cuff && (b - 0.25).abs() <= 1e-4;
        if (in_lower && next_is_shaft && lower_segs != shaft_segs)
            || (in_shaft && next_is_cuff && shaft_segs != cuff_segs)
        {
            divs = divs.max(2);
        }

        for k in 1..=divs {
            let t = k as f32 / divs as f32;
            rings.push(if k == divs { b } else { a + span * t });
        }
    }
    rings
}

fn classify_chart(
    s_mid: f32,
    has_welt: bool,
    s_cuff_start: f32,
    is_pantyhose: bool,
    s_waist_start: f32,
) -> u32 {
    if has_welt && s_mid >= s_cuff_start - 1e-5 {
        CHART_CUFF
    } else if is_pantyhose && s_mid >= s_waist_start - 1e-5 {
        CHART_WAIST
    } else if s_mid < 0.14 {
        CHART_FOOT
    } else if s_mid < 0.25 {
        CHART_ANKLE
    } else if s_mid < 0.45 {
        CHART_CALF
    } else if s_mid < 0.58 {
        CHART_KNEE
    } else {
        CHART_SHAFT
    }
}

fn recompute_smooth_frame(mesh: &mut GeneratedMesh, seam_pairs: &[SeamPair], toe_cap_tris: &[bool]) {
    let vcount = mesh.vertices.len();
    let mut n_accum = vec![Vec3::ZERO; vcount];
    let mut t_accum = vec![Vec3::ZERO; vcount];

    for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(mesh.vertices[i0].position);
        let p1 = Vec3::from_array(mesh.vertices[i1].position);
        let p2 = Vec3::from_array(mesh.vertices[i2].position);
        let e1 = p1 - p0;
        let e2 = p2 - p0;
        let area_n = e1.cross(e2);
        n_accum[i0] += area_n;
        n_accum[i1] += area_n;
        n_accum[i2] += area_n;

        if toe_cap_tris.get(ti).copied().unwrap_or(false) {
            continue;
        }
        let uv0 = Vec2::from_array(mesh.vertices[i0].uv);
        let uv1 = Vec2::from_array(mesh.vertices[i1].uv);
        let uv2 = Vec2::from_array(mesh.vertices[i2].uv);
        let du1 = uv1.x - uv0.x;
        let dv1 = uv1.y - uv0.y;
        let du2 = uv2.x - uv0.x;
        let dv2 = uv2.y - uv0.y;
        let det = du1 * dv2 - du2 * dv1;
        if det.is_finite() && det.abs() > 1e-12 {
            let dp_du = (e1 * dv2 - e2 * dv1) / det;
            if dp_du.is_finite() {
                let weighted = dp_du * det.abs();
                t_accum[i0] += weighted;
                t_accum[i1] += weighted;
                t_accum[i2] += weighted;
            }
        }
    }

    // Combine accumulators strictly across explicit seam pairs (zero spatial welding).
    for pair in seam_pairs {
        let lo = pair.lower_u_vertex as usize;
        let hi = pair.upper_u_vertex as usize;
        let n_sum = n_accum[lo] + n_accum[hi];
        n_accum[lo] = n_sum;
        n_accum[hi] = n_sum;
        let t_sum = t_accum[lo] + t_accum[hi];
        t_accum[lo] = t_sum;
        t_accum[hi] = t_sum;
    }

    for (i, v) in mesh.vertices.iter_mut().enumerate() {
        let old_n = Vec3::from_array(v.normal).normalize_or(Vec3::Y);
        let n = if n_accum[i].is_finite() && n_accum[i].length_squared() > 1e-16 {
            n_accum[i].normalize()
        } else {
            old_n
        };
        v.normal = n.to_array();

        let side_sign = if v.tangent[3] < 0.0 { -1.0 } else { 1.0 };
        let t_seed = if t_accum[i].is_finite() && t_accum[i].length_squared() > 1e-16 {
            t_accum[i]
        } else {
            Vec3::new(side_sign, 0.0, 0.0)
        };
        let t_orth = t_seed - n * t_seed.dot(n);
        let t = if t_orth.is_finite() && t_orth.length_squared() > 1e-16 {
            t_orth.normalize()
        } else {
            Vec3::new(side_sign, 0.0, 0.0)
                .cross(n)
                .normalize_or(n.any_orthonormal_vector())
        };
        v.tangent = [t.x, t.y, t.z, side_sign];
    }
}

#[derive(Clone, Copy)]
struct RingFrame {
    center: Vec3,
    e_side: Vec3,
    e_front: Vec3,
    t_spine: Vec3,
    kappa: f32,
}

fn probe_center(body: &dyn BodyProfile, side: LegSide, s: f32) -> Vec3 {
    const SAMPLES: usize = 16;
    let mut sum = Vec3::ZERO;
    let mut count = 0usize;
    for k in 0..SAMPLES {
        let theta = k as f32 * TAU / SAMPLES as f32;
        let p = body.sample_leg(side, s, theta, None, 0.0).position;
        if p.is_finite() {
            sum += p;
            count += 1;
        }
    }
    if count > 0 {
        sum / count as f32
    } else {
        Vec3::new(side.sign() * 0.09, s, 0.0)
    }
}

fn probe_horizontal_center(body: &dyn BodyProfile, side: LegSide, s: f32, fallback: [f32; 2]) -> [f32; 2] {
    const SAMPLES: usize = 16;
    let side_sign = side.sign();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    let mut count = 0usize;
    for k in 0..SAMPLES {
        let theta = k as f32 * TAU / SAMPLES as f32;
        let p = body.sample_leg(side, s, theta, None, 0.0).position;
        if p.is_finite() && p.x * side_sign >= -0.005 {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_z = min_z.min(p.z);
            max_z = max_z.max(p.z);
            count += 1;
        }
    }
    if count >= 2 {
        [0.5 * (min_x + max_x), 0.5 * (min_z + max_z)]
    } else {
        fallback
    }
}

fn fill_invalid_circular(values: &mut [f32], valid: &[bool], fallback: f32) {
    let n = values.len();
    if n == 0 {
        return;
    }
    let valid_count = valid.iter().filter(|&&ok| ok).count();
    if valid_count == 0 {
        values.fill(fallback);
        return;
    }
    if valid_count == n {
        return;
    }
    let orig = values.to_vec();
    for i in 0..n {
        if valid[i] {
            continue;
        }
        let mut prev_dist = 1usize;
        while prev_dist < n && !valid[(i + n - prev_dist) % n] {
            prev_dist += 1;
        }
        let mut next_dist = 1usize;
        while next_dist < n && !valid[(i + next_dist) % n] {
            next_dist += 1;
        }
        let prev_val = orig[(i + n - prev_dist) % n];
        let next_val = orig[(i + next_dist) % n];
        let t = prev_dist as f32 / (prev_dist + next_dist) as f32;
        values[i] = prev_val + (next_val - prev_val) * t;
    }
}

fn smooth_circular(values: &mut [f32], passes: usize) {
    let n = values.len();
    if n < 3 {
        return;
    }
    let mut tmp = vec![0.0_f32; n];
    for _ in 0..passes {
        for i in 0..n {
            let prev = values[(i + n - 1) % n];
            let cur = values[i];
            let next = values[(i + 1) % n];
            tmp[i] = 0.2 * prev + 0.6 * cur + 0.2 * next;
        }
        values.copy_from_slice(&tmp);
    }
}

fn normalize_skin_weights(mut w: [f32; 4]) -> [f32; 4] {
    let wsum: f32 = w.iter().sum();
    if wsum.is_finite() && wsum > 1e-6 {
        for val in &mut w {
            *val /= wsum;
        }
        w
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

/// Build an opt-in regular shaft & cuff control mesh over any [`BodyProfile`].
pub fn build_control_mesh_for_body(
    recipe: &Recipe,
    body: &dyn BodyProfile,
    config: &ControlMeshConfig,
) -> Result<BuiltControlMesh, String> {
    if !config.sides[0] && !config.sides[1] {
        return Err("control mesh requires at least one active leg side".into());
    }
    let sil = &recipe.silhouette;
    let [s_start, s_end] = sil.coverage_bounds();
    if !s_start.is_finite() || !s_end.is_finite() || s_end <= s_start + 1e-4 {
        return Err(format!("invalid coverage bounds [{s_start}, {s_end}]"));
    }
    if !config.normal_offset.is_finite() || config.normal_offset < 0.0 {
        return Err(format!("invalid normal_offset {}", config.normal_offset));
    }

    let lower_segs = config.lower_segments.max(8);
    let shaft_segs = config.shaft_segments.max(8);
    let cuff_segs = config.cuff_segments.max(8);
    let has_welt = sil.has_welt() && sil.welt_height > 1e-4;
    let s_cuff_start = if has_welt {
        (s_end - sil.welt_height).clamp(s_start, s_end)
    } else {
        s_end
    };
    let is_pantyhose = sil.cut_type == CutType::Pantyhose;
    let s_waist_start = if is_pantyhose {
        let split = if recipe.uses_bundled_cc0() {
            0.66_f32
        } else {
            0.835_f32
        };
        split.clamp(s_start, s_end)
    } else {
        s_end
    };
    let squish_s_end = has_welt.then_some(s_end);
    let squish_strength = sil.thigh_squish;
    let cap_toe = !sil.open_toe && s_start <= 1e-4;

    let s_rings = plan_rings(
        s_start,
        s_end,
        has_welt,
        s_cuff_start,
        is_pantyhose,
        s_waist_start,
        config,
    );
    if s_rings.len() < 2 || (cap_toe && s_rings.len() < 3) {
        return Err("insufficient ring count for control mesh".into());
    }

    let ring_segs: Vec<usize> = s_rings
        .iter()
        .map(|&s| {
            if has_welt && s >= s_cuff_start - 1e-5 {
                cuff_segs
            } else if (s >= 0.25 - 1e-5 && s < s_waist_start - 1e-5)
                || (is_pantyhose && s >= s_waist_start - 1e-5)
            {
                shaft_segs
            } else {
                lower_segs
            }
        })
        .collect();

    let mut mesh = GeneratedMesh {
        name: "Stocking_Control".into(),
        vertices: Vec::new(),
        quads: Vec::new(),
        indices: Vec::new(),
        squish_morph_deltas: Vec::new(),
    };
    let mut face_domains = Vec::new();
    let mut face_zones = Vec::new();
    let mut quad_zones = Vec::new();
    let mut seam_pairs = Vec::new();
    let mut toe_cap_tris = Vec::new();
    let mut report = ControlBuildReport::default();

    let first_ring_idx = usize::from(cap_toe);
    let last_strip_idx = s_rings.len() - 2;

    for (side_idx, side) in [LegSide::Left, LegSide::Right].into_iter().enumerate() {
        if !config.sides[side_idx] {
            continue;
        }
        let side_sign = side.sign();
        let mut ring_bases = vec![0u32; s_rings.len()];

        // Smooth star-shaped spine and cross-section frames strictly inside builder.rs.
        let c_toe = probe_center(body, side, 0.02);
        let c_ankle = probe_center(body, side, 0.22);
        let c_top = probe_center(body, side, 1.0);
        let y_foot = c_toe.y.min(c_ankle.y - 0.06);
        let z_ankle = c_ankle.z;
        let x_ankle = c_ankle.x;
        let z_toe = c_toe.z.max(z_ankle + 0.08);
        let p0 = Vec3::new(c_toe.x, y_foot, z_toe);
        let p1 = Vec3::new(x_ankle, y_foot, z_ankle);
        let p2 = Vec3::new(x_ankle, c_ankle.y, z_ankle);
        let leg_height = (c_top.y - c_ankle.y).max(0.2);

        let mut frames: Vec<Option<RingFrame>> = vec![None; s_rings.len()];
        let mut vertical_rings: Vec<(usize, f32, [f32; 2])> = Vec::new();
        for (r, &s) in s_rings.iter().enumerate() {
            if r < first_ring_idx {
                continue;
            }
            if s < 0.22 {
                let t = (s / 0.22).clamp(0.0, 1.0);
                let omt = 1.0 - t;
                let center = omt * omt * p0 + 2.0 * omt * t * p1 + t * t * p2;
                let d1 = 2.0 * omt * (p1 - p0) + 2.0 * t * (p2 - p1);
                let d2 = 2.0 * (p0 - 2.0 * p1 + p2);
                let t_spine = d1.normalize_or(Vec3::Y);
                let raw_side = Vec3::new(side_sign, 0.0, 0.0);
                let e_side = (raw_side - t_spine * (side_sign * t_spine.x)).normalize_or(raw_side);
                let e_front = (e_side * side_sign).cross(t_spine).normalize_or(Vec3::Z);
                let kappa = d1.cross(d2).length() / d1.length().powi(3).max(1e-6);
                frames[r] = Some(RingFrame {
                    center,
                    e_side,
                    e_front,
                    t_spine,
                    kappa,
                });
            } else {
                let y_r = c_ankle.y + leg_height * ((s - 0.22) / (1.0 - 0.22)).clamp(0.0, 1.0);
                let xz = probe_horizontal_center(body, side, s, [x_ankle, z_ankle]);
                vertical_rings.push((r, y_r, xz));
            }
        }

        // Smooth horizontal leg centerlines and clamp adjacent step slope to avoid ring crossings.
        if !vertical_rings.is_empty() {
            let mut centers: Vec<[f32; 2]> = vertical_rings.iter().map(|v| v.2).collect();
            let vlen = centers.len();
            if vlen >= 3 {
                let mut tmp = centers.clone();
                for _ in 0..2 {
                    for k in 1..(vlen - 1) {
                        tmp[k][0] = 0.25 * centers[k - 1][0] + 0.5 * centers[k][0] + 0.25 * centers[k + 1][0];
                        tmp[k][1] = 0.25 * centers[k - 1][1] + 0.5 * centers[k][1] + 0.25 * centers[k + 1][1];
                    }
                    centers.copy_from_slice(&tmp);
                }
            }
            for k in 1..vlen {
                let dy = (vertical_rings[k].1 - vertical_rings[k - 1].1).max(1e-4);
                let max_step = 0.35 * dy;
                let dx = centers[k][0] - centers[k - 1][0];
                let dz = centers[k][1] - centers[k - 1][1];
                let dist = dx.hypot(dz);
                if dist > max_step {
                    let scale = max_step / dist;
                    centers[k][0] = centers[k - 1][0] + dx * scale;
                    centers[k][1] = centers[k - 1][1] + dz * scale;
                }
            }
            for (k, &(r, y_r, _)) in vertical_rings.iter().enumerate() {
                frames[r] = Some(RingFrame {
                    center: Vec3::new(centers[k][0], y_r, centers[k][1]),
                    e_side: Vec3::new(side_sign, 0.0, 0.0),
                    e_front: Vec3::Z,
                    t_spine: Vec3::Y,
                    kappa: 0.0,
                });
            }
        }

        for (r, &s) in s_rings.iter().enumerate() {
            if r < first_ring_idx {
                continue;
            }
            let frame = frames[r].as_ref().expect("ring frame initialized");
            let segs = ring_segs[r];
            let base = mesh.vertices.len() as u32;
            ring_bases[r] = base;

            let welt_lip = if squish_s_end.is_some() {
                let dist = (s_end - s).max(0.0);
                0.00055 * (-(dist / 0.018).powi(2)).exp()
            } else {
                0.0
            };
            let toe_clearance = if s < 0.14 {
                let t = (1.0 - s / 0.14).clamp(0.0, 1.0);
                0.0014 * t * t
            } else {
                0.0
            };
            let off = config.normal_offset + welt_lip + toe_clearance;

            let mut dirs = Vec::with_capacity(segs);
            let mut r_rest = Vec::with_capacity(segs);
            let mut r_sq = Vec::with_capacity(segs);
            let mut valid = Vec::with_capacity(segs);
            let mut samples = Vec::with_capacity(segs);
            let mut cos_thetas = Vec::with_capacity(segs);

            for c in 0..segs {
                let u = c as f32 / segs as f32;
                let theta = u * TAU;
                let (sin_t, cos_t) = theta.sin_cos();
                let dir = (sin_t * frame.e_side + cos_t * frame.e_front).normalize_or(frame.e_front);
                let s_sq = body.sample_leg(side, s, theta, squish_s_end, squish_strength);
                let s_rest = body.sample_leg(side, s, theta, None, 0.0);
                let delta_rest = s_rest.position - frame.center;
                let rad_rest = delta_rest.dot(dir);
                let rad_sq = (s_sq.position - frame.center).dot(dir);
                let axial_off = delta_rest.dot(frame.t_spine).abs();
                let ok = rad_rest.is_finite()
                    && (0.015..=0.16).contains(&rad_rest)
                    && axial_off <= 0.06
                    && rad_sq.is_finite();
                dirs.push(dir);
                cos_thetas.push(cos_t);
                r_rest.push(rad_rest);
                r_sq.push(rad_sq);
                valid.push(ok);
                samples.push(s_sq);
            }

            fill_invalid_circular(&mut r_rest, &valid, 0.045);
            fill_invalid_circular(&mut r_sq, &valid, 0.045);
            for c in 0..segs {
                let max_r = if frame.kappa > 1e-3 && cos_thetas[c] > 0.0 {
                    (0.65 / (frame.kappa * cos_thetas[c])).min(0.16)
                } else {
                    0.16
                };
                let lo_r = 0.016_f32.min(max_r);
                r_rest[c] = r_rest[c].clamp(lo_r, max_r);
                r_sq[c] = r_sq[c].clamp(lo_r, max_r);
            }
            smooth_circular(&mut r_rest, 2);
            smooth_circular(&mut r_sq, 2);

            for c in 0..segs {
                let u = c as f32 / segs as f32;
                let dir = dirs[c];
                let sample = &samples[c];
                let p = frame.center + dir * (r_sq[c] + off);
                let up = frame.center + dir * (r_rest[c] + off);
                let n = dir;
                let t = (frame.t_spine.cross(n) * -side_sign).normalize_or(frame.e_side);
                let w = normalize_skin_weights(sample.weights);

                mesh.vertices.push(GarmentVertex {
                    position: p.to_array(),
                    normal: n.to_array(),
                    tangent: [t.x, t.y, t.z, side_sign],
                    uv: [u, s],
                    stretch: sample.stretch,
                    s_param: s,
                    joints: sample.joints,
                    weights: w,
                });
                mesh.squish_morph_deltas.push((p - up).to_array());
            }

            let mut seam_v = mesh.vertices[base as usize];
            seam_v.uv = [1.0, s];
            let seam_d = mesh.squish_morph_deltas[base as usize];
            let upper_u_vertex = mesh.vertices.len() as u32;
            mesh.vertices.push(seam_v);
            mesh.squish_morph_deltas.push(seam_d);
            seam_pairs.push(SeamPair {
                side,
                lower_u_vertex: base,
                upper_u_vertex,
                ring_s: s,
            });
        }

        // Closed toe apex fan placed strictly ahead of ring 1 along the Bezier toe axis.
        if cap_toe {
            let r1_base = ring_bases[first_ring_idx] as usize;
            let r1_segs = ring_segs[first_ring_idx];
            let t_spine_0 = (p1 - p0).normalize_or(-Vec3::Z);
            let out_dir = -t_spine_0;
            let mut max_ahead = 0.0_f32;
            for c in 0..r1_segs {
                let p = Vec3::from_array(mesh.vertices[r1_base + c].position);
                max_ahead = max_ahead.max((p - p0).dot(out_dir));
            }
            let apex_pos = p0 + out_dir * (max_ahead + 0.008);
            let apex_sample = body.sample_leg(side, 0.0, 0.0, squish_s_end, squish_strength);
            let w = normalize_skin_weights(apex_sample.weights);

            let apex_idx = mesh.vertices.len() as u32;
            mesh.vertices.push(GarmentVertex {
                position: apex_pos.to_array(),
                normal: out_dir.to_array(),
                tangent: [side_sign, 0.0, 0.0, side_sign],
                uv: [0.5, 0.0],
                stretch: apex_sample.stretch,
                s_param: 0.0,
                joints: apex_sample.joints,
                weights: w,
            });
            mesh.squish_morph_deltas.push([0.0, 0.0, 0.0]);

            let domain = FaceDomain {
                chart: CHART_FOOT,
                side,
            };
            for c in 0..r1_segs as u32 {
                let a = r1_base as u32 + c;
                let b = a + 1;
                let tri = match side {
                    LegSide::Left => [apex_idx, b, a],
                    LegSide::Right => [apex_idx, a, b],
                };
                mesh.indices.extend_from_slice(&tri);
                face_domains.push(domain);
                face_zones.push(ControlZone::ToeCap);
                toe_cap_tris.push(true);
                report.foot_ankle_triangles += 1;
            }
        }

        // Emit strips: B3 exact monotone transitions when segment counts change,
        // otherwise B2 regular shaft/cuff quads with B5 anomaly fallback.
        for r in first_ring_idx..=last_strip_idx {
            let s_lo = s_rings[r];
            let s_hi = s_rings[r + 1];
            let s_mid = 0.5 * (s_lo + s_hi);
            let segs_lo = ring_segs[r];
            let segs_hi = ring_segs[r + 1];
            let lo = ring_bases[r];
            let hi = ring_bases[r + 1];

            let chart = classify_chart(s_mid, has_welt, s_cuff_start, is_pantyhose, s_waist_start);
            let domain = FaceDomain { chart, side };

            if segs_lo != segs_hi {
                let (mut i, mut j) = (0usize, 0usize);
                while i < segs_lo || j < segs_hi {
                    let advance_lo = j == segs_hi
                        || (i < segs_lo && (i + 1) * segs_hi <= (j + 1) * segs_lo);
                    let tri = if advance_lo {
                        let a = lo + i as u32;
                        let b = lo + i as u32 + 1;
                        let c = hi + j as u32;
                        i += 1;
                        match side {
                            LegSide::Left => [a, b, c],
                            LegSide::Right => [a, c, b],
                        }
                    } else {
                        let a = lo + i as u32;
                        let b = hi + j as u32;
                        let c = hi + j as u32 + 1;
                        j += 1;
                        match side {
                            LegSide::Left => [a, c, b],
                            LegSide::Right => [a, b, c],
                        }
                    };
                    mesh.indices.extend_from_slice(&tri);
                    face_domains.push(domain);
                    face_zones.push(ControlZone::Transition);
                    toe_cap_tris.push(false);
                    report.transition_triangles += 1;
                }
                continue;
            }

            let segs = segs_lo;
            let is_lower_cut = config.preserve_cut_edge_triangles
                && s_start > 1e-4
                && r == first_ring_idx;
            let is_upper_cut =
                config.preserve_cut_edge_triangles && !has_welt && r == last_strip_idx;

            for c in 0..segs {
                let c_u32 = c as u32;
                let i0 = lo + c_u32;
                let i1 = lo + c_u32 + 1;
                let i2 = hi + c_u32 + 1;
                let i3 = hi + c_u32;
                let corners = match side {
                    LegSide::Left => [i0, i1, i2, i3],
                    LegSide::Right => [i0, i3, i2, i1],
                };
                let t0 = [corners[0], corners[1], corners[2]];
                let t1 = [corners[0], corners[2], corners[3]];
                let first_tri = mesh.indices.len() / 3;

                let u_mid = (c as f32 + 0.5) / segs as f32;
                let non_quad_zone = if is_lower_cut || is_upper_cut {
                    Some((ControlZone::CutBoundary, FallbackReason::CutBoundary))
                } else if chart == CHART_WAIST {
                    Some((ControlZone::Waist, FallbackReason::WaistOrCrotchRegion))
                } else if chart == CHART_FOOT && (0.02..=0.11).contains(&s_mid) && (0.34..=0.66).contains(&u_mid) {
                    Some((ControlZone::Heel, FallbackReason::HeelRegion))
                } else if chart == CHART_FOOT {
                    Some((ControlZone::Foot, FallbackReason::FootOrAnkleRegion))
                } else if chart == CHART_ANKLE {
                    Some((ControlZone::Ankle, FallbackReason::FootOrAnkleRegion))
                } else {
                    None
                };

                mesh.indices.extend_from_slice(&t0);
                mesh.indices.extend_from_slice(&t1);
                face_domains.extend([domain, domain]);
                toe_cap_tris.extend([false, false]);

                if let Some((zone, _reason)) = non_quad_zone {
                    face_zones.extend([zone, zone]);
                    match zone {
                        ControlZone::CutBoundary => report.cut_boundary_triangles += 2,
                        ControlZone::Waist => report.waist_triangles += 2,
                        ControlZone::Foot | ControlZone::Heel | ControlZone::Ankle => {
                            report.foot_ankle_triangles += 2;
                        }
                        _ => {}
                    }
                    continue;
                }

                match validate_quad_quality(&mesh, corners, &config.quality) {
                    Ok(()) => {
                        let zone = if chart == CHART_CUFF {
                            report.cuff_quads += 1;
                            ControlZone::Cuff
                        } else {
                            report.shaft_quads += 1;
                            ControlZone::Shaft
                        };
                        mesh.quads.push(corners);
                        quad_zones.push(zone);
                        face_zones.extend([zone, zone]);
                        report.total_quads += 1;
                    }
                    Err(reason) => {
                        face_zones.extend([ControlZone::Fallback, ControlZone::Fallback]);
                        report.anomaly_fallback_cells += 1;
                        report.fallbacks.push(FallbackEvent {
                            side,
                            chart,
                            zone: ControlZone::Fallback,
                            reason,
                            triangles: [first_tri, first_tri + 1],
                        });
                    }
                }
            }
        }
    }

    recompute_smooth_frame(&mut mesh, &seam_pairs, &toe_cap_tris);

    let control = extract(&mesh, &face_domains)
        .map_err(|err| format!("control mesh extraction failed: {err:?}"))?;
    if !control.rejected.is_empty() || control.quads.len() != mesh.quads.len() {
        return Err(format!(
            "control mesh B1 certification failed: expected {} quads, got {} with {} rejected ({:?})",
            mesh.quads.len(),
            control.quads.len(),
            control.rejected.len(),
            control.rejected
        ));
    }
    report.remaining_triangles = control.remaining_triangles.len();
    report.seam_pairs = seam_pairs.len();

    Ok(BuiltControlMesh {
        mesh,
        control,
        face_domains,
        face_zones,
        quad_zones,
        seam_pairs,
        report,
    })
}

/// Demote any quad failing B1 extraction or B5 quality limits back to its
/// original backing triangles while recording explicit fallback reasons.
pub fn demote_anomalous_quads(
    mesh: &GeneratedMesh,
    domains: &[FaceDomain],
    limits: &QuadQualityLimits,
) -> Result<(GeneratedMesh, ControlMesh, Vec<FallbackEvent>), ControlError> {
    let initial = extract(mesh, domains)?;
    let (tris, tail) = mesh.indices.as_chunks::<3>();
    if !tail.is_empty() {
        return Err(ControlError::IncompleteTriangle);
    }

    let mut accepted_by_authored = vec![None; mesh.quads.len()];
    for q in &initial.quads {
        accepted_by_authored[q.authored_quad] = Some(*q);
    }
    let mut rejected_by_authored = vec![None; mesh.quads.len()];
    for &(id, reason) in &initial.rejected {
        rejected_by_authored[id] = Some(reason);
    }

    let mut kept_quads = Vec::with_capacity(initial.quads.len());
    let mut fallbacks = Vec::new();

    for (authored_id, &corners) in mesh.quads.iter().enumerate() {
        let fallback_side = domains
            .first()
            .map_or(LegSide::Left, |d| d.side);
        let fallback_chart = domains.first().map_or(0, |d| d.chart);

        if let Some(q) = accepted_by_authored[authored_id] {
            match validate_quad_quality(mesh, q.corners, limits) {
                Ok(()) => kept_quads.push(corners),
                Err(reason) => fallbacks.push(FallbackEvent {
                    side: q.domain.side,
                    chart: q.domain.chart,
                    zone: ControlZone::Fallback,
                    reason,
                    triangles: q.source_triangles,
                }),
            }
            continue;
        }

        let rej = rejected_by_authored[authored_id].unwrap_or(Rejection::UnmatchedSplit);
        let reason = match rej {
            Rejection::DomainBoundary => FallbackReason::DomainMismatch,
            Rejection::InvalidCorners | Rejection::UnmatchedSplit | Rejection::Overlap => {
                FallbackReason::IrregularGeometry
            }
            Rejection::IrregularPatch => match validate_quad_quality(mesh, corners, limits) {
                Err(r) => r,
                Ok(()) => FallbackReason::IrregularGeometry,
            },
        };
        let matching_pair = find_backing_triangles(tris, corners);
        let (side, chart) = matching_pair
            .and_then(|[t0, _]| domains.get(t0))
            .map_or((fallback_side, fallback_chart), |d| (d.side, d.chart));
        fallbacks.push(FallbackEvent {
            side,
            chart,
            zone: ControlZone::Fallback,
            reason,
            triangles: matching_pair.unwrap_or([0, 0]),
        });
    }

    let mut out = mesh.clone();
    out.quads = kept_quads;
    let certified = extract(&out, domains)?;
    Ok((out, certified, fallbacks))
}

fn find_backing_triangles(tris: &[[u32; 3]], corners: [u32; 4]) -> Option<[usize; 2]> {
    let [a, b, c, d] = corners;
    let matches_cyclic = |tri: [u32; 3], target: [u32; 3]| {
        [[tri[0], tri[1], tri[2]], [tri[1], tri[2], tri[0]], [tri[2], tri[0], tri[1]]]
            .contains(&target)
    };
    let find_pair = |first: [u32; 3], second: [u32; 3]| {
        let i0 = tris.iter().position(|&t| matches_cyclic(t, first))?;
        let i1 = tris.iter().position(|&t| matches_cyclic(t, second))?;
        Some([i0, i1])
    };
    find_pair([a, b, c], [a, c, d]).or_else(|| find_pair([a, b, d], [b, c, d]))
}
