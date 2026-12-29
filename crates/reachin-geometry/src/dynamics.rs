//! Local knee/ankle VBD dynamic cloth solver and validation suite (#24).
//!
//! Combines:
//! - #20 reference UV chart for directional anisotropic stretch rest lengths
//! - #19/#28 sliding-spring hysteresis from `reachin_core::tension::Profile`
//! - Opposite-vertex VBD bending constraints for compression-zone buckling/wrinkles
//! - #23 unilateral skin non-penetration + Coulomb friction against a moving skinned body
//! - Explicit numerical velocity damping (distinct from friction and material hysteresis)
//!
//! All constraint lists are constructed in deterministic index order so repeated
//! runs and `reset()` replays produce bit-identical results.

pub mod guarded;

use std::collections::HashMap;
use std::time::Instant;

use glam::{DVec3, Mat3, Mat4, Vec2, Vec3};
use reachin_body::{
    BodySource, Skeleton,
    pose::{SkinPalette, evaluate_motion, evaluate_motion_blended},
};
use reachin_core::{
    PoseParams, PosePreset, Recipe,
    dynamics::{
        DecoupledMotionScenario, DynamicConfig, DynamicExperimentReport, DynamicRegion,
        DynamicRunMetrics, HistoryComparison, KeyframeSummary, MarkerSample, MotionPhase,
        RefinementMetrics, SurfaceContactSummary,
    },
    strain::Reference,
    tension::{Profile, Tension},
};
use sha2::{Digest, Sha256};

use crate::{GeneratedMesh, StockingAssetSet, conformal_clearance::BodySurface};

/// Duration of the fixed `extend -> flex -> hold -> return` validation sequence (seconds).
pub const SEQUENCE_DURATION_SEC: f32 = 2.0;

/// Garment collision envelope offset above the posed body surface (metres).
const SKIN_OFFSET_M: f32 = 0.0014;

/// Reference areal density used to normalize bending stiffness scaling (kg / m²).
const REF_AREAL_DENSITY_KG_M2: f32 = 0.0288;

/// Spatial hash cell size for moving body collider triangles (metres).
const HASH_CELL_M: f32 = 0.02;

/// Maximum triangle distance considered when querying the body collider (metres).
/// Prevents a node from snapping across to the opposite leg.
const MAX_COLLIDER_DIST_M: f32 = 0.045;

/// Maximum allowed particle speed (m/s) for unconditional explicit damping stability.
const MAX_SPEED_M_S: f32 = 2.5;

/// Reference substep duration (s) for timestep-invariant exponential damping
/// (matches default `dt = 1/60s, substeps = 2`).
const REF_SUB_DT_SEC: f32 = 1.0 / 120.0;

#[inline]
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Evaluate the deterministic `extend -> flex -> hold -> return` validation sequence.
///
/// Endpoints `t = 0.0` (`Extend`) and `t = 2.0` (`Return`) share the exact same
/// straight `APose` so residual deformation and marker slip measure true history effects.
pub fn sequence_pose(
    base: &PoseParams,
    region: DynamicRegion,
    time_sec: f32,
) -> (PoseParams, MotionPhase) {
    motion_pose(base, region, time_sec, Loading::Direct)
}

#[derive(Clone, Copy, PartialEq)]
enum Loading {
    Direct,
    Reload,
    Stationary,
    CrossedLeg,
}

fn motion_pose(
    base: &PoseParams,
    region: DynamicRegion,
    time_sec: f32,
    loading: Loading,
) -> (PoseParams, MotionPhase) {
    let t = time_sec.clamp(0.0, SEQUENCE_DURATION_SEC);
    let (amount, phase) = if t < 0.25 {
        (0.0, MotionPhase::Extend)
    } else if loading == Loading::Reload && t < 0.85 {
        // Partial unload within the original flex window. Match both ends at rest.
        let amount = if t < 0.50 {
            0.6 * smoothstep((t - 0.25) / 0.25)
        } else if t < 0.60 {
            0.6 - 0.2 * smoothstep((t - 0.50) / 0.10)
        } else {
            0.4 + 0.6 * smoothstep((t - 0.60) / 0.25)
        };
        (amount, MotionPhase::Flex)
    } else if t < 0.85 {
        (smoothstep((t - 0.25) / 0.60), MotionPhase::Flex)
    } else if t < 1.15 {
        (1.0, MotionPhase::Hold)
    } else if t < 1.75 {
        (1.0 - smoothstep((t - 1.15) / 0.60), MotionPhase::Return)
    } else {
        (0.0, MotionPhase::Return)
    };

    let amount = if loading == Loading::Stationary {
        0.
    } else {
        amount
    };
    let (pose, phase) = match loading {
        Loading::CrossedLeg => {
            let mut from = base.clone();
            from.preset = PosePreset::APose;
            from.animate_walk = false;
            from.transition_duration = 0.0;
            from.hip_shift = 0.0;
            from.knee_bend = 0.0;
            from.heel_arch = 0.0;
            (from, phase)
        }
        _ => {
            let mut pose = base.clone();
            pose.preset = PosePreset::APose;
            pose.animate_walk = false;
            pose.transition_duration = 0.0;
            pose.hip_shift = 0.0;
            match region {
                DynamicRegion::Knee => {
                    pose.knee_bend = amount;
                    pose.heel_arch = 0.0;
                }
                DynamicRegion::Ankle => {
                    pose.knee_bend = 0.0;
                    pose.heel_arch = amount;
                }
            }
            (pose, phase)
        }
    };
    (pose, phase)
}

fn motion_blend_amount(loading: Loading, time_sec: f32) -> f32 {
    let t = time_sec.clamp(0.0, SEQUENCE_DURATION_SEC);
    match loading {
        Loading::Stationary => 0.0,
        _ => {
            if t < 0.25 {
                0.0
            } else if t < 0.85 {
                smoothstep((t - 0.25) / 0.60)
            } else if t < 1.15 {
                1.0
            } else if t < 1.75 {
                1.0 - smoothstep((t - 1.15) / 0.60)
            } else {
                0.0
            }
        }
    }
}

fn evaluate_loading_palette(
    skeleton: &Skeleton,
    base_pose: &PoseParams,
    region: DynamicRegion,
    time_sec: f32,
    loading: Loading,
) -> (PoseParams, MotionPhase, SkinPalette) {
    let (pose, phase) = motion_pose(base_pose, region, time_sec, loading);
    let palette = if loading == Loading::CrossedLeg {
        let mut to = pose.clone();
        to.preset = PosePreset::SeatedCrossed;
        evaluate_motion_blended(skeleton, &pose, &to, motion_blend_amount(loading, time_sec))
    } else {
        evaluate_motion(skeleton, &pose)
    };
    (pose, phase, palette)
}

#[inline]
pub(crate) fn skin_point(p: Vec3, joints: &[u16; 4], weights: &[f32; 4], mats: &[Mat4; 16]) -> Vec3 {
    let mut sum = 0.0_f32;
    let mut out = Vec3::ZERO;
    for k in 0..4 {
        let w = weights[k];
        if w > 0.0 {
            let j = (joints[k] as usize).min(15);
            out += mats[j].transform_point3(p) * w;
            sum += w;
        }
    }
    if sum > 1e-6 { out / sum } else { p }
}

pub(crate) fn palette_mat4s(pal: &SkinPalette) -> [Mat4; 16] {
    std::array::from_fn(|i| Mat4::from_cols_array_2d(&pal.matrices[i]))
}

#[derive(Clone)]
struct Node {
    rest_pos: Vec3,
    rest_normal: Vec3,
    joints: [u16; 4],
    weights: [f32; 4],
    s_param: f32,
    theta: f32,
    is_left: bool,
    inv_mass: f32,
    pos: Vec3,
    prev_pos: Vec3,
    vel: Vec3,
    /// Kinematic LBS-skinned reference position for the current substep.
    kin_pos: Vec3,
    predicted: Vec3,
    /// Initial skin anchor in the collider's barycentric frame (for slip tracking).
    ref_tri: Option<(usize, Vec3)>,
    initial_tangent: Vec2,
    /// Current closest skin position on the collider.
    skin_pos: Vec3,
    /// Normal lift (metres) above `skin_pos + SKIN_OFFSET_M * n_skin`.
    gap: f32,
    /// Penetration depth (metres, >= 0) measured after projection.
    penetration: f32,
    /// Slip distance (metres) relative to the initial skin material anchor.
    slip: f32,
    free: bool,
}

#[derive(Clone)]
struct StretchEdge {
    a: usize,
    b: usize,
    rest_len: f32,
    worn_len: f32,
    preload: f32,
    weights: Vec2,
    width: f32,
    history: Option<[Tension; 2]>,
}

impl StretchEdge {
    // Rank-one edge strain projected onto the two material axes.
    fn strains(&self, len: f32) -> [f32; 2] {
        (self.weights * (len / self.rest_len - 1.).clamp(0., 2.)).to_array()
    }

    fn reset(&mut self, profile: Option<&Profile>, history: bool) {
        self.history = profile.map(|p| {
            let mut axes = std::array::from_fn(|j| {
                let axis = [&p.hoop, &p.axial][j];
                Tension::new(&axis.springs, axis.gauge_mm * f64::from(p.previous_peak[j]))
                    .expect("validated tension profile")
            });
            Self::advance(&mut axes, p, self.strains(self.worn_len));
            axes
        });
        // The worn geometry already balances its static preload. Only drive
        // increments above that equilibrium during motion.
        self.preload = self.force(profile, self.worn_len, history);
    }

    fn advance(axes: &mut [Tension; 2], p: &Profile, e: [f32; 2]) {
        for (j, axis) in [&p.hoop, &p.axial].iter().enumerate() {
            axes[j].advance(axis.gauge_mm * (1. + f64::from(e[j])));
        }
    }

    fn force(&self, profile: Option<&Profile>, len: f32, history: bool) -> f32 {
        let e = self.strains(len);
        let (Some(p), Some(axes)) = (profile, &self.history) else {
            return self.width
                * self.weights.dot(Vec2::new(55., 42.))
                * (len / self.rest_len - 1.).max(0.);
        };
        // Same tensile cross term and plane stress contribution as Table::stress.
        let modulus = 2. * p.shear_n_m / (1. - p.poisson);
        let loads = std::array::from_fn(|j| {
            let axis = [&p.hoop, &p.axial][j];
            let height = axis.gauge_mm * (1. + f64::from(e[j]));
            let force = axes[j].trial_force(height, history);
            (1000. * force / axis.width_mm) as f32 * p.stiffness_scale[j]
                + p.coupling_n_m * e[0] * e[1] * e[1 - j]
                + modulus * (e[j] + p.poisson * e[1 - j])
        });
        self.width * self.weights.dot(Vec2::from_array(loads))
    }
}

#[derive(Clone)]
struct BendEdge {
    c: usize,
    d: usize,
    rest_len: f32,
}

#[derive(Clone)]
struct MarkerDef {
    name: &'static str,
    node: usize,
}

#[derive(Clone)]
struct BodyVertex {
    rest_pos: Vec3,
    joints: [u16; 4],
    weights: [f32; 4],
    prev_pos: Vec3,
    curr_pos: Vec3,
    normal: Vec3,
}

#[derive(Clone, Copy)]
struct BodyTri {
    v: [usize; 3],
}

