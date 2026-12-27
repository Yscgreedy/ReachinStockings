//! MetaHuman / external body mesh importer foundation.
//!
//! Loads Wavefront OBJ and minimal glTF 2.0 binary (`.glb`) lower-body meshes,
//! automatically calibrates anatomical landmarks (sole, ankle pinch, calf apex,
//! knee, crotch, waist), and implements [`BodyProfile`] via cylindrical
//! ray-triangle / nearest-surface projection.

mod semantic_import;
pub use semantic_import::SemanticBody;

use std::f32::consts::PI;
use std::fs;
use std::path::Path;

use glam::Vec3;
use reachin_core::{BodyInputOrientation, BodySurfaceDomain, ExternalBodyInput};
use serde_json::Value;

use crate::{
    BodyAlignment, BodyNormalization, BodyPositionSpace, BodyProfile, BodyScenePlacement, LegSide,
    SquishBand, SurfaceSample,
    alignment::{explicit_to_canonical_axes, glb_scene_placement},
    skeleton::{Joint, Skeleton, bones},
};

/// Automatically detected lower-body anatomical landmarks in meters (Y-up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyLandmarks {
    pub sole_y: f32,
    pub ankle_y: f32,
    pub calf_apex_y: f32,
    pub knee_y: f32,
    pub crotch_y: f32,
    pub waist_y: f32,
    pub left_leg_x: f32,
    pub right_leg_x: f32,
    pub toe_z: f32,
    pub heel_z: f32,
}

/// Number of vertical acceleration buckets for triangle raycasting.
const Y_BUCKETS: usize = 64;

/// Imported external body mesh (Wavefront OBJ or GLB) conforming to [`BodyProfile`].
#[derive(Debug, Clone)]
pub struct ImportedBodyMesh {
    alignment: BodyAlignment,
    positions: Vec<Vec3>,
    indices: Vec<u32>,
    triangle_normals: Vec<Vec3>,
    y_buckets: Vec<Vec<u32>>,
    y_min: f32,
    y_inv_span: f32,
    leg_centers_l: Vec<Vec3>,
    leg_centers_r: Vec<Vec3>,
    landmarks: BodyLandmarks,
    skeleton: Skeleton,
}

impl ImportedBodyMesh {
    /// Construct from raw positions and triangle indices, applying automatic
    /// orientation/scale normalization, landmark calibration, and spatial indexing.
    pub fn from_positions_and_indices(
        positions: Vec<Vec3>,
        indices: Vec<u32>,
    ) -> Result<Self, String> {
        Self::from_positions_with_input(positions, indices, None)
    }

    /// Like [Self::from_positions_and_indices], with the same optional explicit
    /// axes and units as the OBJ and GLB readers. Positions are raw mesh coordinates.
    pub fn from_positions_with_input(
        mut positions: Vec<Vec3>,
        indices: Vec<u32>,
        input: Option<ExternalBodyInput>,
    ) -> Result<Self, String> {
        if positions.is_empty() {
            return Err("imported body mesh has no vertices".to_string());
        }
        if positions.iter().any(|position| !position.is_finite()) {
            return Err("imported body mesh contains a non-finite position".to_string());
        }
        if indices.len() < 3 || !indices.len().is_multiple_of(3) {
            return Err(format!(
                "imported body mesh must have a non-empty multiple-of-3 triangle index list (got {})",
                indices.len()
            ));
        }
        let max_idx = positions.len() as u32;
        if let Some(&bad) = indices.iter().find(|&&i| i >= max_idx) {
            return Err(format!(
                "triangle index {bad} out of bounds for vertex count {max_idx}"
            ));
        }

        let normalization = match input {
            Some(input) => normalize_explicit_positions(&mut positions, input)?,
            None => normalize_positions(&mut positions),
        };

        let mut triangle_normals = Vec::with_capacity(indices.len() / 3);
        for tri in indices.as_chunks::<3>().0 {
            let p0 = positions[tri[0] as usize];
            let p1 = positions[tri[1] as usize];
            let p2 = positions[tri[2] as usize];
            let n = (p1 - p0).cross(p2 - p0).normalize_or(Vec3::Z);
            triangle_normals.push(n);
        }

        let landmarks = calibrate_landmarks(&positions);
        let (y_buckets, y_min, y_inv_span) = build_y_buckets(&positions, &indices);
        let y_max = landmarks.waist_y;
        let (leg_centers_l, leg_centers_r) =
            build_leg_centers(&positions, &landmarks, y_min, y_max);
        let skeleton = build_calibrated_skeleton(
            &landmarks,
            &leg_centers_l,
            &leg_centers_r,
            y_min,
            y_inv_span,
        );

        Ok(Self {
            alignment: BodyAlignment {
                normalization,
                position_space: BodyPositionSpace::RawPositions,
                scene_placement: BodyScenePlacement::NotApplicable,
            },
            positions,
            indices,
            triangle_normals,
            y_buckets,
            y_min,
            y_inv_span,
            leg_centers_l,
            leg_centers_r,
            landmarks,
            skeleton,
        })
    }

    /// Parse a Wavefront OBJ string containing vertex positions (`v`) and faces (`f`).
    pub fn from_obj(obj_text: &str) -> Result<Self, String> {
        Self::from_obj_with_input(obj_text, None)
    }

