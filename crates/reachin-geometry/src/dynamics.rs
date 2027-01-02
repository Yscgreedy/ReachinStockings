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

mod builder;
mod contact_geom;
pub mod guarded;
mod sequence;

use std::collections::HashMap;

use glam::{Mat3, Vec2, Vec3};
use reachin_body::{
    BodySource, Skeleton,
    pose::{SkinPalette, evaluate_motion, evaluate_motion_blended},
};
use reachin_core::{
    PoseParams, PosePreset, Recipe,
    dynamics::{
        DecoupledMotionScenario, DynamicConfig, DynamicRegion, KeyframeSummary, MarkerSample,
        MotionPhase, SurfaceContactSummary,
    },
    tension::Profile,
};
use sha2::{Digest, Sha256};

use contact_geom::{
    BodyTri, BodyVertex, ClosestHit, HASH_CELL_M, MarkerDef, Neighborhood, Node, StretchEdge,
    cell_coord, closest_point_on_tri, contact_step, face_contact_witness, is_closed_outward_body,
    outer,
};
#[cfg(test)]
use contact_geom::{supports_primitive_contacts};
pub use sequence::{SequenceRunOutput, run_experiment_suite, run_sequence};
#[cfg(test)]
use sequence::{HistoryField, compare_refinement, run_prepared_sequence};

use crate::{GeneratedMesh, conformal_clearance::BodySurface};

/// Duration of the fixed `extend -> flex -> hold -> return` validation sequence (seconds).
pub const SEQUENCE_DURATION_SEC: f32 = 2.0;

/// Garment collision envelope offset above the posed body surface (metres).
pub(crate) const SKIN_OFFSET_M: f32 = 0.0014;

/// Reference areal density used to normalize bending stiffness scaling (kg / m²).
const REF_AREAL_DENSITY_KG_M2: f32 = 0.0288;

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

pub(crate) use crate::skin_palette::{palette_mat4s, skin_point};

/// Immutable per-frame physical state captured from `LocalDynamicSolver`.
#[derive(Debug, Clone)]
pub struct PhysicalFrameSnapshot {
    pub time_sec: f32,
    pub total_substeps: u32,
    pub indices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
    pub gaps_m: Vec<f32>,
    pub penetrations_m: Vec<f32>,
    pub slips_m: Vec<f32>,
    pub strain_metrics: Vec<[f32; 4]>,
    pub free_mask: Vec<bool>,
    pub state_digest_sha256: String,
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
    ) -> Result<PhysicalFrameSnapshot, String> {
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

        Ok(PhysicalFrameSnapshot {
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
        crate::mesh_types::recompute_smooth_normals(out);
        gaps
    }

    /// Write pure kinematic LBS stocking mesh at the current sequence pose.
    pub fn write_kinematic_mesh(&self, out: &mut GeneratedMesh) {
        for (v, &ni) in out.vertices.iter_mut().zip(&self.vert_to_node) {
            v.position = self.nodes[ni].kin_pos.to_array();
        }
        crate::mesh_types::recompute_smooth_normals(out);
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod audit;