#[derive(Clone, Copy)]
struct ClosestHit {
    tri: usize,
    bary: Vec3,
    point: Vec3,
    normal: Vec3,
    dist_sq: f32,
}

fn closest_point_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, Vec3) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, Vec3::new(1.0, 0.0, 0.0));
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, Vec3::new(0.0, 1.0, 0.0));
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, Vec3::new(1.0 - v, v, 0.0));
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, Vec3::new(0.0, 0.0, 1.0));
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, Vec3::new(1.0 - w, 0.0, w));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, Vec3::new(0.0, 1.0 - w, w));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    (a + ab * v + ac * w, Vec3::new(u, v, w))
}

#[inline]
fn cell_coord(p: Vec3) -> [i32; 3] {
    [
        (p.x / HASH_CELL_M).floor() as i32,
        (p.y / HASH_CELL_M).floor() as i32,
        (p.z / HASH_CELL_M).floor() as i32,
    ]
}

#[derive(Clone, Default)]
struct Neighborhood {
    stretch: Vec<(usize, usize)>,
    bend: Vec<(f32, usize)>,
}

fn outer(u: Vec3) -> Mat3 {
    Mat3::from_cols(u * u.x, u * u.y, u * u.z)
}

// Frictionless and sticking steps satisfy the same normal gap. Interpolate
// their reactions to the dynamic Coulomb cone, including normal/tangent coupling.
fn contact_step(h: Mat3, inv: Mat3, free: Vec3, stick: Vec3, normal: Vec3, mu: f32) -> Vec3 {
    let reaction = h * (stick - free);
    let load = reaction.dot(normal);
    let shear = (reaction - load * normal).length();
    if shear <= mu * load {
        return stick;
    }
    let response = inv * normal;
    let pressure = (stick - free).dot(normal) / normal.dot(response);
    let slide = free + response * pressure;
    if mu == 0. {
        return slide;
    }
    let kinetic = 0.85 * mu;
    let fraction = kinetic * pressure / (shear + kinetic * (pressure - load));
    slide.lerp(stick, fraction.clamp(0., 1.))
}

fn supports_primitive_contacts(recipe: &Recipe, body: &GeneratedMesh) -> bool {
    matches!(BodySource::from_recipe(recipe), Ok(BodySource::Bundled(_)))
        && is_closed_outward_body(body)
}

fn is_closed_outward_body(body: &GeneratedMesh) -> bool {
    let (faces, remainder) = body.indices.as_chunks::<3>();
    if faces.is_empty() || !remainder.is_empty() {
        return false;
    }
    let Some(origin) = body
        .vertices
        .first()
        .map(|v| DVec3::from_array(v.position.map(f64::from)))
    else {
        return false;
    };
    let mut volume6 = 0_f64;
    let mut edges = HashMap::<(u32, u32), (usize, bool, Option<usize>)>::new();
    for (face, &[a, b, c]) in faces.iter().enumerate() {
        let [Some(p), Some(q), Some(r)] = [a, b, c].map(|i| {
            body.vertices
                .get(i as usize)
                .map(|v| DVec3::from_array(v.position.map(f64::from)) - origin)
        }) else {
            return false;
        };
        if !p.is_finite()
            || !q.is_finite()
            || !r.is_finite()
            || (q - p).cross(r - p).length_squared() == 0.
        {
            return false;
        }
        volume6 += p.dot(q.cross(r));
        for (i, j) in [(a, b), (b, c), (c, a)] {
            let forward = i < j;
            let first = edges
                .entry((i.min(j), i.max(j)))
                .or_insert((face, forward, None));
            if first.0 == face {
                continue;
            }
            if first.1 == forward || first.2.replace(face).is_some() {
                return false;
            }
        }
    }
    if !volume6.is_finite() || volume6 <= 0. {
        return false;
    }
    let mut adjacent = vec![Vec::with_capacity(3); faces.len()];
    for (a, _, b) in edges.into_values() {
        let Some(b) = b else { return false };
        adjacent[a].push(b);
        adjacent[b].push(a);
    }
    let mut visited = vec![false; faces.len()];
    let mut stack = vec![0];
    visited[0] = true;
    let mut count = 0;
    while let Some(face) = stack.pop() {
        count += 1;
        for &neighbor in &adjacent[face] {
            if !visited[neighbor] {
                visited[neighbor] = true;
                stack.push(neighbor);
            }
        }
    }
    count == faces.len()
}

// Clip the garment face to the body triangle's infinite prism, retaining
// garment barycentric coordinates. Its deepest point supplies a unilateral
// primitive contact only when the clipped polygon crosses the body plane.
fn face_contact_witness(garment: [Vec3; 3], skin: [Vec3; 3]) -> Option<(f32, Vec3, Vec3)> {
    let garment = garment.map(|p| p.as_dvec3());
    let skin = skin.map(|p| p.as_dvec3());
    let [a, b, c] = skin;
    let normal = (b - a).cross(c - a).try_normalize()?;
    let gaps = DVec3::from_array(garment.map(|p| (p - a).dot(normal)));
    if gaps.min_element() >= 0. || gaps.max_element() < 0. {
        return None;
    }
    let mut polygon = vec![DVec3::X, DVec3::Y, DVec3::Z];
    let mut scratch = Vec::with_capacity(6);
    for (p, q) in [(a, b), (b, c), (c, a)] {
        let side = normal.cross(q - p);
        let signs = DVec3::from_array(garment.map(|g| (g - p).dot(side)));
        let mut previous = *polygon.last()?;
        let mut prev_signed = signs.dot(previous);
        scratch.clear();
        for &current in &polygon {
            let signed = signs.dot(current);
            if (prev_signed >= 0.) != (signed >= 0.) {
                scratch.push(previous.lerp(current, prev_signed / (prev_signed - signed)));
            }
            if signed >= 0. {
                scratch.push(current);
            }
            previous = current;
            prev_signed = signed;
        }
        std::mem::swap(&mut polygon, &mut scratch);
    }
    let worst = *polygon
        .iter()
        .min_by(|x, y| x.dot(gaps).total_cmp(&y.dot(gaps)))?;
    let gap = worst.dot(gaps);
    // Numerical contact tolerance only; do not add any garment thickness.
    if gap >= -1e-7 || polygon.iter().all(|p| p.dot(gaps) < -1e-7) {
        return None;
    }
    Some((-gap as f32, normal.as_vec3(), worst.as_vec3()))
}

/// Deterministic local vertex block descent solver for a stocking's knee or ankle region.
#[derive(Clone)]
pub struct LocalDynamicSolver {
    skin_offset_m: f32,
    config: DynamicConfig,
    skeleton: Skeleton,
    base_pose: PoseParams,
    vert_to_node: Vec<usize>,
    nodes: Vec<Node>,
    profile: Option<Profile>,
    step_penetration: f32,
    total_substeps: u32,
    stretch_edges: Vec<StretchEdge>,
    bend_count: usize,
    bend_scale: f32,
    neighborhoods: Vec<Neighborhood>,
    movable_faces: Vec<[usize; 3]>,
    markers: Vec<MarkerDef>,
    body_verts: Vec<BodyVertex>,
    body_tris: Vec<BodyTri>,
    body_template: GeneratedMesh,
    spatial_hash: HashMap<[i32; 3], Vec<usize>>,
    time_sec: f64,
    last_pose: PoseParams,
    last_palette: SkinPalette,
    active_free_count: usize,
}

impl LocalDynamicSolver {
    pub fn new(
        assets: &StockingAssetSet,
        skeleton: &Skeleton,
        recipe: &Recipe,
        config: DynamicConfig,
    ) -> Self {
        Self::build(&assets.lod0, &assets.body_preview, skeleton, recipe, config, None)
    }

    fn build(
        lod0: &GeneratedMesh,
        body: &GeneratedMesh,
        skeleton: &Skeleton,
        recipe: &Recipe,
        config: DynamicConfig,
        physical: Option<(&[u32], f32)>,
    ) -> Self {
        let reference = Reference::from_recipe(recipe);
        let profile = recipe
            .industrial
            .effective_tension_profile()
            .filter(|p| p.validate().is_ok());
        let areal_density = recipe.industrial.areal_density_kg_m2();
        let bend_scale = (areal_density / REF_AREAL_DENSITY_KG_M2)
            .powf(0.35)
            .clamp(0.65, 1.85);

        // Weld UV-seam vertices deterministically so seams stay watertight.
        let mut weld_map: HashMap<[i32; 3], usize> = HashMap::new();
        let mut nodes: Vec<Node> = Vec::new();
        let mut vert_to_node = Vec::with_capacity(lod0.vertices.len());
        let mut node_mass = Vec::<f32>::new();
        let [free_lo, free_hi] = config.region.free_s_bounds();

        for (i, v) in lod0.vertices.iter().enumerate() {
            // Source identities are mandatory on the guarded path. Only the
            // legacy constructor retains the historical coordinate weld.
            let key = match physical {
                Some((ids, _)) => [ids[i] as i32, 0, 0],
                None => v.position.map(|x| (x * 1e6).round() as i32),
            };
            let idx = *weld_map.entry(key).or_insert_with(|| {
                let p = Vec3::from_array(v.position);
                let n = Vec3::from_array(v.normal);
                let theta = v.uv[0] * std::f32::consts::TAU;
                let id = nodes.len();
                nodes.push(Node {
                    rest_pos: p,
                    rest_normal: n,
                    joints: v.joints,
                    weights: v.weights,
                    s_param: v.s_param,
                    theta,
                    is_left: p.x >= 0.0,
                    inv_mass: 0.0,
                    pos: p,
                    prev_pos: p,
                    vel: Vec3::ZERO,
                    kin_pos: p,
                    predicted: p,
                    ref_tri: None,
                    initial_tangent: Vec2::ZERO,
                    skin_pos: p,
                    gap: 0.0,
                    penetration: 0.0,
                    slip: 0.0,
                    free: false,
                });
                node_mass.push(0.0);
                id
            });
            // Accumulate welded rest normals for smooth averaging.
            nodes[idx].rest_normal += Vec3::from_array(v.normal);
            vert_to_node.push(idx);
        }
        for n in &mut nodes {
            n.rest_normal = n.rest_normal.normalize_or(Vec3::Y);
        }

        // Accumulate deterministic edge & opposite-vertex bending topology.
        let mut edge_order: Vec<(usize, usize)> = Vec::new();
        let mut edge_map: HashMap<(usize, usize), usize> = HashMap::new();
        struct EdgeInfo {
            count: usize,
            opp: [Option<usize>; 2],
            rest_len_sum: f32,
            uv_dir_sum: Vec2,
            area_sum: f32,
            samples: usize,
        }
        let mut edge_infos: Vec<EdgeInfo> = Vec::new();

        for &tri in lod0.indices.as_chunks::<3>().0 {
            let vi = tri.map(|i| i as usize);
            let ni = vi.map(|i| vert_to_node[i]);
            let p = ni.map(|i| nodes[i].rest_pos);
            let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
            if !area.is_finite() || area <= 1e-10 {
                continue;
            }
            for &id in &ni {
                node_mass[id] += area * areal_density / 3.0;
            }
            for (k, (a_idx, b_idx, c_idx)) in
                [(0, 1, 2), (1, 2, 0), (2, 0, 1)].into_iter().enumerate()
            {
                let _ = k;
                let na = ni[a_idx];
                let nb = ni[b_idx];
                let nc = ni[c_idx];
                if na == nb {
                    continue;
                }
                let ekey = (na.min(nb), na.max(nb));
                let ei = *edge_map.entry(ekey).or_insert_with(|| {
                    let id = edge_order.len();
                    edge_order.push(ekey);
                    edge_infos.push(EdgeInfo {
                        count: 0,
                        opp: [None, None],
                        rest_len_sum: 0.0,
                        uv_dir_sum: Vec2::ZERO,
                        area_sum: 0.0,
                        samples: 0,
                    });
                    id
                });
                let info = &mut edge_infos[ei];
                if info.count < 2 {
                    info.opp[info.count] = Some(nc);
                }
                info.count += 1;
                info.area_sum += area;

                let uv_a = Vec2::from_array(lod0.vertices[vi[a_idx]].uv);
                let uv_b = Vec2::from_array(lod0.vertices[vi[b_idx]].uv);
                let mut duv = uv_b - uv_a;
                if duv.x > 0.5 {
                    duv.x -= 1.0;
                } else if duv.x < -0.5 {
                    duv.x += 1.0;
                }
                let edge_len = if let Some(r) = reference {
                    let scaled = duv * Vec2::from_array(r.metres);
                    let l = scaled.length();
                    if l.is_finite() && l > 1e-5 {
                        l
                    } else {
                        nodes[na].rest_pos.distance(nodes[nb].rest_pos)
                    }
                } else {
                    nodes[na].rest_pos.distance(nodes[nb].rest_pos)
                };
                info.rest_len_sum += edge_len;
                // Shared faces traverse each edge in opposite directions.
                let chart = reference.map_or(duv, |r| duv * Vec2::from_array(r.metres));
                let dir = chart.normalize_or_zero();
                info.uv_dir_sum += dir * dir;
                info.samples += 1;
            }
        }

        // Determine free nodes inside the active band, pinning open boundaries.
        let mut boundary = vec![false; nodes.len()];
        for (&(a, b), info) in edge_order.iter().zip(&edge_infos) {
            if info.count != 2 {
                boundary[a] = true;
                boundary[b] = true;
            }
        }
        let mut active_free_count = 0usize;
        for (i, n) in nodes.iter_mut().enumerate() {
            let inside = n.s_param >= free_lo && n.s_param <= free_hi;
            let mass = node_mass[i].max(1e-6);
            if inside && !boundary[i] {
                n.free = true;
                n.inv_mass = 1.0 / mass;
                active_free_count += 1;
            }
        }

        let movable_faces = if supports_primitive_contacts(recipe, body) {
            lod0.indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|triangle| triangle.map(|i| vert_to_node[i as usize]))
                .filter(|&triangle| {
                    let [a, b, c] = triangle;
                    if a == b || b == c || c == a {
                        return false;
                    }
                    let [p, q, r] = triangle.map(|i| nodes[i].rest_pos);
                    triangle.iter().any(|&i| nodes[i].free)
                        && (q - p).cross(r - p).length_squared() > 0.
                })
                .collect()
        } else {
            Vec::new()
        };