    pub fn from_obj_with_input(
        obj_text: &str,
        input: Option<ExternalBodyInput>,
    ) -> Result<Self, String> {
        let mut positions = Vec::new();
        let mut indices = Vec::new();

        for (line_no, raw_line) in obj_text.lines().enumerate() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("v") => {
                    let x: f32 = parts
                        .next()
                        .ok_or_else(|| format!("OBJ line {}: missing x", line_no + 1))?
                        .parse()
                        .map_err(|e| format!("OBJ line {}: invalid x ({e})", line_no + 1))?;
                    let y: f32 = parts
                        .next()
                        .ok_or_else(|| format!("OBJ line {}: missing y", line_no + 1))?
                        .parse()
                        .map_err(|e| format!("OBJ line {}: invalid y ({e})", line_no + 1))?;
                    let z: f32 = parts
                        .next()
                        .ok_or_else(|| format!("OBJ line {}: missing z", line_no + 1))?
                        .parse()
                        .map_err(|e| format!("OBJ line {}: invalid z ({e})", line_no + 1))?;
                    positions.push(Vec3::new(x, y, z));
                }
                Some("f") => {
                    let mut face = Vec::with_capacity(4);
                    for tok in parts {
                        let v_str = tok.split('/').next().unwrap_or("");
                        let idx_raw: i64 = v_str.parse().map_err(|e| {
                            format!("OBJ line {}: invalid face index '{tok}' ({e})", line_no + 1)
                        })?;
                        let resolved = if idx_raw > 0 {
                            (idx_raw - 1) as usize
                        } else if idx_raw < 0 {
                            let back = positions.len() as i64 + idx_raw;
                            if back < 0 {
                                return Err(format!(
                                    "OBJ line {}: negative face index out of range",
                                    line_no + 1
                                ));
                            }
                            back as usize
                        } else {
                            return Err(format!("OBJ line {}: face index 0 is invalid", line_no + 1));
                        };
                        face.push(resolved as u32);
                    }
                    if face.len() >= 3 {
                        // Triangulate n-gons as a fan around face[0].
                        for i in 1..(face.len() - 1) {
                            indices.push(face[0]);
                            indices.push(face[i]);
                            indices.push(face[i + 1]);
                        }
                    }
                }
                _ => {}
            }
        }

        let mut body = Self::from_positions_with_input(positions, indices, input)?;
        body.alignment.position_space = BodyPositionSpace::ObjFile;
        Ok(body)
    }

    /// Load a Wavefront OBJ mesh from disk.
    pub fn from_obj_file(path: &Path) -> Result<Self, String> {
        Self::from_obj_file_with_input(path, None)
    }

    fn from_obj_file_with_input(path: &Path, input: Option<ExternalBodyInput>) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("failed to read OBJ file {}: {e}", path.display()))?;
        Self::from_obj_with_input(&text, input)
    }

    /// Parse a minimal glTF 2.0 binary (`.glb`) extracting `POSITION` and optional `indices`
    /// from mesh primitives. A supported scene placement is recorded separately.
    pub fn from_glb(bytes: &[u8]) -> Result<Self, String> {
        Self::from_glb_with_input(bytes, None)
    }

    pub fn from_glb_with_input(bytes: &[u8], input: Option<ExternalBodyInput>) -> Result<Self, String> {
        const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
        const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
        const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

        if bytes.len() < 20 {
            return Err("GLB buffer too short".to_string());
        }
        let magic = read_u32_le(bytes, 0)?;
        let version = read_u32_le(bytes, 4)?;
        let total_len = read_u32_le(bytes, 8)? as usize;
        if magic != GLB_MAGIC {
            return Err("invalid GLB magic header".to_string());
        }
        if version != 2 {
            return Err(format!("unsupported GLB version {version} (expected 2)"));
        }
        if total_len > bytes.len() {
            return Err("GLB header length exceeds buffer size".to_string());
        }

        let mut offset = 12usize;
        let mut json_chunk: Option<&[u8]> = None;
        let mut bin_chunk: Option<&[u8]> = None;

        while offset + 8 <= total_len {
            let chunk_len = read_u32_le(bytes, offset)? as usize;
            let chunk_type = read_u32_le(bytes, offset + 4)?;
            offset += 8;
            if offset + chunk_len > total_len {
                return Err("GLB chunk extends past end of buffer".to_string());
            }
            let slice = &bytes[offset..offset + chunk_len];
            match chunk_type {
                CHUNK_JSON => json_chunk = Some(slice),
                CHUNK_BIN => bin_chunk = Some(slice),
                _ => {}
            }
            offset += chunk_len;
        }

        let json_bytes = json_chunk.ok_or_else(|| "GLB missing JSON chunk".to_string())?;
        let bin = bin_chunk.ok_or_else(|| "GLB missing BIN chunk".to_string())?;
        let json: Value =
            serde_json::from_slice(json_bytes).map_err(|e| format!("invalid GLB JSON: {e}"))?;

        let explicit_placement = if input.is_some() {
            let placement = glb_scene_placement(&json, bin.len());
            match placement {
                BodyScenePlacement::GlbScene { .. } => Some(placement),
                BodyScenePlacement::Unavailable { reason } => {
                    return Err(format!(
                        "Explicit body axes and units require a verified single static GLB instance ({reason}); export a supported static triangle mesh or use OBJ"
                    ));
                }
                BodyScenePlacement::NotApplicable => unreachable!("GLB placement is applicable"),
            }
        } else {
            None
        };

        let meshes = json
            .get("meshes")
            .and_then(Value::as_array)
            .ok_or_else(|| "GLB contains no meshes array".to_string())?;
        let accessors = json
            .get("accessors")
            .and_then(Value::as_array)
            .ok_or_else(|| "GLB missing accessors array".to_string())?;
        let buffer_views = json
            .get("bufferViews")
            .and_then(Value::as_array)
            .ok_or_else(|| "GLB missing bufferViews array".to_string())?;

        let mut all_positions: Vec<Vec3> = Vec::new();
        let mut all_indices: Vec<u32> = Vec::new();

        for mesh in meshes {
            let Some(primitives) = mesh.get("primitives").and_then(Value::as_array) else {
                continue;
            };
            for prim in primitives {
                let Some(pos_accessor_idx) = prim
                    .get("attributes")
                    .and_then(|a| a.get("POSITION"))
                    .and_then(Value::as_u64)
                    .map(|v| v as usize)
                else {
                    continue;
                };

                let base_vertex = all_positions.len() as u32;
                let prim_positions =
                    read_glb_positions(accessors, buffer_views, bin, pos_accessor_idx)?;
                let prim_indices =
                    if let Some(idx_acc) = prim.get("indices").and_then(Value::as_u64) {
                        read_glb_indices(accessors, buffer_views, bin, idx_acc as usize)?
                            .into_iter()
                            .map(|i| i + base_vertex)
                            .collect::<Vec<u32>>()
                    } else {
                        (base_vertex..base_vertex + prim_positions.len() as u32).collect()
                    };

                all_positions.extend(prim_positions);
                all_indices.extend(prim_indices);
            }
        }

        if all_positions.is_empty() || all_indices.is_empty() {
            return Err("GLB contains no mesh primitives with POSITION data".to_string());
        }

        let mut body = Self::from_positions_with_input(all_positions, all_indices, input)?;
        body.alignment.position_space = BodyPositionSpace::GlbAccessor;
        body.alignment.scene_placement = explicit_placement
            .unwrap_or_else(|| glb_scene_placement(&json, bin.len()));
        Ok(body)
    }

    /// Load a glTF 2.0 binary (`.glb`) mesh from disk.
    pub fn from_glb_file(path: &Path) -> Result<Self, String> {
        Self::from_glb_file_with_input(path, None)
    }

    fn from_glb_file_with_input(path: &Path, input: Option<ExternalBodyInput>) -> Result<Self, String> {
        let bytes = fs::read(path)
            .map_err(|e| format!("failed to read GLB file {}: {e}", path.display()))?;
        Self::from_glb_with_input(&bytes, input)
    }

    /// Load an external body mesh from disk, dispatching by `.obj` or `.glb` extension.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        Self::from_file_with_input(path, None)
    }

    pub fn from_file_with_input(path: &Path, input: Option<ExternalBodyInput>) -> Result<Self, String> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "obj" => Self::from_obj_file_with_input(path, input),
            "glb" => Self::from_glb_file_with_input(path, input),
            _ => Err(format!(
                "unsupported body mesh extension '.{ext}' (expected .obj or .glb)"
            )),
        }
    }

    pub fn landmarks(&self) -> BodyLandmarks {
        self.landmarks
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    fn y_bucket_index(&self, y: f32) -> usize {
        let t = ((y - self.y_min) * self.y_inv_span).clamp(0.0, 0.999_99);
        (t * Y_BUCKETS as f32) as usize
    }

    fn leg_center_at_y(&self, side: LegSide, y: f32) -> Vec3 {
        let b = self.y_bucket_index(y);
        let c = match side {
            LegSide::Left => self.leg_centers_l[b],
            LegSide::Right => self.leg_centers_r[b],
        };
        Vec3::new(c.x, y, c.z)
    }

    /// Cast a ray from `origin` in unit direction `dir` using the 64-slice Y-bucket
    /// acceleration structure, returning the closest outward hit `(distance, normal)`.
    fn cast_ray(
        &self,
        side: LegSide,
        origin: Vec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(f32, Vec3)> {
        let side_sign = side.sign();
        let pad = 0.015;
        let end_y = origin.y + dir.y * max_dist;
        let y_lo = origin.y.min(end_y) - pad;
        let y_hi = origin.y.max(end_y) + pad;
        let b_lo = self.y_bucket_index(y_lo);
        let b_hi = self.y_bucket_index(y_hi);

        let mut best: Option<(f32, Vec3)> = None;
        let tris = self.indices.as_chunks::<3>().0;

        for bucket in b_lo..=b_hi {
            for &tri_id in &self.y_buckets[bucket] {
                let tri_idx = tri_id as usize;
                let tri = tris[tri_idx];
                let p0 = self.positions[tri[0] as usize];
                let p1 = self.positions[tri[1] as usize];
                let p2 = self.positions[tri[2] as usize];

                let cx = (p0.x + p1.x + p2.x) / 3.0;
                if cx * side_sign < -0.025 {
                    continue;
                }

                if let Some(t) = ray_triangle_intersect(origin, dir, p0, p1, p2)
                    && t > 0.004
                    && t <= max_dist
                    && best.is_none_or(|(best_t, _)| t < best_t)
                {
                    let mut n = self.triangle_normals[tri_idx];
                    if n.dot(dir) < 0.0 {
                        n = -n;
                    }
                    best = Some((t, n));
                }
            }
        }
        best
    }

    /// Nearest vertex fallback when a ray misses (e.g. sparse synthetic mesh or toe tip).
    fn nearest_surface_fallback(&self, side: LegSide, target: Vec3) -> (Vec3, Vec3) {
        let side_sign = side.sign();
        let mut best_dist_sq = f32::MAX;
        let mut best_pos = target;

        for &p in &self.positions {
            if p.x * side_sign < -0.03 {
                continue;
            }
            let d2 = p.distance_squared(target);
            if d2 < best_dist_sq {
                best_dist_sq = d2;
                best_pos = p;
            }
        }

        let center = self.leg_center_at_y(side, best_pos.y);
        let normal = (best_pos - center).normalize_or(Vec3::Z);
        (best_pos, normal)
    }

    /// Continuous, joint-calibrated skin weights for any 3D point on this body mesh.
    /// Shared by both `preview_mesh_override_with_squish` and `sample_leg` so the body
    /// and conformal stocking deform identically with zero mid-thigh hip crease.
    fn weights_for_point(&self, side: LegSide, p: Vec3) -> ([u16; 4], [f32; 4]) {
        let lm = &self.landmarks;
        let hip_y = self.skeleton.joints[bones::THIGH_L].world_position.y;
        let hip_z = self.skeleton.joints[bones::THIGH_L].world_position.z;
        let knee_y = lm.knee_y;
        let ankle_y = lm.ankle_y;

        let pelvis = bones::PELVIS as u16;
        let (thigh, calf, foot, ball) = match side {
            LegSide::Left => (
                bones::THIGH_L as u16,
                bones::CALF_L as u16,
                bones::FOOT_L as u16,
                bones::BALL_L as u16,
            ),
            LegSide::Right => (
                bones::THIGH_R as u16,
                bones::CALF_R as u16,
                bones::FOOT_R as u16,
                bones::BALL_R as u16,
            ),
        };

        // 1. Foot / ball / ankle region.
        if p.y < ankle_y + 0.042 {
            let ankle_c = self.leg_center_at_y(side, ankle_y);
            let t_calf = smoothstep(ankle_y - 0.032, ankle_y + 0.042, p.y);
            let w_ball = smoothstep(ankle_c.z + 0.045, lm.toe_z - 0.03, p.z)
                * (1.0 - smoothstep(lm.sole_y + 0.04, ankle_y, p.y));
            let w_foot_base = 1.0 - w_ball;
            let w_calf = t_calf;
            let w_rem = 1.0 - w_calf;
            let mut w = [w_calf, w_rem * w_foot_base, w_rem * w_ball, 0.0];
            let sum: f32 = w.iter().sum();
            if sum > 1e-6 {
                for val in &mut w {
                    *val /= sum;
                }
            }
            return ([calf, foot, ball, thigh], w);
        }

        // 2. Anatomically sloped hip crease (thigh <-> pelvis).
        // Front inguinal fold sits higher than rear gluteal fold so seated/squat flexion
        // lifts the entire front thigh cleanly while lower glute stretches smoothly.
        let dz = p.z - hip_z;
        let front_t = smoothstep(-0.04, 0.04, dz);
        let lo = lerp(lm.crotch_y + 0.025, hip_y - 0.015, front_t);
        let hi = lerp(hip_y + 0.115, hip_y + 0.085, front_t);
        let mut t_pelvis = smoothstep(lo, hi, p.y);

        // Softly feather left/right thigh weights across x = 0 right around crotch/midline.
        let near_midline = p.x.abs() < 0.045 && p.y >= lm.crotch_y - 0.025;
        if near_midline {
            let mid_factor = 1.0 - smoothstep(0.0, 0.045, p.x.abs());
            let crotch_band = smoothstep(lm.crotch_y - 0.025, lm.crotch_y + 0.05, p.y);
            t_pelvis = t_pelvis.max(0.28 * mid_factor * crotch_band);
        }

        if t_pelvis > 1e-4 {
            let w_pelvis = t_pelvis;
            let w_rem = 1.0 - w_pelvis;
            if near_midline && w_rem > 1e-4 {
                let side_w = smoothstep(-0.045, 0.045, p.x);
                let mut w = [w_pelvis, w_rem * side_w, w_rem * (1.0 - side_w), 0.0];
                let sum: f32 = w.iter().sum();
                if sum > 1e-6 {
                    for val in &mut w {
                        *val /= sum;
                    }
                }
                return ([pelvis, bones::THIGH_L as u16, bones::THIGH_R as u16, thigh], w);
            }
            return ([thigh, pelvis, calf, foot], [w_rem, w_pelvis, 0.0, 0.0]);
        }

        // 3. Calf <-> thigh blend centered directly on calibrated knee_y.
        let t_thigh = smoothstep(knee_y - 0.055, knee_y + 0.055, p.y);
        ([calf, thigh, pelvis, foot], [1.0 - t_thigh, t_thigh, 0.0, 0.0])
    }
}

impl BodySurfaceDomain for ImportedBodyMesh {
    fn domain_id(&self) -> &'static str {
        "imported_external_body_mesh"
    }

    fn arc_range(&self) -> (f32, f32) {
        (0.0, 1.0)
    }
}

