//! MetaHuman / external body mesh importer foundation.
//!
//! Loads Wavefront OBJ and minimal glTF 2.0 binary (`.glb`) lower-body meshes,
//! automatically calibrates anatomical landmarks (sole, ankle pinch, calf apex,
//! knee, crotch, waist), and implements [`BodyProfile`] via cylindrical
//! ray-triangle / nearest-surface projection.

use std::f32::consts::PI;
use std::fs;
use std::path::Path;

use glam::Vec3;
use reachin_core::BodySurfaceDomain;
use serde_json::Value;

use crate::{
    BodyProfile, LegSide, SurfaceSample,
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

/// Imported external body mesh (Wavefront OBJ or GLB) conforming to [`BodyProfile`].
#[derive(Debug, Clone)]
pub struct ImportedBodyMesh {
    positions: Vec<Vec3>,
    indices: Vec<u32>,
    triangle_normals: Vec<Vec3>,
    landmarks: BodyLandmarks,
    skeleton: Skeleton,
}

impl ImportedBodyMesh {
    /// Construct from raw positions and triangle indices, running automatic landmark calibration.
    pub fn from_positions_and_indices(
        positions: Vec<Vec3>,
        indices: Vec<u32>,
    ) -> Result<Self, String> {
        if positions.is_empty() {
            return Err("imported body mesh has no vertices".to_string());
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

        let mut triangle_normals = Vec::with_capacity(indices.len() / 3);
        for tri in indices.as_chunks::<3>().0 {
            let p0 = positions[tri[0] as usize];
            let p1 = positions[tri[1] as usize];
            let p2 = positions[tri[2] as usize];
            let n = (p1 - p0).cross(p2 - p0).normalize_or(Vec3::Z);
            triangle_normals.push(n);
        }

        let landmarks = calibrate_landmarks(&positions);
        let skeleton = build_calibrated_skeleton(&landmarks);

        Ok(Self {
            positions,
            indices,
            triangle_normals,
            landmarks,
            skeleton,
        })
    }

    /// Parse a Wavefront OBJ string containing vertex positions (`v`) and faces (`f`).
    pub fn from_obj(obj_text: &str) -> Result<Self, String> {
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

        Self::from_positions_and_indices(positions, indices)
    }

    /// Load a Wavefront OBJ mesh from disk.
    pub fn from_obj_file(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("failed to read OBJ file {}: {e}", path.display()))?;
        Self::from_obj(&text)
    }

    /// Parse a minimal glTF 2.0 binary (`.glb`) extracting `POSITION` and optional `indices`
    /// from the first mesh primitive.
    pub fn from_glb(bytes: &[u8]) -> Result<Self, String> {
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

        let prim = json
            .get("meshes")
            .and_then(|m| m.get(0))
            .and_then(|m| m.get("primitives"))
            .and_then(|p| p.get(0))
            .ok_or_else(|| "GLB contains no mesh primitives".to_string())?;

        let pos_accessor_idx = prim
            .get("attributes")
            .and_then(|a| a.get("POSITION"))
            .and_then(Value::as_u64)
            .ok_or_else(|| "GLB primitive missing POSITION attribute".to_string())?
            as usize;

        let accessors = json
            .get("accessors")
            .and_then(Value::as_array)
            .ok_or_else(|| "GLB missing accessors array".to_string())?;
        let buffer_views = json
            .get("bufferViews")
            .and_then(Value::as_array)
            .ok_or_else(|| "GLB missing bufferViews array".to_string())?;

        let positions = read_glb_positions(accessors, buffer_views, bin, pos_accessor_idx)?;

        let indices = if let Some(idx_acc) = prim.get("indices").and_then(Value::as_u64) {
            read_glb_indices(accessors, buffer_views, bin, idx_acc as usize)?
        } else {
            (0..positions.len() as u32).collect()
        };

        Self::from_positions_and_indices(positions, indices)
    }

    /// Load a glTF 2.0 binary (`.glb`) mesh from disk.
    pub fn from_glb_file(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path)
            .map_err(|e| format!("failed to read GLB file {}: {e}", path.display()))?;
        Self::from_glb(&bytes)
    }

    /// Load an external body mesh from disk, dispatching by `.obj` or `.glb` extension.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "obj" => Self::from_obj_file(path),
            "glb" => Self::from_glb_file(path),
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

    fn leg_center_at_y(&self, side: LegSide, y: f32) -> Vec3 {
        let lm = &self.landmarks;
        let x = match side {
            LegSide::Left => lm.left_leg_x,
            LegSide::Right => lm.right_leg_x,
        };
        Vec3::new(x, y, 0.0)
    }

    /// Cast a horizontal radial ray from `origin` in unit direction `dir` (with `dir.y == 0`)
    /// against triangles belonging roughly to the requested side, returning the closest
    /// outward hit `(distance, normal)`.
    fn cast_cylindrical_ray(
        &self,
        side: LegSide,
        origin: Vec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(f32, Vec3)> {
        let side_sign = side.sign();
        let mut best: Option<(f32, Vec3)> = None;

        for (tri_idx, tri) in self.indices.as_chunks::<3>().0.iter().enumerate() {
            let p0 = self.positions[tri[0] as usize];
            let p1 = self.positions[tri[1] as usize];
            let p2 = self.positions[tri[2] as usize];

            // Quick vertical & hemisphere rejection.
            let min_y = p0.y.min(p1.y).min(p2.y);
            let max_y = p0.y.max(p1.y).max(p2.y);
            if origin.y < min_y - 0.015 || origin.y > max_y + 0.015 {
                continue;
            }
            let cx = (p0.x + p1.x + p2.x) / 3.0;
            if cx * side_sign < -0.025 {
                continue;
            }

            if let Some(t) = ray_triangle_intersect(origin, dir, p0, p1, p2)
                && t > 0.005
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

    fn skin_weights(side: LegSide, s: f32) -> ([u16; 4], [f32; 4]) {
        let (pelvis, thigh, calf, foot, ball) = match side {
            LegSide::Left => (
                bones::PELVIS as u16,
                bones::THIGH_L as u16,
                bones::CALF_L as u16,
                bones::FOOT_L as u16,
                bones::BALL_L as u16,
            ),
            LegSide::Right => (
                bones::PELVIS as u16,
                bones::THIGH_R as u16,
                bones::CALF_R as u16,
                bones::FOOT_R as u16,
                bones::BALL_R as u16,
            ),
        };

        let (a, b, t) = if s < 0.12 {
            (ball, foot, smoothstep(0.02, 0.12, s))
        } else if s < 0.28 {
            (foot, calf, smoothstep(0.12, 0.28, s))
        } else if s < 0.56 {
            (calf, thigh, smoothstep(0.42, 0.56, s))
        } else {
            (thigh, pelvis, smoothstep(0.76, 0.94, s))
        };

        ([a, b, pelvis, foot], [1.0 - t, t, 0.0, 0.0])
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

        // Map s in [0, 1] across calibrated vertical height (sole -> waist).
        let y = lerp(lm.sole_y + 0.01, lm.waist_y, s);
        let center = self.leg_center_at_y(side, y);

        let dir = Vec3::new(theta.sin() * sx, 0.0, theta.cos()).normalize_or(Vec3::Z);
        let max_dist = ((lm.left_leg_x - lm.right_leg_x).abs() * 0.95).max(0.22);

        let (mut pos, normal) = match self.cast_cylindrical_ray(side, center, dir, max_dist) {
            Some((t, n)) => (center + dir * t, n),
            None => self.nearest_surface_fallback(side, center + dir * 0.055),
        };

        // Optional thigh squish around welt band matching ReferenceMannequin behavior.
        if let Some(s_end) = squish_s_end
            && s_end < 0.97
            && squish_strength > 0.001
        {
            let d = s - s_end;
            let indent = -0.0068 * (-0.5 * ((d + 0.012) / 0.022).powi(2)).exp();
            let bulge = 0.0052 * (-0.5 * ((d - 0.028) / 0.026).powi(2)).exp();
            pos += normal * ((indent + bulge) * squish_strength.clamp(0.0, 1.0));
        }

        let r_est = Vec3::new(pos.x - center.x, 0.0, pos.z - center.z).length().max(0.02);
        let circumference = 2.0 * PI * r_est;
        let rest_circumference = lerp(0.19, 0.295, s.powf(0.85));
        let stretch = (circumference / rest_circumference).clamp(0.95, 2.4);

        let tangent = Vec3::Y.cross(normal).normalize_or(Vec3::X);
        let (joints, weights) = Self::skin_weights(side, s);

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

    fn preview_mesh_override(
        &self,
    ) -> Option<(Vec<Vec3>, Vec<Vec3>, Vec<u32>, Vec<[u16; 4]>, Vec<[f32; 4]>)> {
        let vcount = self.positions.len();
        let mut normals = vec![Vec3::ZERO; vcount];

        // Accumulate area-weighted vertex normals (unnormalized cross product is proportional to area).
        for tri in self.indices.as_chunks::<3>().0 {
            let i0 = tri[0] as usize;
            let i1 = tri[1] as usize;
            let i2 = tri[2] as usize;
            let p0 = self.positions[i0];
            let p1 = self.positions[i1];
            let p2 = self.positions[i2];
            let area_n = (p1 - p0).cross(p2 - p0);
            normals[i0] += area_n;
            normals[i1] += area_n;
            normals[i2] += area_n;
        }
        for n in &mut normals {
            *n = n.normalize_or(Vec3::Y);
        }

        let lm = &self.landmarks;
        let height = (lm.waist_y - lm.sole_y).max(0.2);
        let mut joints = Vec::with_capacity(vcount);
        let mut weights = Vec::with_capacity(vcount);

        for &p in &self.positions {
            let rel_y = ((p.y - lm.sole_y) / height).clamp(0.0, 1.0);
            // Smoothly blend pelvis weights across midline near and above crotch.
            if p.y >= lm.crotch_y - 0.04 {
                let side = if p.x >= 0.0 {
                    LegSide::Left
                } else {
                    LegSide::Right
                };
                let t_pelvis = smoothstep(lm.crotch_y - 0.04, lm.crotch_y + 0.08, p.y);
                let thigh = match side {
                    LegSide::Left => bones::THIGH_L as u16,
                    LegSide::Right => bones::THIGH_R as u16,
                };
                let pelvis = bones::PELVIS as u16;
                // Softly feather left/right thigh weights right across x = 0 so posing doesn't crease.
                let side_w = smoothstep(-0.04, 0.04, p.x);
                let w_pelvis = t_pelvis;
                let w_rem = 1.0 - w_pelvis;
                let w_l = w_rem * side_w;
                let w_r = w_rem * (1.0 - side_w);
                if p.x.abs() < 0.04 && w_rem > 1e-4 {
                    joints.push([
                        pelvis,
                        bones::THIGH_L as u16,
                        bones::THIGH_R as u16,
                        thigh,
                    ]);
                    weights.push([w_pelvis, w_l, w_r, 0.0]);
                } else {
                    joints.push([thigh, pelvis, pelvis, pelvis]);
                    weights.push([w_rem, w_pelvis, 0.0, 0.0]);
                }
            } else {
                let side = if p.x >= 0.0 {
                    LegSide::Left
                } else {
                    LegSide::Right
                };
                let (j, w) = Self::skin_weights(side, rel_y);
                joints.push(j);
                weights.push(w);
            }
        }

        Some((
            self.positions.clone(),
            normals,
            self.indices.clone(),
            joints,
            weights,
        ))
    }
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

    // Crotch: lowest bin in [0.55, 0.90] where vertices cross near midline x = 0.
    let mut crotch_y = min_y + height * 0.78;
    for (b, &cnt) in bin_counts.iter().enumerate() {
        let rel = (b as f32 + 0.5) / BINS as f32;
        if cnt > 0 && (0.55..=0.90).contains(&rel) && min_abs_x[b] < 0.025 {
            crotch_y = bin_center_y(b);
            break;
        }
    }

    let knee_y = lerp(calf_apex_y, crotch_y, 0.42);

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

fn build_calibrated_skeleton(lm: &BodyLandmarks) -> Skeleton {
    let pelvis_y = lerp(lm.crotch_y, lm.waist_y, 0.45);
    let thigh_dy = (lm.crotch_y - pelvis_y).min(-0.04);
    let knee_dy = lm.knee_y - (pelvis_y + thigh_dy);
    let ankle_dy = lm.ankle_y - lm.knee_y;
    let foot_dy = (lm.sole_y + 0.02) - lm.ankle_y;

    let defs: [(&'static str, Option<usize>, Vec3); 14] = [
        ("root", None, Vec3::ZERO),
        ("pelvis", Some(bones::ROOT), Vec3::new(0.0, pelvis_y, 0.0)),
        (
            "thigh_l",
            Some(bones::PELVIS),
            Vec3::new(lm.left_leg_x, thigh_dy, 0.0),
        ),
        (
            "thigh_twist_01_l",
            Some(bones::THIGH_L),
            Vec3::new(0.0, knee_dy * 0.5, 0.0),
        ),
        ("calf_l", Some(bones::THIGH_L), Vec3::new(0.0, knee_dy, 0.0)),
        (
            "calf_twist_01_l",
            Some(bones::CALF_L),
            Vec3::new(0.0, ankle_dy * 0.5, 0.0),
        ),
        ("foot_l", Some(bones::CALF_L), Vec3::new(0.0, ankle_dy, 0.0)),
        (
            "ball_l",
            Some(bones::FOOT_L),
            Vec3::new(0.0, foot_dy, lm.toe_z * 0.65),
        ),
        (
            "thigh_r",
            Some(bones::PELVIS),
            Vec3::new(lm.right_leg_x, thigh_dy, 0.0),
        ),
        (
            "thigh_twist_01_r",
            Some(bones::THIGH_R),
            Vec3::new(0.0, knee_dy * 0.5, 0.0),
        ),
        ("calf_r", Some(bones::THIGH_R), Vec3::new(0.0, knee_dy, 0.0)),
        (
            "calf_twist_01_r",
            Some(bones::CALF_R),
            Vec3::new(0.0, ankle_dy * 0.5, 0.0),
        ),
        ("foot_r", Some(bones::CALF_R), Vec3::new(0.0, ankle_dy, 0.0)),
        (
            "ball_r",
            Some(bones::FOOT_R),
            Vec3::new(0.0, foot_dy, lm.toe_z * 0.65),
        ),
    ];

    let mut joints: Vec<Joint> = Vec::with_capacity(defs.len());
    for (name, parent, local_translation) in defs {
        let world_position = match parent {
            Some(p) => joints[p].world_position + local_translation,
            None => local_translation,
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
}