        // Build directional anisotropic stretch edges and opposite-vertex bend edges.
        let mut stretch_edges = Vec::new();
        let mut bend_edges = Vec::new();
        for (&(a, b), info) in edge_order.iter().zip(&edge_infos) {
            let free_edge = nodes[a].free || nodes[b].free;
            if free_edge {
                let geom_len = nodes[a].rest_pos.distance(nodes[b].rest_pos).max(1e-5);
                let ref_len = (info.rest_len_sum / info.samples.max(1) as f32).max(1e-5);
                let sum = info.uv_dir_sum.element_sum();
                let weights = if sum > 0. {
                    info.uv_dir_sum / sum
                } else {
                    Vec2::splat(0.5)
                };
                stretch_edges.push(StretchEdge {
                    a,
                    b,
                    rest_len: if profile.is_some() { ref_len } else { geom_len },
                    worn_len: geom_len,
                    preload: 0.,
                    weights,
                    width: info.area_sum / (3. * geom_len),
                    history: None,
                });
            }
            if let [Some(c), Some(d)] = info.opp
                && c != d
                && (nodes[c].free || nodes[d].free)
            {
                let rest_len = nodes[c].rest_pos.distance(nodes[d].rest_pos).max(1e-5);
                bend_edges.push(BendEdge { c, d, rest_len });
            }
        }

        // Build active moving skin collider from `body_preview`.
        let [s_lo, s_hi] = config.region.s_bounds();
        let body_pad = 0.12;
        let body_template = body.clone();
        let body_verts: Vec<BodyVertex> = body_template
            .vertices
            .iter()
            .map(|v| {
                let p = Vec3::from_array(v.position);
                BodyVertex {
                    rest_pos: p,
                    joints: v.joints,
                    weights: v.weights,
                    prev_pos: p,
                    curr_pos: p,
                    normal: Vec3::from_array(v.normal).normalize_or(Vec3::Y),
                }
            })
            .collect();
        let mut body_tris = Vec::new();
        for &tri in body_template.indices.as_chunks::<3>().0 {
            let vi = tri.map(|i| i as usize);
            let in_band = vi.iter().any(|&i| {
                let s = body_template.vertices[i].s_param;
                s >= s_lo - body_pad && s <= s_hi + body_pad
            });
            if in_band {
                body_tris.push(BodyTri { v: vi });
            }
        }
        if body_tris.is_empty() {
            for &tri in body_template.indices.as_chunks::<3>().0 {
                body_tris.push(BodyTri {
                    v: tri.map(|i| i as usize),
                });
            }
        }

        // Select deterministic anatomical markers on the left leg.
        let markers = select_markers(&nodes, config.region);

        let base_pose = recipe.pose.clone();
        let (init_pose, _) = sequence_pose(&base_pose, config.region, 0.0);
        let last_palette = evaluate_motion(skeleton, &init_pose);