impl BodyProfile for ImportedBodyMesh {
    fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    fn source_alignment(&self) -> Option<&BodyAlignment> {
        Some(&self.alignment)
    }

    fn sample_leg(
        &self,
        side: LegSide,
        s: f32,
        theta: f32,
        squish_s_end: Option<f32>,
        squish_strength: f32,
    ) -> SurfaceSample {
        let s = s.clamp(0.0, 1.0);
        let lm = &self.landmarks;
        let sx = side.sign();

        let (center, dir, max_dist) = if s < 0.16 {
            // Foot/toe centerline raycasting: march along the horizontal foot axis (+Z)
            // from toe tip toward ankle, casting radially around Z and smoothly rotating
            // into the vertical leg axis near s = 0.16.
            let ft = (s / 0.16).clamp(0.0, 1.0);
            let ankle_y = lerp(lm.sole_y + 0.01, lm.waist_y, 0.16).max(lm.ankle_y);
            let ankle_center = self.leg_center_at_y(side, ankle_y);
            let foot_origin_y = lerp(lm.sole_y + 0.018, ankle_y, smoothstep(0.55, 1.0, ft));
            let foot_origin_z = lerp(lm.toe_z - 0.014, ankle_center.z, ft);
            let origin = Vec3::new(ankle_center.x, foot_origin_y, foot_origin_z);

            let dir_foot = Vec3::new(theta.sin() * sx, theta.cos(), 0.0);
            let dir_leg = Vec3::new(theta.sin() * sx, 0.0, theta.cos());
            let bend = smoothstep(0.10, 0.16, s);
            let dir = dir_foot.lerp(dir_leg, bend).normalize_or(Vec3::Z);
            (origin, dir, 0.12)
        } else {
            // Map s in [0.16, 1] across calibrated vertical height (sole -> waist).
            let y = lerp(lm.sole_y + 0.01, lm.waist_y, s);
            let center = self.leg_center_at_y(side, y);
            let dir = Vec3::new(theta.sin() * sx, 0.0, theta.cos()).normalize_or(Vec3::Z);
            let max_dist = ((lm.left_leg_x - lm.right_leg_x).abs() * 0.95).max(0.22);
            (center, dir, max_dist)
        };

        let (mut pos, normal) = match self.cast_ray(side, center, dir, max_dist) {
            Some((t, n)) => (center + dir * t, n),
            None => self.nearest_surface_fallback(side, center + dir * 0.045),
        };

        // Optional thigh squish around welt band.
        if let Some(s_end) = squish_s_end
            && s_end < 0.97
            && squish_strength > 0.001
        {
            let d = s - s_end;
            let indent = -0.0068 * (-0.5 * ((d + 0.012) / 0.022).powi(2)).exp();
            let bulge = 0.0052 * (-0.5 * ((d - 0.028) / 0.026).powi(2)).exp();
            pos += normal * ((indent + bulge) * squish_strength.clamp(0.0, 1.0));
        }

        let r_est = (pos - center).length().max(0.02);
        let circumference = 2.0 * PI * r_est;
        let rest_circumference = lerp(0.19, 0.295, s.powf(0.85));
        let stretch = (circumference / rest_circumference).clamp(0.95, 2.4);

        let tangent = if s < 0.16 {
            Vec3::Z.cross(normal).normalize_or(Vec3::X)
        } else {
            Vec3::Y.cross(normal).normalize_or(Vec3::X)
        };
        let (joints, weights) = self.weights_for_point(side, pos);

        SurfaceSample {
            position: pos,
            normal,
            tangent,
            circumference,
            rest_circumference,
            stretch,
            joints,
            weights,
        }
    }

    fn sample_waist(&self, s: f32, theta: f32) -> SurfaceSample {
        let s = s.clamp(0.75, 1.0);
        let lm = &self.landmarks;
        let y = lerp(lm.sole_y + 0.01, lm.waist_y, s);
        let c_l = self.leg_center_at_y(LegSide::Left, y);
        let c_r = self.leg_center_at_y(LegSide::Right, y);
        let origin = Vec3::new(0.0, y, (c_l.z + c_r.z) * 0.5);
        let dir = Vec3::new(theta.sin(), 0.0, theta.cos()).normalize_or(Vec3::Z);

        // Cast outward across all triangles in the matching Y slice and take the outermost hit
        // so the waist ring wraps cleanly around both hips/pelvis without stopping inside.
        let pad = 0.018;
        let b_lo = self.y_bucket_index(y - pad);
        let b_hi = self.y_bucket_index(y + pad);
        let tris = self.indices.as_chunks::<3>().0;
        let max_dist = 0.36;
        let mut best: Option<(f32, Vec3)> = None;
        for bucket in b_lo..=b_hi {
            for &tri_id in &self.y_buckets[bucket] {
                let tri_idx = tri_id as usize;
                let tri = tris[tri_idx];
                let p0 = self.positions[tri[0] as usize];
                let p1 = self.positions[tri[1] as usize];
                let p2 = self.positions[tri[2] as usize];
                if let Some(t) = ray_triangle_intersect(origin, dir, p0, p1, p2)
                    && t > 0.02
                    && t <= max_dist
                    && best.is_none_or(|(bt, _)| t > bt)
                {
                    let mut n = self.triangle_normals[tri_idx];
                    if n.dot(dir) < 0.0 {
                        n = -n;
                    }
                    best = Some((t, n));
                }
            }
        }

        let (pos, normal) = match best {
            Some((t, n)) => (origin + dir * t, n.normalize_or(dir)),
            None => {
                // Smooth fallback around torso ellipse when Y slice is sparse.
                let pos = origin + Vec3::new(dir.x * 0.145, 0.0, dir.z * 0.105);
                (pos, dir)
            }
        };
        let tangent = Vec3::Y.cross(normal).normalize_or(Vec3::X);
        let side = if pos.x >= 0.0 {
            LegSide::Left
        } else {
            LegSide::Right
        };
        let (joints, weights) = self.weights_for_point(side, pos);
        SurfaceSample {
            position: pos,
            normal,
            tangent,
            circumference: 0.78,
            rest_circumference: 0.65,
            stretch: 1.2,
            joints,
            weights,
        }
    }

    fn sample_leg_with_squish_bands(
        &self,
        side: LegSide,
        s: f32,
        theta: f32,
        bands: &[SquishBand],
    ) -> SurfaceSample {
        let mut base = self.sample_leg(side, s, theta, None, 0.0);
        let disp = SquishBand::total_displacement(bands, side, s);
        if disp.abs() > 1e-6 {
            base.position += base.normal * disp;
        }
        base
    }

    fn preview_mesh_override(
        &self,
    ) -> Option<(Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>)> {
        self.preview_mesh_override_with_squish_bands(&[])
    }

    fn preview_mesh_override_with_squish(
        &self,
        squish_s_end: Option<f32>,
        squish_strength: f32,
    ) -> Option<(Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>)> {
        if let Some(s_end) = squish_s_end
            && s_end < 0.97
            && squish_strength > 0.001
        {
            let band = SquishBand {
                side: None,
                s: s_end,
                width: 0.022,
                strength: squish_strength,
            };
            self.preview_mesh_override_with_squish_bands(&[band])
        } else {
            self.preview_mesh_override_with_squish_bands(&[])
        }
    }

    fn preview_mesh_override_with_squish_bands(
        &self,
        bands: &[SquishBand],
    ) -> Option<(Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>)> {
        let mut positions = self.positions.clone();
        let mut normals = compute_vertex_normals(&positions, &self.indices);

        let lm = &self.landmarks;
        let height = (lm.waist_y - lm.sole_y).max(0.2);

        if !bands.is_empty() {
            let mut changed = false;
            for (p, &n) in positions.iter_mut().zip(normals.iter()) {
                let rel_y = ((p.y - lm.sole_y) / height).clamp(0.0, 1.0);
                let side = if p.x >= 0.0 {
                    LegSide::Left
                } else {
                    LegSide::Right
                };
                let disp = if bands.len() == 1 && bands[0].side.is_none() {
                    let s_end = bands[0].s;
                    let d = rel_y - s_end;
                    let indent = -0.0068 * (-0.5 * ((d + 0.012) / 0.022).powi(2)).exp();
                    let bulge = 0.0052 * (-0.5 * ((d - 0.028) / 0.026).powi(2)).exp();
                    (indent + bulge) * bands[0].strength.clamp(0.0, 1.0)
                } else {
                    SquishBand::total_displacement(bands, side, rel_y)
                };
                if disp.abs() > 1e-6 {
                    *p += n * disp;
                    changed = true;
                }
            }
            if changed {
                normals = compute_vertex_normals(&positions, &self.indices);
            }
        }

        let vcount = positions.len();
        let mut joints = Vec::with_capacity(vcount);
        let mut weights = Vec::with_capacity(vcount);

        // Bind skin weights to the undeformed rest anatomy so squished and
        // released endpoints share identical joints and weights.
        for &p in &self.positions {
            let side = if p.x >= 0.0 {
                LegSide::Left
            } else {
                LegSide::Right
            };
            let (j, w) = self.weights_for_point(side, p);
            joints.push(j);
            weights.push(w);
        }

        Some((positions, normals, self.indices.clone(), joints, weights))
    }
}

/// Auto-normalize imported coordinates:
/// - Rotate Z-up -> Y-up (`-90°` around X) when `z_span > 1.3 * y_span`.
/// - Convert cm -> m (`height > 10.0`) or dm -> m (`3.0..=10.0`).
/// - Shift `y_min = 0.0` and center X around `0.0`.
fn normalize_positions(positions: &mut [Vec3]) -> BodyNormalization {
    let bbox = |pts: &[Vec3]| -> (Vec3, Vec3) {
        let mut mn = Vec3::splat(f32::MAX);
        let mut mx = Vec3::splat(f32::MIN);
        for &p in pts {
            mn = mn.min(p);
            mx = mx.max(p);
        }
        (mn, mx)
    };

    let (mn, mx) = bbox(positions);
    let y_span = (mx.y - mn.y).max(1e-5);
    let z_span = mx.z - mn.z;
    let rotated_z_up = z_span > 1.3 * y_span;
    if rotated_z_up {
        for p in positions.iter_mut() {
            // Rotate -90 degrees around X: (x, y, z) -> (x, z, -y).
            *p = Vec3::new(p.x, p.z, -p.y);
        }
    }

    let (mn, mx) = bbox(positions);
    let height = mx.y - mn.y;
    let scale: f32 = if height > 10.0 {
        0.01
    } else if (3.0..=10.0).contains(&height) {
        0.1
    } else {
        1.0
    };
    if (scale - 1.0).abs() > 1e-6 {
        for p in positions.iter_mut() {
            *p *= scale;
        }
    }

    let (mn, mx) = bbox(positions);
    let shift = Vec3::new(0.5 * (mn.x + mx.x), mn.y, 0.0);
    for p in positions.iter_mut() {
        *p -= shift;
    }
    BodyNormalization {
        rotated_z_up,
        explicit_input: None,
        meters_per_position_unit: scale,
        shift_meters: shift,
    }
}

fn normalize_explicit_positions(
    positions: &mut [Vec3],
    input: ExternalBodyInput,
) -> Result<BodyNormalization, String> {
    let scale = input.units.meters_per_unit();
    let mut mn = Vec3::splat(f32::MAX);
    let mut mx = Vec3::splat(f32::MIN);
    for p in positions.iter_mut() {
        *p = explicit_to_canonical_axes(input.orientation, *p) * scale;
        mn = mn.min(*p);
        mx = mx.max(*p);
    }

    // Match Auto's centering/grounding; no forward translation or implicit reflection.
    let shift = Vec3::new(0.5 * (mn.x + mx.x), mn.y, 0.0);
    for p in positions.iter_mut() {
        *p -= shift;
    }
    if !shift.is_finite() || positions.iter().any(|p| !p.is_finite()) {
        return Err("Explicit body normalization produced non-finite positions".into());
    }
    let rotated_z_up = matches!(
        input.orientation,
        BodyInputOrientation::ZUpPositiveY | BodyInputOrientation::ZUpNegativeY
    );
    Ok(BodyNormalization {
        rotated_z_up,
        explicit_input: Some(input),
        meters_per_position_unit: scale,
        shift_meters: shift,
    })
}

/// Compute area-weighted smooth vertex normals.
fn compute_vertex_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let area_n = (positions[i1] - positions[i0]).cross(positions[i2] - positions[i0]);
        normals[i0] += area_n;
        normals[i1] += area_n;
        normals[i2] += area_n;
    }
    for n in &mut normals {
        *n = n.normalize_or(Vec3::Y);
    }
    normals
}

/// Partition triangle indices into `Y_BUCKETS` vertical slices for fast raycasting.
fn build_y_buckets(positions: &[Vec3], indices: &[u32]) -> (Vec<Vec<u32>>, f32, f32) {
    let mut y_min = f32::MAX;
    let mut y_max = f32::MIN;
    for p in positions {
        y_min = y_min.min(p.y);
        y_max = y_max.max(p.y);
    }
    let span = (y_max - y_min).max(1e-4);
    let y_inv_span = 1.0 / span;
    let mut buckets = vec![Vec::new(); Y_BUCKETS];

    for (tri_idx, tri) in indices.as_chunks::<3>().0.iter().enumerate() {
        let p0 = positions[tri[0] as usize];
        let p1 = positions[tri[1] as usize];
        let p2 = positions[tri[2] as usize];
        let lo = p0.y.min(p1.y).min(p2.y);
        let hi = p0.y.max(p1.y).max(p2.y);
        let b0 = (((lo - y_min) * y_inv_span).clamp(0.0, 0.999_99) * Y_BUCKETS as f32) as usize;
        let b1 = (((hi - y_min) * y_inv_span).clamp(0.0, 0.999_99) * Y_BUCKETS as f32) as usize;
        for bucket in &mut buckets[b0..=b1] {
            bucket.push(tri_idx as u32);
        }
    }

    (buckets, y_min, y_inv_span)
}

/// Compute per-Y-bucket leg centerline `(cx, y, cz)` for each leg side so raycasting
/// always originates inside slanted A-pose legs rather than at a fixed vertical axis.
fn build_leg_centers(
    positions: &[Vec3],
    lm: &BodyLandmarks,
    y_min: f32,
    y_max: f32,
) -> (Vec<Vec3>, Vec<Vec3>) {
    let span = (y_max - y_min).max(1e-4);
    let inv_span = 1.0 / span;
    let mut sum_l = vec![Vec3::ZERO; Y_BUCKETS];
    let mut cnt_l = vec![0u32; Y_BUCKETS];
    let mut sum_r = vec![Vec3::ZERO; Y_BUCKETS];
    let mut cnt_r = vec![0u32; Y_BUCKETS];

    for &p in positions {
        let b = (((p.y - y_min) * inv_span).clamp(0.0, 0.999_99) * Y_BUCKETS as f32) as usize;
        if p.x > 0.005 {
            sum_l[b] += p;
            cnt_l[b] += 1;
        } else if p.x < -0.005 {
            sum_r[b] += p;
            cnt_r[b] += 1;
        }
    }

    let resolve = |sums: &[Vec3], cnts: &[u32], fallback_x: f32| -> Vec<Vec3> {
        let mut out = vec![Vec3::new(fallback_x, y_min, 0.0); Y_BUCKETS];
        let mut last_valid: Option<Vec3> = None;
        for b in 0..Y_BUCKETS {
            let y = y_min + ((b as f32 + 0.5) / Y_BUCKETS as f32) * span;
            if cnts[b] > 0 {
                let c = sums[b] / cnts[b] as f32;
                let v = Vec3::new(c.x, y, c.z);
                out[b] = v;
                last_valid = Some(v);
            } else if let Some(prev) = last_valid {
                out[b] = Vec3::new(prev.x, y, prev.z);
            } else {
                out[b] = Vec3::new(fallback_x, y, 0.0);
            }
        }
        // Backfill leading empty buckets from first valid bucket.
        if let Some(first_idx) = cnts.iter().position(|&c| c > 0) {
            let first = out[first_idx];
            for (b, slot) in out.iter_mut().take(first_idx).enumerate() {
                let y = y_min + ((b as f32 + 0.5) / Y_BUCKETS as f32) * span;
                *slot = Vec3::new(first.x, y, first.z);
            }
        }
        out
    };

    (
        resolve(&sum_l, &cnt_l, lm.left_leg_x),
        resolve(&sum_r, &cnt_r, lm.right_leg_x),
    )
}