        let mut neighborhoods = vec![Neighborhood::default(); nodes.len()];
        for (index, edge) in stretch_edges.iter().enumerate() {
            neighborhoods[edge.a].stretch.push((index, edge.b));
            neighborhoods[edge.b].stretch.push((index, edge.a));
        }
        for edge in &bend_edges {
            neighborhoods[edge.c].bend.push((edge.rest_len, edge.d));
            neighborhoods[edge.d].bend.push((edge.rest_len, edge.c));
        }
        let mut solver = Self {
            skin_offset_m: physical.map_or(SKIN_OFFSET_M, |(_, offset)| offset),
            config,
            skeleton: skeleton.clone(),
            base_pose,
            vert_to_node,
            nodes,
            profile,
            step_penetration: 0.,
            total_substeps: 0,
            stretch_edges,
            bend_count: bend_edges.len(),
            bend_scale,
            neighborhoods,
            movable_faces,
            markers,
            body_verts,
            body_tris,
            body_template,
            spatial_hash: HashMap::new(),
            time_sec: 0.0,
            last_pose: init_pose,
            last_palette,
            active_free_count,
        };
        solver.reset();
        solver
    }

    pub fn config(&self) -> DynamicConfig {
        self.config
    }

    pub fn time_sec(&self) -> f32 {
        self.time_sec as f32
    }

    pub fn current_palette(&self) -> SkinPalette {
        self.last_palette
    }

    pub fn current_pose(&self) -> &PoseParams {
        &self.last_pose
    }

    pub fn active_free_vertices(&self) -> usize {
        self.active_free_count
    }

    pub fn stretch_edge_count(&self) -> usize {
        self.stretch_edges.len()
    }

    pub fn bending_edge_count(&self) -> usize {
        self.bend_count
    }

    pub fn collider_triangle_count(&self) -> usize {
        self.body_tris.len()
    }

    /// Reliably reset simulation state back to the exact straight initial pose.
    pub fn reset(&mut self) {
        self.time_sec = 0.0;
        self.total_substeps = 0;
        let (pose, _) = sequence_pose(&self.base_pose, self.config.region, 0.0);
        self.last_palette = evaluate_motion(&self.skeleton, &pose);
        let mats = palette_mat4s(&self.last_palette);
        self.last_pose = pose;

        for bv in &mut self.body_verts {
            let p = skin_point(bv.rest_pos, &bv.joints, &bv.weights, &mats);
            bv.prev_pos = p;
            bv.curr_pos = p;
        }
        self.recompute_body_normals_and_hash();

        for e in &mut self.stretch_edges {
            e.reset(self.profile.as_ref(), self.config.hysteresis);
        }
        for i in 0..self.nodes.len() {
            let p = skin_point(
                self.nodes[i].rest_pos,
                &self.nodes[i].joints,
                &self.nodes[i].weights,
                &mats,
            );
            let is_free = self.nodes[i].free;
            let hit = if is_free {
                self.closest_skin(p, true)
            } else {
                None
            };
            let bias = hit.map_or(Vec2::ZERO, |h| self.tangent_offset(h.tri, h.bary, p));
            let n = &mut self.nodes[i];
            n.initial_tangent = bias;
            n.pos = p;
            n.prev_pos = p;
            n.kin_pos = p;
            n.vel = Vec3::ZERO;
            n.gap = 0.0;
            n.penetration = 0.0;
            n.slip = 0.0;
            if let Some(hit) = hit {
                n.ref_tri = Some((hit.tri, hit.bary));
                n.skin_pos = hit.point;
                let sd = (p - hit.point).dot(hit.normal) - self.skin_offset_m;
                n.gap = sd.max(0.0);
            } else {
                n.ref_tri = None;
                n.skin_pos = p;
            }
        }
    }

    fn tangent_offset(&self, ti: usize, bary: Vec3, pos: Vec3) -> Vec2 {
        let [a, b, c] = self.body_tris[ti].v.map(|i| &self.body_verts[i]);
        let anchor = a.curr_pos * bary.x + b.curr_pos * bary.y + c.curr_pos * bary.z;
        let normal =
            (a.normal * bary.x + b.normal * bary.y + c.normal * bary.z).normalize_or(Vec3::Y);
        let v = normal
            .cross(b.curr_pos - a.curr_pos)
            .normalize_or(normal.any_orthonormal_vector());
        let d = pos - anchor;
        Vec2::new(d.dot(v.cross(normal)), d.dot(v))
    }

    fn measure_contact(&mut self, i: usize, project: bool) {
        let mut p = self.nodes[i].pos;
        let mut remaining = if project { 4 } else { 0 };
        loop {
            let Some(hit) = self.closest_skin(p, true) else {
                self.nodes[i].gap = 0.;
                self.nodes[i].penetration = 0.;
                break;
            };
            let sd = (p - hit.point).dot(hit.normal) - self.skin_offset_m;
            if remaining == 0 || sd >= -1e-7 || hit.dist_sq > MAX_COLLIDER_DIST_M.powi(2) {
                self.nodes[i].gap = sd.max(0.);
                self.nodes[i].penetration = (-sd).max(0.);
                self.nodes[i].skin_pos = hit.point;
                self.step_penetration = self.step_penetration.max((-sd).max(0.));
                break;
            }
            p -= hit.normal * sd;
            remaining -= 1;
        }
        self.nodes[i].pos = p;
        if let Some((tri, bary)) = self.nodes[i].ref_tri {
            self.nodes[i].slip = self
                .tangent_offset(tri, bary, p)
                .distance(self.nodes[i].initial_tangent);
        }
    }

    // One backward-Euler vertex block with all neighbors held at their latest positions.
    // The trial force is tensile only. Transport the *balancing* preload with the
    // kinematic edge so that rotating a worn edge retains transverse stiffness.
    fn vertex_step(&self, i: usize, inv_dt2: f32) -> Vec3 {
        let node = &self.nodes[i];
        let neighborhood = &self.neighborhoods[i];
        let inertia = inv_dt2 / node.inv_mass;
        let p = node.pos;
        let mut grad = inertia * (p - node.predicted);
        let mut h = Mat3::IDENTITY * inertia;
        for &(k, j) in &neighborhood.stretch {
            let edge = &self.stretch_edges[k];
            let d = p - self.nodes[j].pos;
            let len = d.length();
            if len < 1e-7 {
                continue;
            }
            let axis = (node.kin_pos - self.nodes[j].kin_pos).normalize_or_zero();
            let u = d / len;
            let force = edge.force(self.profile.as_ref(), len, self.config.hysteresis);
            // One-sided secant across 10 micrometres handles loading-branch corners.
            let next = edge.force(self.profile.as_ref(), len + 1e-5, self.config.hysteresis);
            let stiffness = ((next - force) / 1e-5).max(0.);
            grad += force * u - edge.preload * axis;
            let transverse = force / len;
            h += outer(u) * (stiffness - transverse) + Mat3::IDENTITY * transverse;
        }
        let bend = self.config.bending_stiffness * 100. * self.bend_scale;
        for &(rest, j) in &neighborhood.bend {
            let d = p - self.nodes[j].pos;
            let len = d.length().max(1e-7);
            let u = d / len;
            grad += bend * (len - rest) * u;
            // Gauss-Newton curvature remains positive even on compressed diagonals.
            h += outer(u) * bend;
        }
        let inv = h.inverse();
        let free = -(inv * grad);
        if !free.is_finite() {
            return Vec3::ZERO;
        }
        let Some(hit) = self.find_closest_skin(p) else {
            return free;
        };
        let gap = (p - hit.point).dot(hit.normal) - self.skin_offset_m;
        let depth = -gap - free.dot(hit.normal);
        if depth <= 0. {
            return free;
        }
        let tri = &self.body_tris[hit.tri];
        let prev = self.body_verts[tri.v[0]].prev_pos * hit.bary.x
            + self.body_verts[tri.v[1]].prev_pos * hit.bary.y
            + self.body_verts[tri.v[2]].prev_pos * hit.bary.z;
        let relative = p - node.prev_pos - (hit.point - prev);
        let stick = -relative + hit.normal * (relative.dot(hit.normal) - gap);
        contact_step(h, inv, free, stick, hit.normal, self.config.friction)
    }

    fn project_face_contacts(&mut self) {
        let mut candidates = Vec::new();
        for &face in &self.movable_faces {
            let garment = face.map(|i| self.nodes[i].pos);
            let lo = cell_coord(garment[0].min(garment[1]).min(garment[2]));
            let hi = cell_coord(garment[0].max(garment[1]).max(garment[2]));
            candidates.clear();
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        if let Some(list) = self.spatial_hash.get(&[x, y, z]) {
                            candidates.extend_from_slice(list);
                        }
                    }
                }
            }
            candidates.sort_unstable();
            candidates.dedup();
            let mut best = None;
            for &index in &candidates {
                let vertices = self.body_tris[index].v.map(|i| &self.body_verts[i]);
                let skin = vertices.map(|vertex| vertex.curr_pos);
                let facet = (skin[1] - skin[0]).cross(skin[2] - skin[0]);
                let direction = vertices.iter().map(|v| v.normal).sum::<Vec3>();
                if facet.dot(direction) <= 0. {
                    continue;
                }
                let Some((depth, normal, bary)) = face_contact_witness(garment, skin) else {
                    continue;
                };
                if best.is_none_or(|(old, _, _)| depth > old) {
                    best = Some((depth, normal, bary));
                }
            }
            if let Some((depth, normal, bary)) = best {
                let inv_mass = Vec3::from_array(face.map(|i| self.nodes[i].inv_mass));
                let weights = inv_mass * bary;
                let effective = weights.dot(bary);
                if effective <= 0. {
                    continue;
                }
                for (i, weight) in face.into_iter().zip(weights.to_array()) {
                    if weight > 0. {
                        self.nodes[i].pos += normal * (depth * weight / effective).min(0.001);
                    }
                }
            }
        }
    }

    /// Advance the simulation from `self.time_sec` by `dt_sec` along the sequence.
    pub fn step(&mut self, dt_sec: f32) -> MotionPhase {
        self.step_loading(dt_sec, Loading::Direct)
    }

    /// Advance the simulation along a specific decoupled-dynamics validation scenario (#114).
    pub fn step_scenario(&mut self, dt_sec: f32, scenario: DecoupledMotionScenario) -> MotionPhase {
        let loading = match scenario {
            DecoupledMotionScenario::Stationary => Loading::Stationary,
            DecoupledMotionScenario::KneeFlex | DecoupledMotionScenario::AnkleFlex => Loading::Direct,
            DecoupledMotionScenario::CrossedLeg => Loading::CrossedLeg,
        };
        self.step_loading(dt_sec, loading)
    }

    pub fn total_substeps(&self) -> u32 {
        self.total_substeps
    }

    /// Capture an immutable physical state snapshot for one-way render surface transfer (#114).
    /// Never mutates solver state, velocities, contact anchors, or hysteresis history.
    pub fn capture_physical_frame(
        &self,
        rest_lod0: &GeneratedMesh,
    ) -> Result<crate::render_binding::PhysicalFrameSnapshot, String> {
        if rest_lod0.vertices.len() != self.vert_to_node.len() {
            return Err("physical frame rest mesh vertex count does not match solver".into());
        }
        let n_verts = self.vert_to_node.len();
        let mut positions = Vec::with_capacity(n_verts);
        let mut gaps_m = Vec::with_capacity(n_verts);
        let mut penetrations_m = Vec::with_capacity(n_verts);
        let mut slips_m = Vec::with_capacity(n_verts);
        let mut free_mask = Vec::with_capacity(n_verts);

        let mut posed_verts = rest_lod0.vertices.clone();
        let mut hasher = Sha256::new();
        hasher.update(b"reachin-physical-frame-v1\0");
        hasher.update(self.time_sec().to_bits().to_le_bytes());
        hasher.update(self.total_substeps.to_le_bytes());

        for (i, &ni) in self.vert_to_node.iter().enumerate() {
            let n = &self.nodes[ni];
            let p = n.pos.to_array();
            let gap = if n.free { n.gap } else { -1.0 };
            let pen = if n.free { n.penetration } else { 0.0 };
            let slip = if n.free { n.slip } else { 0.0 };
            positions.push(p);
            gaps_m.push(gap);
            penetrations_m.push(pen);
            slips_m.push(slip);
            free_mask.push(n.free);
            posed_verts[i].position = p;
            for coord in p {
                hasher.update(coord.to_bits().to_le_bytes());
            }
            hasher.update(gap.to_bits().to_le_bytes());
            hasher.update(pen.to_bits().to_le_bytes());
        }
        let strain_metrics = crate::strain::vertex_metrics(&posed_verts, &rest_lod0.indices);
        let digest = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();

        Ok(crate::render_binding::PhysicalFrameSnapshot {
            time_sec: self.time_sec(),
            total_substeps: self.total_substeps,
            indices: rest_lod0.indices.clone(),
            positions,
            gaps_m,
            penetrations_m,
            slips_m,
            strain_metrics,
            free_mask,
            state_digest_sha256: digest,
        })
    }

    pub(crate) fn posed_body_surface(&self) -> Option<BodySurface> {
        let body = self.posed_body_mesh();
        (!body.indices.is_empty()).then(|| BodySurface::new(&body))
    }

    fn step_loading(&mut self, dt_sec: f32, loading: Loading) -> MotionPhase {
        self.step_penetration = 0.;
        let remaining = f64::from(SEQUENCE_DURATION_SEC) - self.time_sec;
        if remaining <= 0. {
            return MotionPhase::Return;
        }
        let requested = f64::from(dt_sec.clamp(1.0 / 960.0, 1.0 / 15.0));
        let dt = if remaining <= requested + 1e-7 {
            remaining
        } else {
            requested
        };
        let target_sub_dt = (1.0 / 60.0) / self.config.substeps.clamp(1, 8) as f64;
        let substeps = ((dt / target_sub_dt - 1e-4).ceil().max(1.0) as u32).clamp(1, 32);
        self.total_substeps += substeps;
        let sub_dt = (dt / f64::from(substeps)) as f32;
        let t_start = self.time_sec;
        let mut last_phase = MotionPhase::Extend;

        for step_idx in 0..substeps {
            let t_curr = (t_start + dt * f64::from(step_idx + 1) / f64::from(substeps))
                .min(f64::from(SEQUENCE_DURATION_SEC));
            let (pose, phase, palette) = evaluate_loading_palette(
                &self.skeleton,
                &self.base_pose,
                self.config.region,
                t_curr as f32,
                loading,
            );
            last_phase = phase;
            self.last_palette = palette;
            let mats = palette_mat4s(&self.last_palette);

            // Update moving body collider positions & spatial hash.
            for bv in &mut self.body_verts {
                bv.prev_pos = bv.curr_pos;
                bv.curr_pos = skin_point(bv.rest_pos, &bv.joints, &bv.weights, &mats);
            }
            self.recompute_body_normals_and_hash();

            // Predict stocking node positions.
            for n in &mut self.nodes {
                let kin = skin_point(n.rest_pos, &n.joints, &n.weights, &mats);
                n.kin_pos = kin;
                if n.free && self.config.enabled {
                    n.prev_pos = n.pos;
                    n.pos += n.vel * sub_dt;
                    n.predicted = n.pos;
                } else {
                    n.prev_pos = n.pos;
                    n.pos = kin;
                    n.vel = Vec3::ZERO;
                }
            }

            if self.config.enabled {
                let inv_dt2 = 1. / (sub_dt * sub_dt);
                for _ in 0..self.config.iterations.clamp(1, 32) {
                    for i in 0..self.nodes.len() {
                        if self.nodes[i].free {
                            let step = self.vertex_step(i, inv_dt2);
                            // Limit each local linearization to within the skin envelope.
                            self.nodes[i].pos += 0.8 * step.clamp_length_max(0.001);
                        }
                    }
                }
                self.project_face_contacts();
            }

            self.finish_substep(sub_dt, self.config.enabled);

            self.last_pose = pose;
            self.time_sec = t_curr;
        }

        last_phase
    }

    fn finish_substep(&mut self, sub_dt: f32, project: bool) {
        // Final collision clamp & timestep-invariant exponential velocity damping.
        let base_damp = (1.0 - self.config.damping).clamp(0.0, 1.0);
        let damp = if base_damp <= 0.0 {
            0.0
        } else {
            base_damp.powf(sub_dt / REF_SUB_DT_SEC)
        };
        for i in 0..self.nodes.len() {
            if !self.nodes[i].free {
                continue;
            }
            self.measure_contact(i, project);
            let mut v = ((self.nodes[i].pos - self.nodes[i].prev_pos) / sub_dt) * damp;
            let speed = v.length();
            if speed > MAX_SPEED_M_S {
                v *= MAX_SPEED_M_S / speed;
            }
            self.nodes[i].vel = if v.is_finite() { v } else { Vec3::ZERO };
        }

        // Only the accepted substep contributes to material history.
        if self.config.enabled
            && self.config.hysteresis
            && let Some(p) = &self.profile
        {
            for edge in &mut self.stretch_edges {
                let e = edge.strains(self.nodes[edge.a].pos.distance(self.nodes[edge.b].pos));
                if let Some(axes) = &mut edge.history {
                    StretchEdge::advance(axes, p, e);
                }
            }
        }
    }

    fn recompute_body_normals_and_hash(&mut self) {
        for bv in &mut self.body_verts {
            bv.normal = Vec3::ZERO;
        }
        self.spatial_hash.clear();
        for (ti, tri) in self.body_tris.iter().enumerate() {
            let a = self.body_verts[tri.v[0]].curr_pos;
            let b = self.body_verts[tri.v[1]].curr_pos;
            let c = self.body_verts[tri.v[2]].curr_pos;
            let fn_area = (b - a).cross(c - a);
            for &vi in &tri.v {
                self.body_verts[vi].normal += fn_area;
            }
            let lo = cell_coord(a.min(b).min(c) - Vec3::splat(self.skin_offset_m));
            let hi = cell_coord(a.max(b).max(c) + Vec3::splat(self.skin_offset_m));
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        self.spatial_hash.entry([x, y, z]).or_default().push(ti);
                    }
                }
            }
        }
        for bv in &mut self.body_verts {
            bv.normal = bv.normal.normalize_or(Vec3::Y);
        }
    }

    fn find_closest_skin(&self, p: Vec3) -> Option<ClosestHit> {
        self.closest_skin(p, false)
    }

    fn closest_skin(&self, p: Vec3, measure: bool) -> Option<ClosestHit> {
        let max_d2 = if measure {
            f32::INFINITY
        } else {
            MAX_COLLIDER_DIST_M.powi(2)
        };
        let mut best: Option<ClosestHit> = None;
        let c = cell_coord(p);

        let candidate = |ti: usize, best: &mut Option<ClosestHit>| {
            let [a, b, cv] = self.body_tris[ti].v.map(|i| &self.body_verts[i]);
            let (q, bary) = closest_point_on_tri(p, a.curr_pos, b.curr_pos, cv.curr_pos);
            let d2 = p.distance_squared(q);
            if d2 <= max_d2
                && best.is_none_or(|b| d2 < b.dist_sq || (d2 == b.dist_sq && ti < b.tri))
            {
                let normal = (a.normal * bary.x + b.normal * bary.y + cv.normal * bary.z)
                    .normalize_or(Vec3::Y);
                *best = Some(ClosestHit {
                    tri: ti,
                    bary,
                    point: q,
                    normal,
                    dist_sq: d2,
                });
            }
        };
        // Start in the containing cell. Skip neighbors beyond the best known distance.
        if let Some(list) = self.spatial_hash.get(&c) {
            for &ti in list {
                candidate(ti, &mut best);
            }
        }
        let size = Vec3::splat(HASH_CELL_M);
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let key = [c[0] + dx, c[1] + dy, c[2] + dz];
                    let lo = Vec3::from_array(key.map(|v| v as f32)) * size;
                    if key == c
                        || best
                            .is_some_and(|h| p.distance_squared(p.clamp(lo, lo + size)) > h.dist_sq)
                    {
                        continue;
                    }
                    if let Some(list) = self.spatial_hash.get(&key) {
                        for &ti in list {
                            candidate(ti, &mut best);
                        }
                    }
                }
            }
        }
        if best.is_none_or(|h| h.dist_sq > HASH_CELL_M.powi(2)) {
            for ti in 0..self.body_tris.len() {
                candidate(ti, &mut best);
            }
        }
        best
    }

    /// Write current solved stocking positions into `out`, recompute smooth normals,
    /// and return per-vertex lift gap (metres) above the posed skin.
    pub fn write_posed_mesh(&self, out: &mut GeneratedMesh) -> Vec<f32> {
        let mut gaps = Vec::with_capacity(self.vert_to_node.len());
        for (v, &ni) in out.vertices.iter_mut().zip(&self.vert_to_node) {
            let n = &self.nodes[ni];
            v.position = n.pos.to_array();
            gaps.push(if n.free { n.gap } else { -1.0 });
        }
        crate::mesher::recompute_smooth_normals(out);
        gaps
    }

    /// Write pure kinematic LBS stocking mesh at the current sequence pose.
    pub fn write_kinematic_mesh(&self, out: &mut GeneratedMesh) {
        for (v, &ni) in out.vertices.iter_mut().zip(&self.vert_to_node) {
            v.position = self.nodes[ni].kin_pos.to_array();
        }
        crate::mesher::recompute_smooth_normals(out);
    }

    /// Return the posed body collider mesh at the current sequence time.
    pub fn posed_body_mesh(&self) -> GeneratedMesh {
        let mut mesh = self.body_template.clone();
        for (v, bv) in mesh.vertices.iter_mut().zip(&self.body_verts) {
            v.position = bv.curr_pos.to_array();
            v.normal = bv.normal.to_array();
        }
        mesh
    }

    /// Sample anatomical fabric markers relative to their initial skin anchors.
    pub fn sample_markers(&self, time_sec: f32, phase: MotionPhase) -> Vec<MarkerSample> {
        self.markers
            .iter()
            .map(|m| {
                let n = &self.nodes[m.node];
                let skin_ref = n.ref_tri.map_or(n.skin_pos, |(ti, bary)| {
                    let tri = &self.body_tris[ti];
                    self.body_verts[tri.v[0]].curr_pos * bary.x
                        + self.body_verts[tri.v[1]].curr_pos * bary.y
                        + self.body_verts[tri.v[2]].curr_pos * bary.z
                });
                MarkerSample {
                    name: m.name.to_owned(),
                    time_sec,
                    phase,
                    fabric_pos: n.pos.to_array(),
                    skin_ref_pos: skin_ref.to_array(),
                    slip_mm: n.slip * 1000.0,
                    normal_lift_mm: n.gap * 1000.0,
                }
            })
            .collect()
    }

    // Signed local lift retains the location and polarity of a fold across runs.
    fn compression_lifts(&self) -> impl Iterator<Item = f32> + '_ {
        let [s_lo, s_hi] = self.config.region.free_s_bounds();
        let s_mid = 0.5 * (s_lo + s_hi);
        let mut neighbors = vec![(0_f32, 0_u32); self.nodes.len()];
        for edge in &self.stretch_edges {
            for (i, j) in [(edge.a, edge.b), (edge.b, edge.a)] {
                if self.nodes[j].free {
                    neighbors[i].0 += self.nodes[j].gap;
                    neighbors[i].1 += 1;
                }
            }
        }
        self.nodes.iter().enumerate().filter_map(move |(i, n)| {
            // Compression side: posterior knee popliteal crease / anterior ankle instep.
            let is_compression = match self.config.region {
                DynamicRegion::Knee => n.theta.cos() < -0.25 && (n.s_param - s_mid).abs() < 0.12,
                DynamicRegion::Ankle => n.theta.cos() > 0.25 && (n.s_param - s_mid).abs() < 0.10,
            };
            let (sum, count) = neighbors[i];
            (n.free && is_compression && count > 0).then(|| n.gap - sum / count as f32)
        })
    }

    /// Compute current quantitative summary for the active region.
    pub fn summarize(&self, label: &str, phase: MotionPhase) -> KeyframeSummary {
        let mut slip_sum = 0.0_f32;
        let mut max_slip = 0.0_f32;
        let mut slip_n = 0usize;
        let mut wrinkle_sq_sum = 0.0_f32;
        let mut wrinkle_max = 0.0_f32;
        let mut wrinkle_n = 0usize;
        let mut max_pen = 0.0_f32;
        let mut res_sum = 0.0_f32;
        let mut res_n = 0usize;

        for n in &self.nodes {
            if !n.free {
                continue;
            }
            slip_sum += n.slip;
            max_slip = max_slip.max(n.slip);
            slip_n += 1;
            max_pen = max_pen.max(n.penetration);

            let res = n.pos.distance(n.kin_pos);
            res_sum += res;
            res_n += 1;
        }
        for lift in self.compression_lifts() {
            let wrinkle = lift.abs();
            wrinkle_sq_sum += wrinkle * wrinkle;
            wrinkle_max = wrinkle_max.max(wrinkle);
            wrinkle_n += 1;
        }
        KeyframeSummary {
            label: label.to_owned(),
            time_sec: self.time_sec(),
            phase,
            mean_slip_mm: if slip_n > 0 {
                1000.0 * slip_sum / slip_n as f32
            } else {
                0.0
            },
            max_slip_mm: 1000.0 * max_slip,
            compression_wrinkle_rms_mm: if wrinkle_n > 0 {
                1000.0 * (wrinkle_sq_sum / wrinkle_n as f32).sqrt()
            } else {
                0.0
            },
            compression_wrinkle_max_mm: 1000.0 * wrinkle_max,
            max_penetration_mm: 1000.0 * max_pen,
            residual_deformation_mm: if res_n > 0 {
                1000.0 * res_sum / res_n as f32
            } else {
                0.0
            },
            surface_contact: None,
        }
    }

    fn surface_contact(&self, garment: &GeneratedMesh) -> Option<SurfaceContactSummary> {
        let body = self.posed_body_mesh();
        if body.indices.is_empty() {
            return None;
        }
        let surface = BodySurface::new(&body);
        let mut summary = SurfaceContactSummary::default();
        for &triangle in garment.indices.as_chunks::<3>().0 {
            let nodes = triangle.map(|i| &self.nodes[self.vert_to_node[i as usize]]);
            let group = match nodes.iter().filter(|node| node.free).count() {
                0 => &mut summary.pinned,
                3 => &mut summary.active_band,
                _ => &mut summary.transition,
            };
            group.triangles += 1;
            group.body_surface_contacts +=
                usize::from(surface.intersects_triangle(nodes.map(|node| node.pos)));
        }
        Some(summary)
    }
}