/// Automatic lower-body landmark calibration from vertex distribution.
fn calibrate_landmarks(positions: &[Vec3]) -> BodyLandmarks {
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    let mut toe_z = f32::MIN;
    let mut heel_z = f32::MAX;

    for p in positions {
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let height = (max_y - min_y).max(0.2);

    // Measure toe/heel extent in bottom 12% of mesh.
    let foot_band_top = min_y + height * 0.12;
    for p in positions {
        if p.y <= foot_band_top {
            toe_z = toe_z.max(p.z);
            heel_z = heel_z.min(p.z);
        }
    }
    if toe_z < heel_z {
        toe_z = 0.20;
        heel_z = -0.04;
    }

    // Estimate left/right leg centerlines from vertices in the calf-to-thigh band.
    let mut left_sum = 0.0f32;
    let mut left_cnt = 0usize;
    let mut right_sum = 0.0f32;
    let mut right_cnt = 0usize;
    for p in positions {
        let rel = (p.y - min_y) / height;
        if (0.15..=0.72).contains(&rel) {
            if p.x > 0.005 {
                left_sum += p.x;
                left_cnt += 1;
            } else if p.x < -0.005 {
                right_sum += p.x;
                right_cnt += 1;
            }
        }
    }
    let left_leg_x = if left_cnt > 0 {
        left_sum / left_cnt as f32
    } else {
        0.095
    };
    let right_leg_x = if right_cnt > 0 {
        right_sum / right_cnt as f32
    } else {
        -0.095
    };

    // Slice the mesh into vertical bins to detect ankle pinch, calf apex, and crotch height.
    const BINS: usize = 32;
    let mut min_abs_x = [f32::MAX; BINS];
    let mut max_abs_x = [0.0f32; BINS];
    let mut bin_counts = [0usize; BINS];

    for p in positions {
        let t = ((p.y - min_y) / height).clamp(0.0, 0.9999);
        let b = (t * BINS as f32) as usize;
        bin_counts[b] += 1;
        min_abs_x[b] = min_abs_x[b].min(p.x.abs());
        max_abs_x[b] = max_abs_x[b].max(p.x.abs());
    }

    let bin_center_y = |b: usize| min_y + ((b as f32 + 0.5) / BINS as f32) * height;

    // Ankle pinch: narrowest leg half-width in [0.06, 0.25] of height.
    let mut ankle_y = min_y + height * 0.10;
    let mut ankle_min_width = f32::MAX;
    for (b, &cnt) in bin_counts.iter().enumerate() {
        let rel = (b as f32 + 0.5) / BINS as f32;
        if cnt > 0 && (0.06..=0.25).contains(&rel) {
            let w = (max_abs_x[b] - min_abs_x[b]).max(0.0);
            if w > 0.0 && w < ankle_min_width {
                ankle_min_width = w;
                ankle_y = bin_center_y(b);
            }
        }
    }

    // Calf apex: widest leg half-width in [0.20, 0.45] of height.
    let mut calf_apex_y = min_y + height * 0.32;
    let mut calf_max_width = 0.0f32;
    for (b, &cnt) in bin_counts.iter().enumerate() {
        let rel = (b as f32 + 0.5) / BINS as f32;
        if cnt > 0 && (0.20..=0.45).contains(&rel) {
            let w = (max_abs_x[b] - min_abs_x[b]).max(0.0);
            if w > calf_max_width {
                calf_max_width = w;
                calf_apex_y = bin_center_y(b);
            }
        }
    }

    // Crotch: lowest bin in [0.55, 0.88] where vertices actually cross midline (min|x| < 0.012),
    // falling back to < 0.025 for sparse synthetic meshes.
    let mut crotch_y = min_y + height * 0.78;
    let mut found_crotch = false;
    for (b, &cnt) in bin_counts.iter().enumerate() {
        let rel = (b as f32 + 0.5) / BINS as f32;
        if cnt > 0 && (0.55..=0.88).contains(&rel) && min_abs_x[b] < 0.012 {
            crotch_y = bin_center_y(b);
            found_crotch = true;
            break;
        }
    }
    if !found_crotch {
        for (b, &cnt) in bin_counts.iter().enumerate() {
            let rel = (b as f32 + 0.5) / BINS as f32;
            if cnt > 0 && (0.55..=0.88).contains(&rel) && min_abs_x[b] < 0.025 {
                crotch_y = bin_center_y(b);
                break;
            }
        }
    }

    let knee_y = lerp(ankle_y, crotch_y, 0.58)
        .max(calf_apex_y + 0.05)
        .min((crotch_y - 0.14).max(calf_apex_y + 0.02));

    BodyLandmarks {
        sole_y: min_y,
        ankle_y,
        calf_apex_y,
        knee_y,
        crotch_y,
        waist_y: max_y,
        left_leg_x,
        right_leg_x,
        toe_z,
        heel_z,
    }
}

/// Anatomical hip joint (femoral head / greater trochanter) height above the crotch seam.
#[inline]
fn hip_joint_y(lm: &BodyLandmarks) -> f32 {
    let span = (lm.waist_y - lm.crotch_y).max(0.12);
    let lo = lm.crotch_y + 0.045;
    let hi = (lm.waist_y - 0.08).max(lo);
    (lm.crotch_y + span * 0.24).clamp(lo, hi)
}

fn sample_center_bucket(centers: &[Vec3], y_min: f32, y_inv_span: f32, y: f32) -> Vec3 {
    let t = ((y - y_min) * y_inv_span).clamp(0.0, 0.999_99);
    let b = (t * Y_BUCKETS as f32) as usize;
    let c = centers[b];
    Vec3::new(c.x, y, c.z)
}

fn build_calibrated_skeleton(
    lm: &BodyLandmarks,
    leg_centers_l: &[Vec3],
    leg_centers_r: &[Vec3],
    y_min: f32,
    y_inv_span: f32,
) -> Skeleton {
    let hip_y = hip_joint_y(lm);
    let hip_l_c = sample_center_bucket(leg_centers_l, y_min, y_inv_span, hip_y);
    let hip_r_c = sample_center_bucket(leg_centers_r, y_min, y_inv_span, hip_y);
    let hip_x = (0.5 * (hip_l_c.x.abs() + hip_r_c.x.abs())).clamp(0.065, 0.125);
    let hip_z = 0.5 * (hip_l_c.z + hip_r_c.z);

    let knee_l_c = sample_center_bucket(leg_centers_l, y_min, y_inv_span, lm.knee_y);
    let knee_r_c = sample_center_bucket(leg_centers_r, y_min, y_inv_span, lm.knee_y);
    let ankle_l_c = sample_center_bucket(leg_centers_l, y_min, y_inv_span, lm.ankle_y);
    let ankle_r_c = sample_center_bucket(leg_centers_r, y_min, y_inv_span, lm.ankle_y);

    let root_w = Vec3::ZERO;
    let pelvis_w = Vec3::new(0.0, lerp(hip_y, lm.waist_y, 0.30), hip_z);

    let thigh_l_w = Vec3::new(hip_x, hip_y, hip_z);
    let calf_l_w = Vec3::new(knee_l_c.x, lm.knee_y, knee_l_c.z);
    let thigh_twist_l_w = thigh_l_w.lerp(calf_l_w, 0.5);
    let foot_l_w = Vec3::new(ankle_l_c.x, lm.ankle_y, ankle_l_c.z);
    let calf_twist_l_w = calf_l_w.lerp(foot_l_w, 0.5);
    let ball_l_w = Vec3::new(
        ankle_l_c.x,
        lm.sole_y + 0.02,
        lerp(ankle_l_c.z, lm.toe_z, 0.65),
    );

    let thigh_r_w = Vec3::new(-hip_x, hip_y, hip_z);
    let calf_r_w = Vec3::new(knee_r_c.x, lm.knee_y, knee_r_c.z);
    let thigh_twist_r_w = thigh_r_w.lerp(calf_r_w, 0.5);
    let foot_r_w = Vec3::new(ankle_r_c.x, lm.ankle_y, ankle_r_c.z);
    let calf_twist_r_w = calf_r_w.lerp(foot_r_w, 0.5);
    let ball_r_w = Vec3::new(
        ankle_r_c.x,
        lm.sole_y + 0.02,
        lerp(ankle_r_c.z, lm.toe_z, 0.65),
    );

    let defs: [(&'static str, Option<usize>, Vec3); 14] = [
        ("root", None, root_w),
        ("pelvis", Some(bones::ROOT), pelvis_w),
        ("thigh_l", Some(bones::PELVIS), thigh_l_w),
        ("thigh_twist_01_l", Some(bones::THIGH_L), thigh_twist_l_w),
        ("calf_l", Some(bones::THIGH_L), calf_l_w),
        ("calf_twist_01_l", Some(bones::CALF_L), calf_twist_l_w),
        ("foot_l", Some(bones::CALF_L), foot_l_w),
        ("ball_l", Some(bones::FOOT_L), ball_l_w),
        ("thigh_r", Some(bones::PELVIS), thigh_r_w),
        ("thigh_twist_01_r", Some(bones::THIGH_R), thigh_twist_r_w),
        ("calf_r", Some(bones::THIGH_R), calf_r_w),
        ("calf_twist_01_r", Some(bones::CALF_R), calf_twist_r_w),
        ("foot_r", Some(bones::CALF_R), foot_r_w),
        ("ball_r", Some(bones::FOOT_R), ball_r_w),
    ];

    let mut joints: Vec<Joint> = Vec::with_capacity(defs.len());
    for (name, parent, world_position) in defs {
        let local_translation = match parent {
            Some(p) => world_position - joints[p].world_position,
            None => world_position,
        };
        let inverse_bind_matrix = glam::Mat4::from_translation(-world_position);
        joints.push(Joint {
            name,
            parent,
            local_translation,
            world_position,
            inverse_bind_matrix,
        });
    }

    Skeleton { joints }
}

fn ray_triangle_intersect(origin: Vec3, dir: Vec3, v0: Vec3, v1: Vec3, v2: Vec3) -> Option<f32> {
    let eps = 1e-6;
    let edge1 = v1 - v0;
    let edge2 = v2 - v0;
    let h = dir.cross(edge2);
    let a = edge1.dot(h);
    if a.abs() < eps {
        return None;
    }
    let f = 1.0 / a;
    let s = origin - v0;
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(edge1);
    let v = f * dir.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * edge2.dot(q);
    if t > eps { Some(t) } else { None }
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "unexpected end of GLB buffer".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_glb_slice<'a>(
    accessors: &[Value],
    buffer_views: &[Value],
    bin: &'a [u8],
    accessor_idx: usize,
) -> Result<(&'a [u8], usize, u64, usize), String> {
    let acc = accessors
        .get(accessor_idx)
        .ok_or_else(|| format!("GLB accessor {accessor_idx} out of bounds"))?;
    let bv_idx = acc
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or_else(|| "GLB accessor missing bufferView".to_string())? as usize;
    let count = acc
        .get("count")
        .and_then(Value::as_u64)
        .ok_or_else(|| "GLB accessor missing count".to_string())? as usize;
    let component_type = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .ok_or_else(|| "GLB accessor missing componentType".to_string())?;
    let acc_offset = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;

    let bv = buffer_views
        .get(bv_idx)
        .ok_or_else(|| format!("GLB bufferView {bv_idx} out of bounds"))?;
    let bv_offset = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let bv_len = bv
        .get("byteLength")
        .and_then(Value::as_u64)
        .ok_or_else(|| "GLB bufferView missing byteLength".to_string())? as usize;
    let stride = bv.get("byteStride").and_then(Value::as_u64).unwrap_or(0) as usize;

    let start = bv_offset + acc_offset;
    let end = bv_offset + bv_len;
    let slice = bin
        .get(start..end)
        .ok_or_else(|| "GLB bufferView range exceeds BIN chunk".to_string())?;
    Ok((slice, count, component_type, stride))
}

fn read_glb_positions(
    accessors: &[Value],
    buffer_views: &[Value],
    bin: &[u8],
    accessor_idx: usize,
) -> Result<Vec<Vec3>, String> {
    let (slice, count, component_type, raw_stride) =
        read_glb_slice(accessors, buffer_views, bin, accessor_idx)?;
    if component_type != 5126 {
        return Err(format!(
            "unsupported GLB POSITION componentType {component_type} (expected 5126 FLOAT)"
        ));
    }
    let stride = if raw_stride == 0 { 12 } else { raw_stride };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = i * stride;
        let chunk = slice
            .get(base..base + 12)
            .ok_or_else(|| "GLB POSITION buffer truncated".to_string())?;
        let x = f32::from_le_bytes(chunk[0..4].try_into().unwrap());
        let y = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
        let z = f32::from_le_bytes(chunk[8..12].try_into().unwrap());
        out.push(Vec3::new(x, y, z));
    }
    Ok(out)
}

fn read_glb_indices(
    accessors: &[Value],
    buffer_views: &[Value],
    bin: &[u8],
    accessor_idx: usize,
) -> Result<Vec<u32>, String> {
    let (slice, count, component_type, _) =
        read_glb_slice(accessors, buffer_views, bin, accessor_idx)?;
    let mut out = Vec::with_capacity(count);
    match component_type {
        5121 => {
            // UNSIGNED_BYTE
            for i in 0..count {
                let &b = slice
                    .get(i)
                    .ok_or_else(|| "GLB u8 indices truncated".to_string())?;
                out.push(b as u32);
            }
        }
        5123 => {
            // UNSIGNED_SHORT
            for i in 0..count {
                let base = i * 2;
                let c = slice
                    .get(base..base + 2)
                    .ok_or_else(|| "GLB u16 indices truncated".to_string())?;
                out.push(u16::from_le_bytes([c[0], c[1]]) as u32);
            }
        }
        5125 => {
            // UNSIGNED_INT
            for i in 0..count {
                let base = i * 4;
                let c = slice
                    .get(base..base + 4)
                    .ok_or_else(|| "GLB u32 indices truncated".to_string())?;
                out.push(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
        }
        other => {
            return Err(format!("unsupported GLB index componentType {other}"));
        }
    }
    Ok(out)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// Build a synthetic bilateral lower-body mesh (two tapered leg tubes meeting at pelvis).
    fn synthetic_lower_body_obj() -> String {
        let mut obj = String::new();
        let rings = 12usize;
        let segs = 12usize;

        for side in [-1.0f32, 1.0f32] {
            for r in 0..=rings {
                let t = r as f32 / rings as f32;
                let y = t * 1.0;
                // Slim ankle around t=0.1, wide calf around t=0.33, wider thigh above t=0.65.
                let rad = 0.045 + 0.025 * (-((t - 0.33) / 0.12).powi(2)).exp() + 0.045 * t;
                let cx = side * (0.095 - 0.04 * (t - 0.78).max(0.0) / 0.22);
                for c in 0..segs {
                    let th = c as f32 * TAU / segs as f32;
                    let x = cx + th.sin() * rad;
                    let z = th.cos() * rad + if t < 0.08 { 0.12 * (1.0 - t / 0.08) } else { 0.0 };
                    obj.push_str(&format!("v {x:.5} {y:.5} {z:.5}\n"));
                }
            }
        }

        let verts_per_leg = (rings + 1) * segs;
        for leg in 0..2 {
            let base = leg * verts_per_leg + 1;
            for r in 0..rings {
                for c in 0..segs {
                    let cn = (c + 1) % segs;
                    let i0 = base + r * segs + c;
                    let i1 = base + r * segs + cn;
                    let i2 = base + (r + 1) * segs + cn;
                    let i3 = base + (r + 1) * segs + c;
                    obj.push_str(&format!("f {i0} {i1} {i2} {i3}\n"));
                }
            }
        }
        obj
    }

    /// Build a minimal valid GLB buffer containing a synthetic cylinder mesh.
    fn synthetic_glb() -> Vec<u8> {
        let mut positions = Vec::<f32>::new();
        let mut indices = Vec::<u16>::new();
        let segs = 12usize;
        for &y in &[0.0f32, 0.5, 1.0] {
            for c in 0..segs {
                let th = c as f32 * TAU / segs as f32;
                positions.extend_from_slice(&[0.09 + th.sin() * 0.06, y, th.cos() * 0.06]);
            }
        }
        for r in 0..2usize {
            for c in 0..segs {
                let cn = (c + 1) % segs;
                let i0 = (r * segs + c) as u16;
                let i1 = (r * segs + cn) as u16;
                let i2 = ((r + 1) * segs + cn) as u16;
                let i3 = ((r + 1) * segs + c) as u16;
                indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
            }
        }

        let mut bin = Vec::new();
        for f in &positions {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let pos_len = bin.len();
        for idx in &indices {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        let idx_len = bin.len() - pos_len;
        while bin.len() % 4 != 0 {
            bin.push(0);
        }

        let json_str = serde_json::json!({
            "asset": { "version": "2.0" },
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": pos_len },
                { "buffer": 0, "byteOffset": pos_len, "byteLength": idx_len }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": positions.len() / 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5123, "count": indices.len(), "type": "SCALAR" }
            ],
            "meshes": [{
                "primitives": [{
                    "attributes": { "POSITION": 0 },
                    "indices": 1
                }]
            }]
        })
        .to_string();

        let mut json_bytes = json_str.into_bytes();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }

        let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        glb
    }

    fn asymmetric_closed_fixture() -> (Vec<Vec3>, Vec<u32>) {
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        let heights = [0.0, 0.05, 0.10, 0.26, 0.41, 0.57, 0.74, 0.89, 1.0];
        for (side, foot_length) in [(1.0, 0.235), (-1.0, 0.187)] {
            let base = positions.len() as u32;
            for (r, y) in heights.into_iter().enumerate() {
                let rx = if r <= 2 { 0.045 } else { 0.06 + y * 0.018 };
                let (rz, cz) = if r <= 1 {
                    (foot_length / 2.0, foot_length / 2.0 - 0.048)
                } else if r == 2 {
                    (0.045, 0.025)
                } else {
                    (rx, 0.0)
                };
                for c in 0..12 {
                    let t = c as f32 * TAU / 12.0;
                    positions.push(Vec3::new(
                        0.13 + side * 0.135 + rx * t.sin(),
                        0.20 + y,
                        0.037 + cz + rz * t.cos(),
                    ));
                }
            }
            let bottom = positions.len() as u32;
            positions.push(Vec3::new(
                0.13 + side * 0.135, 0.20, 0.037 + foot_length / 2.0 - 0.048,
            ));
            let top = positions.len() as u32;
            positions.push(Vec3::new(0.13 + side * 0.135, 1.20, 0.037));
            for r in 0..8 {
                for c in 0..12 {
                    let a = base + r * 12 + c;
                    let b = base + r * 12 + (c + 1) % 12;
                    indices.extend([a, b, b + 12, a, b + 12, a + 12]);
                }
            }
            for c in 0..12 {
                let n = (c + 1) % 12;
                indices.extend([bottom, base + n, base + c]);
                indices.extend([top, base + 96 + c, base + 96 + n]);
            }
        }
        assert_eq!((positions.len(), indices.len() / 3), (220, 432));
        (positions, indices)
    }

    fn fixture_obj(positions: &[Vec3], indices: &[u32]) -> String {
        use std::fmt::Write as _;
        let mut text = String::new();
        for p in positions {
            writeln!(text, "v {} {} {}", p.x, p.y, p.z).unwrap();
        }
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            writeln!(text, "f {} {} {}", a + 1, b + 1, c + 1).unwrap();
        }
        text
    }

    fn static_fixture_glb(positions: &[Vec3], indices: &[u32]) -> Vec<u8> {
        static_fixture_glb_with_scene(positions, indices, |_| {})
    }

    fn static_fixture_glb_with_scene(
        positions: &[Vec3],
        indices: &[u32],
        configure: impl FnOnce(&mut Value),
    ) -> Vec<u8> {
        let mut bin = Vec::new();
        for p in positions {
            for v in p.to_array() {
                bin.extend(v.to_le_bytes());
            }
        }
        let pos_len = bin.len();
        for i in indices {
            bin.extend(i.to_le_bytes());
        }
        let mut json = serde_json::json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": pos_len},
                {"buffer": 0, "byteOffset": pos_len, "byteLength": bin.len() - pos_len}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": positions.len(), "type": "VEC3"},
                {"bufferView": 1, "componentType": 5125, "count": indices.len(), "type": "SCALAR"}
            ],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}]
        });
        configure(&mut json);
        let mut json = json.to_string().into_bytes();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut bytes = Vec::new();
        bytes.extend(0x4654_6c67u32.to_le_bytes());
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(0x4e4f_534au32.to_le_bytes());
        bytes.extend(json);
        bytes.extend((bin.len() as u32).to_le_bytes());
        bytes.extend(0x004e_4942u32.to_le_bytes());
        bytes.extend(bin);
        bytes
    }

    #[test]
    fn semantic_glb_uses_z_up_cm_accessor_not_scene_or_authored_origin() {
        use crate::semantic::{BodySemanticV1, Witness};
        use reachin_core::BodyInputUnits;
        let cases: Vec<Value> = serde_json::from_str(include_str!(
            "../../../validation/body-semantic-v1/cc0_witnesses.json"
        )).unwrap();
        let doc: BodySemanticV1 = serde_json::from_value(cases[0]["semantic"].clone()).unwrap();
        let mut input = doc.input().clone();
        input.frame.units = BodyInputUnits::Cm;
        input.frame.up = [0., 0., 1.];
        input.frame.forward = [0., -1., 0.];
        input.frame.origin = [12., 2., -18.];
        for marker in &mut input.markers {
            let Witness::Authored { source_position, .. } = &mut marker.witness else { panic!() };
            *source_position = input.frame.from_canonical_m(*source_position).unwrap();
        }
        let mesh = ImportedBodyMesh::from_obj(include_str!(
            "../assets/mannequins/cc0_female_lower.obj"
        )).unwrap();
        let raw: Vec<_> = mesh.positions.iter().map(|p| {
            Vec3::new(100. * p.x + 12., -100. * p.z + 2., 100. * p.y - 18.)
        }).collect();
        let bytes = static_fixture_glb_with_scene(&raw, &mesh.indices, |json| {
            json["nodes"][0]["translation"] = serde_json::json!([3., 4., 5.]);
        });
        let body = ImportedBodyMesh::from_glb_with_input(&bytes, Some(ExternalBodyInput {
            orientation: BodyInputOrientation::ZUpNegativeY,
            units: BodyInputUnits::Cm,
        })).unwrap();
        let bound = SemanticBody::bind_file(body, BodySemanticV1::try_from(input).unwrap()).unwrap();
        for marker in &doc.input().markers {
            let [x, y, z] = doc.position_m(marker.id).unwrap();
            // Legacy normalisation centres X, grounds Y and preserves forward translation.
            let expected = glam::DVec3::new(x, y, z - 0.02);
            assert!(expected.distance(glam::DVec3::from_array(bound.position_m(marker.id))) <= 1e-5);
        }
    }

    #[test]
    fn explicit_input_normalizes_all_axes_and_units_without_reflection() {
        use reachin_core::{BodyInputOrientation::*, BodyInputUnits::*};
        let (canonical, indices) = asymmetric_closed_fixture();
        let reference = ImportedBodyMesh::from_obj(&fixture_obj(&canonical, &indices)).unwrap();
        for orientation in [YUpPositiveZ, YUpNegativeZ, ZUpPositiveY, ZUpNegativeY] {
            for units in [M, Dm, Cm, Mm] {
                let raw: Vec<_> = canonical.iter().map(|p| {
                    let p = match orientation {
                        YUpPositiveZ => *p,
                        YUpNegativeZ => Vec3::new(-p.x, p.y, -p.z),
                        ZUpPositiveY => Vec3::new(-p.x, p.z, p.y),
                        ZUpNegativeY => Vec3::new(p.x, -p.z, p.y),
                    };
                    p * match units { M => 1.0, Dm => 10.0, Cm => 100.0, Mm => 1000.0 }
                }).collect();
                let selection = Some(ExternalBodyInput { orientation, units });
                let obj = ImportedBodyMesh::from_obj_with_input(
                    &fixture_obj(&raw, &indices), selection,
                ).unwrap();
                let glb = ImportedBodyMesh::from_glb_with_input(
                    &static_fixture_glb(&raw, &indices), selection,
                ).unwrap();
                assert_eq!(obj.positions, glb.positions);
                assert_eq!(obj.triangle_normals, glb.triangle_normals);
                assert_eq!(obj.indices, indices);
                assert_eq!(glb.indices, indices);
                let lm = obj.landmarks();
                assert!(lm.heel_z < 0.0 && lm.toe_z > 0.17);
                assert!(lm.left_leg_x > 0.05 && lm.right_leg_x < -0.05);
                for (side, expected) in [(0, 0.235), (1, 0.187)] {
                    let toe_ring = &obj.positions[side * 110..side * 110 + 12];
                    let min = toe_ring.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
                    let max = toe_ring.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max);
                    assert!((max - min - expected).abs() < 2e-6);
                    assert!(toe_ring.iter().all(|p| p.x * if side == 0 { 1.0 } else { -1.0 } > 0.0));
                }
                for (pos, want) in obj.positions.iter().zip(&reference.positions) {
                    assert!(pos.abs_diff_eq(*want, 2e-6), "{orientation:?}/{units:?}: {pos:?} != {want:?}");
                }
                for (n, want) in obj.triangle_normals.iter().zip(&reference.triangle_normals) {
                    assert!(n.abs_diff_eq(*want, 2e-5));
                }
                let joints = &obj.skeleton().joints;
                assert!(joints[bones::THIGH_L].world_position.x > 0.0);
                assert!(joints[bones::THIGH_R].world_position.x < 0.0);
                for (ball, foot) in [(bones::BALL_L, bones::FOOT_L), (bones::BALL_R, bones::FOOT_R)] {
                    assert!(joints[ball].world_position.z > joints[foot].world_position.z);
                }
                for (j, baseline) in joints.iter().zip(&reference.skeleton().joints) {
                    assert_eq!((j.name, j.parent), (baseline.name, baseline.parent));
                    assert!(j.world_position.abs_diff_eq(baseline.world_position, 2e-6),
                        "{orientation:?}/{units:?}: rig {} {:?} != {:?}", j.name, j.world_position, baseline.world_position);
                }
                for body in [&obj, &glb] {
                    let normal = body.source_alignment().unwrap().normalization;
                    assert_eq!(normal.explicit_input, selection);
                    let matrix = normal.canonical_from_positions();
                    let inv = matrix.inverse();
                    let scale = f64::from(units.meters_per_unit());
                    assert!((matrix.determinant() / scale.powi(3) - 1.0).abs() < 1e-12);
                    for (&src, &dst) in raw.iter().zip(&body.positions) {
                        assert!(matrix.transform_point3(src.as_dvec3()).abs_diff_eq(dst.as_dvec3(), 2e-6));
                        assert!((scale * (inv.transform_point3(dst.as_dvec3()) - src.as_dvec3())).length() < 2e-6);
                    }
                }
                assert!(matches!(
                    glb.source_alignment().unwrap().scene_placement,
                    BodyScenePlacement::GlbScene { .. }
                ));
            }
        }
    }

    #[test]
    fn explicit_glb_valid_scene_reuses_verified_placement_and_rejects_unsupported_instances() {
        use serde_json::json;
        let (positions, indices) = asymmetric_closed_fixture();
        let selection = Some(ExternalBodyInput {
            orientation: BodyInputOrientation::YUpPositiveZ,
            units: reachin_core::BodyInputUnits::M,
        });
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let glb = static_fixture_glb_with_scene(&positions, &indices, |j| {
            j["nodes"] = json!([
                {"children": [1], "translation": [1.0, 2.0, 3.0],
                 "rotation": [0.0, q, 0.0, q], "scale": [2.0, 2.0, 2.0]},
                {"mesh": 0, "translation": [0.2, -0.1, 0.3]}
            ]);
        });
        let body = ImportedBodyMesh::from_glb_with_input(&glb, selection).unwrap();
        let alignment = body.source_alignment().unwrap();
        let BodyScenePlacement::GlbScene { scene_from_positions, scene_index, mesh_node_index } =
            alignment.scene_placement else { panic!("valid static scene") };
        assert_eq!((scene_index, mesh_node_index), (0, 1));
        let canonical_from_positions = alignment.normalization.canonical_from_positions();
        let scene_from_canonical = scene_from_positions * canonical_from_positions.inverse();
        for (&p, &canonical) in positions.iter().zip(&body.positions) {
            let p = p.as_dvec3();
            let scene = glam::DVec3::new(
                1.0 + 2.0 * (p.z + 0.3),
                2.0 + 2.0 * (p.y - 0.1),
                3.0 - 2.0 * (p.x + 0.2),
            );
            assert!(scene_from_positions.transform_point3(p).abs_diff_eq(scene, 1e-12));
            assert!(scene_from_canonical.transform_point3(canonical.as_dvec3()).abs_diff_eq(scene, 2e-6));
            assert!(scene_from_canonical.inverse().transform_point3(scene).abs_diff_eq(canonical.as_dvec3(), 2e-6));
        }

        type Case = (&'static str, fn(&mut Value));
        let negatives: [Case; 3] = [
            ("unsupported_node_transform", |j| j["nodes"][0]["scale"] = json!([1.0, 2.0, 1.0])),
            ("multiple_mesh_instances", |j| {
                j["nodes"] = json!([{"mesh": 0}, {"mesh": 0}]);
                j["scenes"][0]["nodes"] = json!([0, 1]);
            }),
            ("gpu_instances_not_evaluated", |j| {
                j["nodes"][0]["extensions"]["EXT_mesh_gpu_instancing"] =
                    json!({"attributes": {"TRANSLATION": 0}});
            }),
        ];
        for (reason, mutate) in negatives {
            let glb = static_fixture_glb_with_scene(&positions, &indices, mutate);
            let legacy = ImportedBodyMesh::from_glb(&glb).unwrap();
            assert_eq!(legacy.vertex_count(), 220);
            assert!(matches!(legacy.source_alignment().unwrap().scene_placement,
                BodyScenePlacement::Unavailable { reason: actual } if actual == reason));
            let err = ImportedBodyMesh::from_glb_with_input(&glb, selection).unwrap_err();
            assert!(err.contains(reason), "{err}");
        }
    }

    #[test]
    fn explicit_glb_rejects_unverified_placement_but_legacy_still_reads_it() {
        let bytes = synthetic_glb();
        assert!(ImportedBodyMesh::from_glb(&bytes).is_ok());
        let error = ImportedBodyMesh::from_glb_with_input(
            &bytes,
            Some(ExternalBodyInput {
                orientation: BodyInputOrientation::YUpPositiveZ,
                units: reachin_core::BodyInputUnits::M,
            }),
        ).unwrap_err();
        assert!(error.contains("verified single static GLB instance"));
        assert!(error.contains("unverified_embedded_bin"));
    }

    #[test]
    fn obj_import_calibrates_landmarks_and_samples_leg() {
        let obj = synthetic_lower_body_obj();
        let body = ImportedBodyMesh::from_obj(&obj).expect("parse synthetic OBJ");
        let lm = body.landmarks();

        assert!(lm.sole_y.abs() < 1e-3);
        assert!((lm.waist_y - 1.0).abs() < 1e-3);
        assert!(lm.ankle_y < lm.calf_apex_y);
        assert!(lm.calf_apex_y < lm.knee_y);
        assert!(lm.knee_y < lm.crotch_y);
        assert!(lm.left_leg_x > 0.05);
        assert!(lm.right_leg_x < -0.05);
        assert_eq!(body.skeleton().joint_count(), 14);

        for s in [0.1, 0.35, 0.55, 0.8] {
            let sample = body.sample_leg(LegSide::Left, s, 0.2, Some(0.78), 0.3);
            assert!(sample.position.is_finite());
            assert!(sample.normal.is_finite());
            let wsum: f32 = sample.weights.iter().sum();
            assert!((wsum - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn glb_import_parses_positions_and_u16_indices() {
        let glb = synthetic_glb();
        let body = ImportedBodyMesh::from_glb(&glb).expect("parse synthetic GLB");
        assert_eq!(body.vertex_count(), 36);
        assert_eq!(body.triangle_count(), 48);
        let sample = body.sample_leg(LegSide::Left, 0.5, 0.0, None, 0.0);
        assert!(sample.position.is_finite());
        assert!(sample.position.x > 0.02);
    }

    #[test]
    fn normalizes_cm_scale_and_z_up_orientation() {
        // Synthetic leg cylinder in centimeters, Z-up (height ~100 cm).
        let mut obj = String::new();
        let segs = 10usize;
        for &z in &[10.0f32, 60.0, 110.0] {
            for c in 0..segs {
                let th = c as f32 * TAU / segs as f32;
                let x = 20.0 + th.sin() * 6.0;
                let y = th.cos() * 6.0;
                obj.push_str(&format!("v {x:.3} {y:.3} {z:.3}\n"));
            }
        }
        for r in 0..2usize {
            for c in 0..segs {
                let cn = (c + 1) % segs;
                let i0 = 1 + r * segs + c;
                let i1 = 1 + r * segs + cn;
                let i2 = 1 + (r + 1) * segs + cn;
                let i3 = 1 + (r + 1) * segs + c;
                obj.push_str(&format!("f {i0} {i1} {i2} {i3}\n"));
            }
        }
        let body = ImportedBodyMesh::from_obj(&obj).expect("parse cm Z-up OBJ");
        let alignment = body.source_alignment().unwrap();
        assert!(matches!(alignment.position_space, BodyPositionSpace::ObjFile));
        assert!(alignment.normalization.rotated_z_up);
        let canonical = alignment.normalization.canonical_from_positions();
        let expected_source_position = glam::DVec3::new(20.0, 6.0, 10.0);
        let actual_canonical = body.positions[0].as_dvec3();
        assert!(
            canonical.transform_point3(expected_source_position).abs_diff_eq(actual_canonical, 1e-6)
        );
        assert!(
            canonical.inverse().transform_point3(actual_canonical).abs_diff_eq(expected_source_position, 1e-4)
        );

        let lm = body.landmarks();
        assert!(lm.sole_y.abs() < 1e-4, "sole_y should be 0.0, got {}", lm.sole_y);
        assert!(
            (lm.waist_y - 1.0).abs() < 1e-3,
            "height should normalize to 1.0m, got {}",
            lm.waist_y
        );
    }

    #[test]
    fn loads_cc0_female_lower_and_samples_quickly() {
        let body = crate::source::bundled_cc0_mannequin(reachin_core::BuiltinMannequin::Cc0FemaleStandard).expect("load embedded CC0 mannequin");
        let lm = body.landmarks();

        assert_eq!(body.vertex_count(), 3900);
        assert_eq!(body.triangle_count(), 7796);
        assert!(lm.sole_y.abs() < 1e-3);
        assert!(lm.waist_y > 1.0 && lm.waist_y < 1.2);
        assert!(lm.ankle_y < lm.calf_apex_y);
        assert!(lm.calf_apex_y < lm.knee_y);
        assert!(lm.knee_y < lm.crotch_y);
        assert!(lm.left_leg_x > 0.05 && lm.right_leg_x < -0.05);

        // Sample a representative 28x24x2 grid (1344 samples) including foot/toe region.
        let t0 = std::time::Instant::now();
        for side in [LegSide::Left, LegSide::Right] {
            for r in 0..28 {
                let s = r as f32 / 27.0;
                for c in 0..24 {
                    let theta = c as f32 * TAU / 24.0;
                    let sample = body.sample_leg(side, s, theta, Some(0.76), 0.35);
                    assert!(sample.position.is_finite());
                    assert!(sample.normal.is_finite());
                    let wsum: f32 = sample.weights.iter().sum();
                    assert!((wsum - 1.0).abs() < 1e-4);
                }
            }
        }
        let elapsed_ms = t0.elapsed().as_secs_f32() * 1000.0;
        eprintln!("cc0_female_lower 1344 samples elapsed: {elapsed_ms:.2} ms");
        assert!(
            elapsed_ms < 250.0,
            "sampling should be accelerated (got {elapsed_ms:.2} ms)"
        );

        // Verify preview_mesh_override_with_squish displaces vertices near squish_s_end.
        let (base_pos, _, _, _, _) = body.preview_mesh_override().unwrap();
        let (squish_pos, _, _, _, _) = body
            .preview_mesh_override_with_squish(Some(0.76), 0.8)
            .unwrap();
        let max_delta = base_pos
            .iter()
            .zip(squish_pos.iter())
            .map(|(a, b)| a.distance(*b))
            .fold(0.0f32, f32::max);
        assert!(
            max_delta > 0.001,
            "expected squish displacement > 1mm, got {max_delta}"
        );
    }

    #[test]
    fn cc0_female_lower_hip_knee_rig_and_midthigh_weights() {
        let body = crate::source::bundled_cc0_mannequin(reachin_core::BuiltinMannequin::Cc0FemaleStandard).expect("load embedded CC0 mannequin");
        let lm = body.landmarks();
        let skel = body.skeleton();
        let thigh_l = skel.joints[bones::THIGH_L].world_position;
        let calf_l = skel.joints[bones::CALF_L].world_position;

        assert!(
            (0.71..=0.76).contains(&lm.crotch_y),
            "crotch_y should be ~0.737m, got {}",
            lm.crotch_y
        );
        assert!(
            (0.79..=0.85).contains(&thigh_l.y),
            "thigh_l Y (hip_y) should be ~0.822m, got {}",
            thigh_l.y
        );
        assert!(
            thigh_l.z > 0.01,
            "thigh_l Z should follow leg centerline (>0.01m), got {}",
            thigh_l.z
        );
        assert!(
            (0.44..=0.51).contains(&calf_l.y),
            "calf_l Y (knee_y) should be ~0.472m, got {}",
            calf_l.y
        );

        let (j, w) = body.weights_for_point(LegSide::Left, Vec3::new(0.11, 0.65, 0.05));
        let mut w_thigh = 0.0f32;
        let mut w_pelvis = 0.0f32;
        for (joint, weight) in j.into_iter().zip(w) {
            if joint == bones::THIGH_L as u16 {
                w_thigh += weight;
            } else if joint == bones::PELVIS as u16 {
                w_pelvis += weight;
            }
        }
        assert!(
            w_thigh > 0.95 && w_pelvis < 0.05,
            "mid-thigh (y=0.65m) must be >95% thigh_l and <5% pelvis (got thigh={w_thigh}, pelvis={w_pelvis})"
        );
    }

    #[test]
    fn glb_import_merges_multiple_primitives() {
        // Two triangles in two separate primitives within one mesh.
        let mut bin = Vec::new();
        let verts: [[f32; 3]; 6] = [
            [0.05, 0.0, 0.0],
            [0.15, 0.0, 0.0],
            [0.10, 0.5, 0.0],
            [-0.15, 0.5, 0.0],
            [-0.05, 0.5, 0.0],
            [-0.10, 1.0, 0.0],
        ];
        for v in verts {
            for f in v {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        let pos_len = 3 * 12;
        let json_str = serde_json::json!({
            "asset": { "version": "2.0" },
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": pos_len },
                { "buffer": 0, "byteOffset": pos_len, "byteLength": pos_len }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" }
            ],
            "meshes": [{
                "primitives": [
                    { "attributes": { "POSITION": 0 } },
                    { "attributes": { "POSITION": 1 } }
                ]
            }]
        })
        .to_string();

        let mut json_bytes = json_str.into_bytes();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);

        let body = ImportedBodyMesh::from_glb(&glb).expect("parse multi-primitive GLB");
        assert_eq!(body.vertex_count(), 6);
        assert_eq!(body.triangle_count(), 2);
    }
}