fn select_markers(nodes: &[Node], region: DynamicRegion) -> Vec<MarkerDef> {
    let specs: &[(&'static str, f32, f32)] = match region {
        DynamicRegion::Knee => &[
            ("patella_front", 0.505, 0.0),
            ("popliteal_back", 0.505, std::f32::consts::PI),
            ("medial_knee", 0.505, std::f32::consts::FRAC_PI_2),
            ("lateral_knee", 0.505, -std::f32::consts::FRAC_PI_2),
            ("upper_patella", 0.585, 0.0),
            ("lower_patella", 0.425, 0.0),
        ],
        DynamicRegion::Ankle => &[
            ("instep_front", 0.20, 0.0),
            ("achilles_back", 0.21, std::f32::consts::PI),
            ("medial_malleolus", 0.215, std::f32::consts::FRAC_PI_2),
            ("lateral_malleolus", 0.21, -std::f32::consts::FRAC_PI_2),
        ],
    };

    specs
        .iter()
        .filter_map(|&(name, target_s, target_theta)| {
            let best = nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.free && n.is_left)
                .min_by(|(_, a), (_, b)| {
                    let da = (a.s_param - target_s).powi(2)
                        + (1.0 - (a.theta - target_theta).cos()) * 0.04;
                    let db = (b.s_param - target_s).powi(2)
                        + (1.0 - (b.theta - target_theta).cos()) * 0.04;
                    da.total_cmp(&db)
                })?;
            Some(MarkerDef { name, node: best.0 })
        })
        .collect()
}

/// Output captured from a single validation sequence run.
pub struct SequenceRunOutput {
    pub metrics: DynamicRunMetrics,
    pub markers: Vec<MarkerSample>,
    pub keyframes_stocking: Vec<(String, GeneratedMesh)>,
    pub flex_peak_body: GeneratedMesh,
    pub flex_peak_kinematic: GeneratedMesh,
}

/// Run the full `extend -> flex -> hold -> return` sequence for `config`.
pub fn run_sequence(
    assets: &StockingAssetSet,
    skeleton: &Skeleton,
    recipe: &Recipe,
    config: DynamicConfig,
    label: &str,
    dt_sec: f32,
    capture_meshes: bool,
) -> SequenceRunOutput {
    let solver = LocalDynamicSolver::new(assets, skeleton, recipe, config);
    run_prepared_sequence(
        assets,
        solver,
        label,
        dt_sec,
        capture_meshes,
        Loading::Direct,
        |_, _| {},
    )
}

fn run_prepared_sequence(
    assets: &StockingAssetSet,
    mut solver: LocalDynamicSolver,
    label: &str,
    dt_sec: f32,
    capture_meshes: bool,
    loading: Loading,
    mut observe: impl FnMut(&str, &LocalDynamicSolver),
) -> SequenceRunOutput {
    let config = solver.config;
    let mut total_frames = 0;
    let mut markers = Vec::new();
    let mut keyframes = Vec::new();
    let mut keyframes_stocking = Vec::new();
    let mut peak_max_slip_mm = 0.0_f32;
    let mut peak_compression_wrinkle_mm = 0.0_f32;
    let mut worst_penetration_mm = 0.0_f32;

    let targets = [
        ("extend", 0.20_f32),
        ("flex_peak", 0.90_f32),
        ("hold_end", 1.15_f32),
        ("return_end", SEQUENCE_DURATION_SEC),
    ];
    let mut captured = [false; 4];

    let mut flex_peak_body = assets.body_preview.clone();
    let mut flex_peak_kinematic = assets.lod0.clone();

    let start = Instant::now();
    while solver.time_sec < f64::from(SEQUENCE_DURATION_SEC) {
        total_frames += 1;
        let phase = solver.step_loading(dt_sec, loading);
        let sample_markers = solver.sample_markers(solver.time_sec(), phase);
        for m in &sample_markers {
            peak_max_slip_mm = peak_max_slip_mm.max(m.slip_mm);
        }
        markers.extend(sample_markers);

        let cur = solver.summarize("frame", phase);
        peak_compression_wrinkle_mm =
            peak_compression_wrinkle_mm.max(cur.compression_wrinkle_max_mm);
        worst_penetration_mm = worst_penetration_mm.max(1000. * solver.step_penetration);

        for (i, &(kf_label, kf_t)) in targets.iter().enumerate() {
            if !captured[i]
                && solver.time_sec()
                    >= kf_t
                        - if kf_t == SEQUENCE_DURATION_SEC {
                            0.
                        } else {
                            0.5 * dt_sec
                        }
            {
                captured[i] = true;
                observe(kf_label, &solver);
                let mut keyframe = solver.summarize(kf_label, phase);
                keyframe.surface_contact = solver.surface_contact(&assets.lod0);
                keyframes.push(keyframe);
                if capture_meshes {
                    let mut mesh = assets.lod0.clone();
                    solver.write_posed_mesh(&mut mesh);
                    keyframes_stocking.push((kf_label.to_owned(), mesh));
                    if kf_label == "flex_peak" {
                        flex_peak_body = solver.posed_body_mesh();
                        let mut kin = assets.lod0.clone();
                        solver.write_kinematic_mesh(&mut kin);
                        flex_peak_kinematic = kin;
                    }
                }
            }
        }
    }
    let wall_time_ms = start.elapsed().as_secs_f64() * 1000.0;

    let mut return_residual_mean_mm = 0.0_f32;
    let mut return_residual_max_mm = 0.0_f32;
    let mut free_n = 0usize;
    for n in &solver.nodes {
        if n.free {
            let d = n.pos.distance(n.kin_pos) * 1000.0;
            return_residual_mean_mm += d;
            return_residual_max_mm = return_residual_max_mm.max(d);
            free_n += 1;
        }
    }
    if free_n > 0 {
        return_residual_mean_mm /= free_n as f32;
    }

    let last_markers = solver.sample_markers(solver.time_sec(), MotionPhase::Return);
    let return_marker_slip_mean_mm = if last_markers.is_empty() {
        0.0
    } else {
        last_markers.iter().map(|m| m.slip_mm).sum::<f32>() / last_markers.len() as f32
    };

    let metrics = DynamicRunMetrics {
        label: label.to_owned(),
        region: config.region,
        enabled: config.enabled,
        friction: config.friction,
        hysteresis: config.hysteresis,
        damping: config.damping,
        dt_sec,
        substeps: config.substeps,
        total_substeps: solver.total_substeps,
        iterations: config.iterations,
        total_vertices: assets.lod0.vertices.len(),
        active_free_vertices: solver.active_free_vertices(),
        stretch_edges: solver.stretch_edge_count(),
        bending_edges: solver.bending_edge_count(),
        collider_triangles: solver.collider_triangle_count(),
        frames: total_frames,
        wall_time_ms,
        ms_per_frame: wall_time_ms / total_frames.max(1) as f64,
        peak_max_slip_mm,
        peak_compression_wrinkle_mm,
        worst_penetration_mm,
        return_residual_mean_mm,
        return_residual_max_mm,
        return_marker_slip_mean_mm,
        keyframes,
    };

    SequenceRunOutput {
        metrics,
        markers,
        keyframes_stocking,
        flex_peak_body,
        flex_peak_kinematic,
    }
}

// Compare the same marker at the same 120 Hz observation times on every grid.
// Changing output frequency without halving the actual integration step is not refinement.
fn compare_refinement(
    coarse: &SequenceRunOutput,
    fine: &SequenceRunOutput,
) -> Option<RefinementMetrics> {
    let a = &coarse.metrics;
    let b = &fine.metrics;
    if b.total_substeps != 2 * a.total_substeps || a.frames < 240 || b.frames != 2 * a.frames {
        return None;
    }
    let count = coarse.markers.len() / a.frames;
    if count == 0 || fine.markers.len() != count * b.frames {
        return None;
    }
    let mut squared = 0_f64;
    let mut samples = 0;
    for frame in 1..=240 {
        let i = (frame * a.frames / 240 - 1) * count;
        let j = (frame * b.frames / 240 - 1) * count;
        for (x, y) in coarse.markers[i..i + count]
            .iter()
            .zip(&fine.markers[j..j + count])
        {
            if x.name != y.name || (x.time_sec - y.time_sec).abs() > 1e-6 {
                return None;
            }
            let delta = Vec3::from_array(x.fabric_pos) - Vec3::from_array(y.fabric_pos);
            squared += f64::from(delta.length_squared());
            samples += 1;
        }
    }
    Some(RefinementMetrics {
        coarse_hz: a.total_substeps / 2,
        fine_hz: b.total_substeps / 2,
        marker_samples: samples,
        trajectory_rms_mm: 1000. * (squared / samples as f64).sqrt() as f32,
        peak_slip_delta_mm: (a.peak_max_slip_mm - b.peak_max_slip_mm).abs(),
        wrinkle_delta_mm: (a.peak_compression_wrinkle_mm - b.peak_compression_wrinkle_mm).abs(),
        return_residual_delta_mm: (a.return_residual_mean_mm - b.return_residual_mean_mm).abs(),
    })
}

struct HistoryField {
    label: String,
    time_sec: f32,
    positions: Vec<Vec3>,
    lifts: Vec<f32>,
}

impl HistoryField {
    fn capture(label: &str, solver: &LocalDynamicSolver) -> Self {
        Self {
            label: label.into(),
            time_sec: solver.time_sec(),
            positions: solver
                .nodes
                .iter()
                .filter(|n| n.free)
                .map(|n| n.pos)
                .collect(),
            lifts: solver.compression_lifts().collect(),
        }
    }

    fn subtract(mut self, other: &Self) -> Self {
        assert_eq!(self.label, other.label);
        assert!((self.time_sec - other.time_sec).abs() < 1e-6);
        assert_eq!(self.positions.len(), other.positions.len());
        assert_eq!(self.lifts.len(), other.lifts.len());
        for (p, q) in self.positions.iter_mut().zip(&other.positions) {
            *p -= *q;
        }
        for (x, y) in self.lifts.iter_mut().zip(&other.lifts) {
            *x -= *y;
        }
        self
    }

    fn position_rms(&self) -> f32 {
        let sum: f64 = self
            .positions
            .iter()
            .map(|p| f64::from(p.length_squared()))
            .sum();
        1000. * (sum / self.positions.len() as f64).sqrt() as f32
    }

    fn wrinkle_rms(&self) -> Option<f32> {
        let sum: f64 = self.lifts.iter().map(|x| f64::from(*x).powi(2)).sum();
        (!self.lifts.is_empty()).then(|| 1000. * (sum / self.lifts.len() as f64).sqrt() as f32)
    }

    fn compare(self, coarse: &Self, alternative: &str) -> HistoryComparison {
        let position_rms_mm = self.position_rms();
        let wrinkle_rms_mm = self.wrinkle_rms();
        let change = self.subtract(coarse);
        HistoryComparison {
            alternative: alternative.into(),
            keyframe: change.label.clone(),
            time_sec: change.time_sec,
            coarse_hz: 480,
            fine_hz: 960,
            free_nodes: change.positions.len(),
            compression_nodes: change.lifts.len(),
            position_rms_mm,
            position_refinement_rms_mm: change.position_rms(),
            wrinkle_rms_mm,
            wrinkle_refinement_rms_mm: change.wrinkle_rms(),
        }
    }
}

/// Run the full baseline + ablation + timestep sweep report for Issue #24.
pub fn run_experiment_suite(
    assets: &StockingAssetSet,
    skeleton: &Skeleton,
    recipe: &Recipe,
    preset: &str,
    region: DynamicRegion,
    base_dt_sec: f32,
    run_ablation: bool,
) -> Result<(DynamicExperimentReport, SequenceRunOutput), String> {
    let base_cfg = recipe.industrial.dynamics.unwrap_or(DynamicConfig {
        enabled: true,
        region,
        ..DynamicConfig::default()
    });

    let primary_cfg = DynamicConfig {
        enabled: true,
        region,
        ..base_cfg
    };
    let solver = LocalDynamicSolver::new(assets, skeleton, recipe, primary_cfg);
    if solver.active_free_vertices() == 0 {
        return Err(format!(
            "The {} region has no free garment vertices; choose a covered region or a longer cut",
            region.label()
        ));
    }

    let mut baseline_cfg = base_cfg;
    baseline_cfg.enabled = false;
    baseline_cfg.region = region;
    let baseline = run_sequence(
        assets,
        skeleton,
        recipe,
        baseline_cfg,
        "kinematic_baseline",
        base_dt_sec,
        false,
    )
    .metrics;

    let primary_out = run_prepared_sequence(
        assets,
        solver,
        "default_dynamic",
        base_dt_sec,
        true,
        Loading::Direct,
        |_, _| {},
    );

    let mut ablations = Vec::new();
    let mut timestep_sweep = Vec::new();
    let mut refinement = Vec::new();
    let mut history_comparison = Vec::new();
    let mut history_runs = Vec::new();
    if run_ablation {
        for (label, friction, hysteresis, damping) in [
            ("low_friction", 0.05, true, 0.02),
            ("high_friction", 0.65, true, 0.02),
            ("elastic_no_hysteresis", 0.05, false, 0.02),
            ("undamped_low_friction", 0.05, true, 0.0),
        ] {
            let mut cfg = primary_cfg;
            cfg.friction = friction;
            cfg.hysteresis = hysteresis;
            cfg.damping = damping;
            ablations.push(
                run_sequence(assets, skeleton, recipe, cfg, label, base_dt_sec, false).metrics,
            );
        }
        let mut previous = None;
        let mut coarse_fields = [Vec::new(), Vec::new()];
        for (label, dt) in [
            ("dt_1_60s", 1.0 / 60.0),
            ("dt_1_120s", 1.0 / 120.0),
            ("dt_1_240s", 1.0 / 240.0),
            ("dt_1_480s", 1.0 / 480.0),
            ("dt_1_960s", 1.0 / 960.0),
        ] {
            let run = if dt <= 1. / 480. {
                // At both rates even the maximum configured substeps give one step/frame.
                let sample = |name: &str, loading| {
                    let mut fields = Vec::new();
                    let solver = LocalDynamicSolver::new(assets, skeleton, recipe, primary_cfg);
                    let out = run_prepared_sequence(
                        assets,
                        solver,
                        name,
                        dt,
                        false,
                        loading,
                        |key, solver| fields.push(HistoryField::capture(key, solver)),
                    );
                    (out, fields)
                };
                let (direct, reference) = sample(label, Loading::Direct);
                for ((name, loading), coarse) in [
                    ("reload", Loading::Reload),
                    ("stationary", Loading::Stationary),
                ]
                .into_iter()
                .zip(&mut coarse_fields)
                {
                    let (alternative, fields) = sample(&format!("{name}_{label}"), loading);
                    history_runs.push(alternative.metrics);
                    // The stationary control only shares the two straight poses.
                    let differences = fields
                        .into_iter()
                        .zip(&reference)
                        .filter(|(a, _)| {
                            loading != Loading::Stationary
                                || matches!(a.label.as_str(), "extend" | "return_end")
                        })
                        .map(|(a, b)| a.subtract(b));
                    if dt == 1. / 480. {
                        coarse.extend(differences);
                    } else {
                        history_comparison.extend(
                            differences.zip(coarse).map(|(fine, c)| fine.compare(c, name)),
                        );
                    }
                }
                direct
            } else {
                run_sequence(assets, skeleton, recipe, primary_cfg, label, dt, false)
            };
            if let Some(coarse) = previous.as_ref()
                && let Some(delta) = compare_refinement(coarse, &run)
            {
                refinement.push(delta);
            }
            if let Some(coarse) = previous.replace(run) {
                timestep_sweep.push(coarse.metrics);
            }
        }
        if let Some(last) = previous {
            timestep_sweep.push(last.metrics);
        }
    }

    let report = DynamicExperimentReport {
        version: 1,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        cpu_threads: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        preset: preset.to_owned(),
        region,
        baseline,
        primary: primary_out.metrics.clone(),
        ablations,
        timestep_sweep,
        refinement,
        history_comparison,
        history_runs,
        limits: vec![
            "Implicit vertex block descent. Refinement compares matched marker positions at 120 Hz.".into(),
            "Local knee/ankle band only; rest of garment is kinematically pinned to LBS.".into(),
            "Uses nominal friction, bending, and damping defaults until #19 target-hosiery dynamic calibration.".into(),
            "Primitive contact is limited to bundled outward closed body meshes. Other body inputs use vertex contact only.".into(),
            "Reported penetration depth uses free vertices and the 1.4 mm contact envelope.".into(),
            "Keyframe surface contacts count triangles touching or crossing the posed body; this does not measure depth, enclosed triangles, between-frame tunneling, or cloth self-collision.".into(),
            "Static exports remain unchanged when dynamics are disabled.".into(),
        ],
    };

    Ok((report, primary_out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::{find_preset, industrial::IndustrialSpec};

    #[test]
    fn reload_changes_only_the_loading_window() {
        let base = find_preset("sheer_20d_black").unwrap().pose;
        for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
            for tick in 0..=1920 {
                let t = tick as f32 / 960.;
                let direct = sequence_pose(&base, region, t);
                let reload = motion_pose(&base, region, t, Loading::Reload);
                let still = motion_pose(&base, region, t, Loading::Stationary);
                assert_eq!(still.0, sequence_pose(&base, region, 0.).0);
                assert_eq!(direct.1, reload.1);
                if t <= 0.25 || t >= 0.85 {
                    assert_eq!(direct.0, reload.0);
                }
                if tick == 480 || tick == 576 {
                    let amount = reload.0.knee_bend + reload.0.heel_arch;
                    let expected = if tick == 480 { 0.6 } else { 0.4 };
                    assert!((amount - expected).abs() < 1e-6);
                }
            }
        }
    }

    #[test]
    fn kinematic_control_has_no_memory_at_matched_poses() {
        let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
        let cfg = DynamicConfig::default();
        assert!(!cfg.enabled);
        let sample = |loading| {
            let solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
            let mut fields = Vec::new();
            run_prepared_sequence(
                &assets, solver, "control", 1. / 60., false, loading,
                |key, solver| fields.push(HistoryField::capture(key, solver)),
            );
            fields
        };
        let direct = sample(Loading::Direct);
        assert_eq!(direct.len(), 4);
        for (a, b) in sample(Loading::Reload).into_iter().zip(&direct) {
            let delta = a.subtract(b);
            assert_eq!(delta.position_rms(), 0.);
            assert_eq!(delta.wrinkle_rms(), Some(0.));
        }
        for (a, b) in sample(Loading::Stationary).into_iter().zip(&direct) {
            let straight = matches!(a.label.as_str(), "extend" | "return_end");
            assert_eq!(a.subtract(b).position_rms() == 0., straight);
        }
    }

    #[test]
    fn history_refinement_compares_fields_before_taking_norms() {
        let field = |sign: f32| HistoryField {
            label: "hold_end".into(),
            time_sec: 1.15,
            positions: vec![Vec3::X * sign * 0.001],
            lifts: vec![sign * 0.002, -sign * 0.002],
        };
        let result = field(1.).compare(&field(-1.), "reload");
        assert_eq!(result.position_rms_mm, 1.);
        assert_eq!(result.position_refinement_rms_mm, 2.);
        assert_eq!(result.wrinkle_rms_mm, Some(2.));
        assert_eq!(result.wrinkle_refinement_rms_mm, Some(4.));
        let mut missing = field(0.);
        missing.lifts.clear();
        assert_eq!(missing.wrinkle_rms(), None);
    }

    #[test]
    fn primitive_contacts_reject_untrusted_body_and_degenerate_welded_faces() {
        let (mut assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
        let cfg = recipe.industrial.dynamics.unwrap();
        let supported = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
        assert!(supports_primitive_contacts(&recipe, &assets.body_preview));
        let &[a, b, _] = assets
            .lod0
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .find(|face| {
                face.iter().all(|&i| supported.nodes[supported.vert_to_node[i as usize]].free)
            })
            .expect("reference knee has active faces");
        let duplicate = assets.lod0.vertices.len() as u32;
        assets.lod0.vertices.push(assets.lod0.vertices[a as usize]);
        assets.lod0.indices.extend_from_slice(&[a, duplicate, b]);
        let with_duplicate = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
        assert!(!supported.movable_faces.is_empty());
        assert_eq!(with_duplicate.movable_faces, supported.movable_faces);

        let mut external = recipe.clone();
        external.body_mesh_path = Some("external.obj".into());
        assert!(!supports_primitive_contacts(&external, &assets.body_preview));
        let fallback = LocalDynamicSolver::new(&assets, &skeleton, &external, cfg);
        assert!(fallback.movable_faces.is_empty());

        let mut reversed = assets.body_preview.clone();
        for triangle in reversed.indices.as_chunks_mut::<3>().0 {
            triangle.swap(0, 1);
        }
        assert!(!supports_primitive_contacts(&recipe, &reversed));
        assets.body_preview.indices.truncate(assets.body_preview.indices.len() - 3);
        assert!(!supports_primitive_contacts(&recipe, &assets.body_preview));
        let fallback = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
        assert!(fallback.movable_faces.is_empty());
    }

    #[test]
    fn primitive_witness_finds_crossings_between_projected_corners() {
        let skin = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let garment = [
            Vec3::new(-0.4, 0.3, -0.2),
            Vec3::new(1.5, 0.3, 0.3),
            Vec3::new(0.4, 1.4, 0.2),
        ];
        let (depth, normal, bary) = face_contact_witness(garment, skin).unwrap();
        assert!(depth > 0.09);
        assert_eq!(normal, Vec3::Z);
        assert!(bary.min_element() >= 0.);
        assert!((bary.element_sum() - 1.).abs() < 1e-6);
        let point = garment[0] * bary.x + garment[1] * bary.y + garment[2] * bary.z;
        assert!(point.x >= -1e-6 && point.y >= -1e-6 && point.x + point.y <= 1. + 1e-6);
        assert!((point.z + depth).abs() < 1e-6);
        for translation in [3. * Vec3::X, Vec3::Z, -Vec3::Z] {
            assert!(face_contact_witness(garment.map(|p| p + translation), skin).is_none());
        }
    }

    #[test]
    fn contact_reactions_obey_the_coulomb_cone() {
        let h = Mat3::from_cols(Vec3::new(3., 1., 0.), Vec3::new(1., 2., 0.), Vec3::Z);
        let normal = Vec3::Y;
        let free = Vec3::new(0., -0.002, 0.);
        for mu in [0., 0.35, 1.] {
            let step = contact_step(h, h.inverse(), free, Vec3::ZERO, normal, mu);
            let reaction = h * (step - free);
            assert!(step.y.abs() < 1e-8 && reaction.y > 0.);
            if mu == 1. {
                assert_eq!(step, Vec3::ZERO);
            } else {
                assert!((reaction.x.abs() / reaction.y - 0.85 * mu).abs() < 1e-5);
            }
        }
    }

    // Sixteen full sequences are expensive without optimization. Exercise all
    // four region/body combinations in the release validation suite.
    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "run in release mode for the full refinement sweep"
    )]
    fn trajectory_converges_under_step_halving() {
        for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
            let (assets, skeleton, recipe) = test_fixture(region);
            let bundled = reachin_body::BodySource::BUNDLED_DEFAULT.load().unwrap();
            let imported = crate::generate_stocking_assets_for_body(&recipe, bundled.as_ref());
            for (mesh, rig) in [(&assets, &skeleton), (&imported, bundled.skeleton())] {
                let cfg = recipe.industrial.dynamics.unwrap();
                let run =
                    |hz: f32| run_sequence(mesh, rig, &recipe, cfg, "refinement", 1. / hz, false);
                let mut coarse = run(120.);
                let mut previous = f32::INFINITY;
                for hz in [240., 480., 960.] {
                    let fine = run(hz);
                    let pair = compare_refinement(&coarse, &fine).unwrap();
                    assert_eq!(pair.fine_hz, hz as u32);
                    assert!(pair.marker_samples > 0);
                    assert!(pair.trajectory_rms_mm < previous, "{region:?}: {pair:?}");
                    assert!(fine.metrics.worst_penetration_mm < 0.05);
                    if hz == 960. {
                        assert!(pair.trajectory_rms_mm < 0.1, "{pair:?}");
                        assert!(pair.peak_slip_delta_mm < 0.1, "{pair:?}");
                        assert!(pair.wrinkle_delta_mm < 0.05, "{pair:?}");
                        assert!(pair.return_residual_delta_mm < 0.05, "{pair:?}");
                    }
                    previous = pair.trajectory_rms_mm;
                    coarse = fine;
                }
            }
        }
    }

    pub(super) fn test_fixture(region: DynamicRegion) -> (StockingAssetSet, Skeleton, Recipe) {
        use std::sync::OnceLock;
        static KNEE: OnceLock<(StockingAssetSet, Skeleton, Recipe)> = OnceLock::new();
        static ANKLE: OnceLock<(StockingAssetSet, Skeleton, Recipe)> = OnceLock::new();
        let build = || {
            let mut recipe = find_preset("sheer_20d_black").unwrap();
            let mut spec =
                IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
            spec.dynamics = Some(DynamicConfig {
                enabled: true,
                region,
                ..DynamicConfig::default()
            });
            recipe.industrial = spec;
            let body = reachin_body::BodySource::BUNDLED_DEFAULT.load().unwrap();
            let skeleton = body.skeleton().clone();
            let assets = crate::generate_stocking_assets_for_body(&recipe, body.as_ref());
            (assets, skeleton, recipe)
        };
        match region {
            DynamicRegion::Knee => KNEE.get_or_init(build).clone(),
            DynamicRegion::Ankle => ANKLE.get_or_init(build).clone(),
        }
    }

    #[test]
    fn shared_edges_keep_material_axes_and_unloading_history() {
        for region in [DynamicRegion::Knee, DynamicRegion::Ankle] {
            let (assets, skeleton, recipe) = test_fixture(region);
            let cfg = recipe.industrial.dynamics.unwrap();
            let mut solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
            let edges = &mut solver.stretch_edges;
            for axis in [0, 1] {
                assert!(edges.iter().filter(|e| e.weights[axis] > 0.85).count() > edges.len() / 20);
            }
            assert!(edges.iter().any(|e| e.weights.min_element() > 0.01));
            let p = solver.profile.as_ref().unwrap();
            let edge = edges.iter_mut().find(|e| e.weights.x > 0.85).unwrap();
            let len = edge.rest_len * 1.2;
            let elastic = edge.force(Some(p), len, false);
            StretchEdge::advance(edge.history.as_mut().unwrap(), p, [0.8, 0.]);
            assert!(edge.force(Some(p), len, true) < elastic);
            assert_eq!(edge.force(Some(p), len, false), elastic);
        }
    }

    #[test]
    fn normal_motion_and_uniform_lift_are_not_slip_or_wrinkles() {
        let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
        let cfg = recipe.industrial.dynamics.unwrap();
        let mut solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
        let i = solver.markers[0].node;
        let p = solver.nodes[i].pos;
        let normal = solver.find_closest_skin(p).unwrap().normal;
        solver.nodes[i].pos += normal * 0.005;
        solver.measure_contact(i, false);
        assert!(solver.nodes[i].slip < 1e-6);
        solver.nodes[i].pos += normal.any_orthonormal_vector() * 0.003;
        solver.measure_contact(i, false);
        assert!((solver.nodes[i].slip - 0.003).abs() < 1e-6);
        for n in &mut solver.nodes {
            n.gap = 0.005;
        }
        assert!(
            solver
                .summarize("uniform", MotionPhase::Extend)
                .compression_wrinkle_max_mm
                < 1e-4
        );

        solver.reset();
        for _ in 0..15 {
            solver.step(0.061);
        }
        for n in solver.nodes.iter().filter(|n| n.free) {
            let hit = solver.closest_skin(n.pos, true).unwrap();
            let depth = (SKIN_OFFSET_M - (n.pos - hit.point).dot(hit.normal)).max(0.);
            assert_eq!(n.penetration, depth);
            assert!(depth <= solver.step_penetration);
        }
        while solver.time_sec() < SEQUENCE_DURATION_SEC {
            solver.step(0.061);
        }
        assert_eq!(solver.time_sec(), 2.);
    }

    #[test]
    fn dynamic_sequence_produces_keyframes_and_marker_slip() {
        let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
        let cfg = recipe.industrial.dynamics.unwrap();
        let a = run_sequence(&assets, &skeleton, &recipe, cfg, "a", 1.0 / 60.0, true);
        let b = run_sequence(&assets, &skeleton, &recipe, cfg, "b", 1.0 / 60.0, false);

        assert_eq!(a.metrics.keyframes.len(), 4);
        assert!(a.metrics.keyframes[0].mean_slip_mm < 0.05);
        assert_eq!(a.keyframes_stocking.len(), 4);
        assert!(a.metrics.active_free_vertices > 20);
        assert!(
            a.metrics.worst_penetration_mm < 1.0,
            "pen={}",
            a.metrics.worst_penetration_mm
        );
        assert!(
            a.metrics.peak_max_slip_mm > 0.05,
            "slip={}",
            a.metrics.peak_max_slip_mm
        );
        assert!(
            a.metrics.peak_compression_wrinkle_mm > 0.05,
            "wrinkle={}",
            a.metrics.peak_compression_wrinkle_mm
        );
        // Deterministic replay must match bit-for-bit.
        assert_eq!(
            a.metrics.peak_max_slip_mm.to_bits(),
            b.metrics.peak_max_slip_mm.to_bits()
        );
        assert_eq!(
            a.metrics.return_residual_mean_mm.to_bits(),
            b.metrics.return_residual_mean_mm.to_bits()
        );
    }

    #[test]
    fn friction_hysteresis_and_damping_have_distinct_effects() {
        let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
        let base = recipe.industrial.dynamics.unwrap();
        let run = |friction, hysteresis, damping| {
            let mut cfg = base;
            cfg.friction = friction;
            cfg.hysteresis = hysteresis;
            cfg.damping = damping;
            run_sequence(&assets, &skeleton, &recipe, cfg, "run", 1.0 / 60.0, false).metrics
        };

        let low = run(0.05, true, 0.02);
        let high = run(0.65, true, 0.02);
        let elastic = run(0.05, false, 0.02);
        let undamped = run(0.05, true, 0.0);

        assert!(
            (low.return_residual_mean_mm - high.return_residual_mean_mm).abs() > 1e-4
                || (low.peak_max_slip_mm - high.peak_max_slip_mm).abs() > 1e-3,
            "friction did not affect slip/residual: low={low:?} high={high:?}"
        );
        assert!(
            (low.return_residual_mean_mm - elastic.return_residual_mean_mm).abs() > 1e-4
                || (low.peak_compression_wrinkle_mm - elastic.peak_compression_wrinkle_mm).abs()
                    > 1e-4,
            "hysteresis did not affect unloading response: hyst={low:?} elastic={elastic:?}"
        );
        assert!(
            (low.peak_max_slip_mm - undamped.peak_max_slip_mm).abs() > 1e-4
                || (low.return_residual_mean_mm - undamped.return_residual_mean_mm).abs() > 1e-4,
            "damping did not affect dynamics: damped={low:?} undamped={undamped:?}"
        );
    }

    #[test]
    fn timestep_stability_and_reset_reliability() {
        let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Knee);
        let cfg = recipe.industrial.dynamics.unwrap();
        let dt60 = run_sequence(&assets, &skeleton, &recipe, cfg, "60", 1.0 / 60.0, false).metrics;
        let out120 = run_sequence(&assets, &skeleton, &recipe, cfg, "120", 1.0 / 120.0, false);
        let out240 = run_sequence(&assets, &skeleton, &recipe, cfg, "240", 1.0 / 240.0, false);
        let pair = compare_refinement(&out120, &out240).unwrap();
        assert_eq!(pair.marker_samples, 240 * 6);
        assert!(pair.trajectory_rms_mm < 1.);
        let dt120 = out120.metrics;
        let dt240 = out240.metrics;
        assert_eq!(dt60.total_substeps, 240);
        assert_eq!(dt120.total_substeps, 240);
        assert_eq!(dt240.total_substeps, 480);
        let mut fine = LocalDynamicSolver::new(
            &assets,
            &skeleton,
            &recipe,
            DynamicConfig { substeps: 8, ..cfg },
        );
        fine.step(1. / 15.);
        assert_eq!(fine.total_substeps, 32);
        fine.reset();
        assert_eq!(fine.total_substeps, 0);
        assert!(dt60.worst_penetration_mm.is_finite() && dt60.worst_penetration_mm < 1.0);
        assert!(dt120.worst_penetration_mm.is_finite() && dt120.worst_penetration_mm < 1.0);
        assert!(dt240.worst_penetration_mm.is_finite() && dt240.worst_penetration_mm < 1.0);
        assert!(
            (dt60.peak_max_slip_mm - dt120.peak_max_slip_mm).abs() < 1.0,
            "dt60={} vs dt120={}",
            dt60.peak_max_slip_mm,
            dt120.peak_max_slip_mm
        );
        assert!(
            (dt60.peak_max_slip_mm - dt240.peak_max_slip_mm).abs() < 2.0,
            "dt60={} vs dt240={}",
            dt60.peak_max_slip_mm,
            dt240.peak_max_slip_mm
        );

        let mut solver = LocalDynamicSolver::new(&assets, &skeleton, &recipe, cfg);
        for _ in 0..30 {
            solver.step(1.0 / 60.0);
        }
        let mid1 = solver.sample_markers(solver.time_sec(), MotionPhase::Flex);
        solver.reset();
        assert_eq!(solver.time_sec(), 0.0);
        for _ in 0..30 {
            solver.step(1.0 / 60.0);
        }
        let mid2 = solver.sample_markers(solver.time_sec(), MotionPhase::Flex);
        assert_eq!(mid1, mid2);
    }

    #[test]
    fn ankle_region_sequence_and_disabled_fallback() {
        let (assets, skeleton, recipe) = test_fixture(DynamicRegion::Ankle);
        let mut cfg = recipe.industrial.dynamics.unwrap();
        let out = run_sequence(&assets, &skeleton, &recipe, cfg, "ankle", 1.0 / 60.0, false);
        assert!(out.metrics.active_free_vertices > 20);
        assert!(out.metrics.worst_penetration_mm < 1.0);

        cfg.enabled = false;
        let off = run_sequence(&assets, &skeleton, &recipe, cfg, "off", 1.0 / 60.0, false);
        assert!(!off.metrics.enabled);
        assert!(off.markers.iter().any(|m| m.slip_mm > 0.));
        assert!(off.markers.iter().all(|m| m.slip_mm.is_finite()));
        assert_eq!(off.metrics.return_residual_mean_mm, 0.0);
    }
}

#[cfg(test)]
mod audit;
