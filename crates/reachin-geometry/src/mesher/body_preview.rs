use std::f32::consts::TAU;

use glam::Vec3;
use reachin_body::{BodyProfile, LegSide, SquishBand, skeleton::bones};

use super::build_adaptive_s_rings;
use crate::mesh_types::{GarmentVertex, GeneratedMesh, recompute_smooth_normals};

/// Construct a `GeneratedMesh` directly from a high-resolution external body mesh override.
pub(super) fn build_override_body_mesh(
    name: &str,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    indices: Vec<u32>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
) -> GeneratedMesh {
    let vcount = positions.len();
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for p in &positions {
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let height = (max_y - min_y).max(0.2);

    let mut vertices = Vec::with_capacity(vcount);
    for (i, &p) in positions.iter().enumerate() {
        let n = normals.get(i).copied().unwrap_or(Vec3::Y).normalize_or(Vec3::Y);
        let fallback_up = if n.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let t = fallback_up.cross(n).normalize_or(Vec3::X);
        let s_param = ((p.y - min_y) / height).clamp(0.0, 1.0);
        let j = joints.get(i).copied().unwrap_or([bones::PELVIS as u16, 0, 0, 0]);
        let mut w = weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
        let wsum: f32 = w.iter().sum();
        if wsum > 1e-6 {
            for val in &mut w {
                *val /= wsum;
            }
        } else {
            w = [1.0, 0.0, 0.0, 0.0];
        }

        vertices.push(GarmentVertex {
            position: p.to_array(),
            normal: n.to_array(),
            tangent: [t.x, t.y, t.z, 1.0],
            uv: [0.5, s_param],
            stretch: 1.0,
            s_param,
            joints: j,
            weights: w,
        });
    }

    let squish_morph_deltas = vec![[0.0, 0.0, 0.0]; vcount];
    GeneratedMesh {
        name: name.to_string(),
        vertices,
        quads: Vec::new(),
        indices,
        squish_morph_deltas,
    }
}

/// Evaluate a smooth, continuous, hourglass lower-torso position `(x, y, z)`
/// with rounded feminine hips, iliac crests, subtle lower abdomen, twin sculpted gluteal cheeks,
/// gentle gluteal cleft, and lumbar lower-back curve.
/// `y_t ∈ [0, 1]` spans from crotch/upper-thigh join (`y_start`) to waist top (`y_waist`).
/// `phi ∈ [0, 2π)`: `0` = front midline (+Z), `π/2` = left outer hip (+X), `π` = back midline (-Z),
/// `3π/2` = right outer hip (-X).
pub(super) fn eval_sculpted_torso(y_t: f32, phi: f32, y_start: f32, y_waist: f32) -> Vec3 {
    let t = y_t.clamp(0.0, 1.0);
    let y = lerp(y_start, y_waist, t);

    let sin_p = phi.sin();
    let cos_p = phi.cos();
    let front = cos_p.max(0.0);
    let back = (-cos_p).max(0.0);
    let side_abs = sin_p.abs();

    // Hourglass width profile: generous rounded hip/trochanter tapering smoothly to slim waist.
    let hip_bell = gaussian(t, 0.30, 0.28);
    let iliac_soft = gaussian(t, 0.66, 0.18);
    let waist_t = smootherstep(0.32, 1.0, t);
    let rx = lerp(0.160, 0.128, waist_t) + 0.015 * hip_bell + 0.004 * iliac_soft;

    // Front (+Z) and back (-Z) depths.
    let front_z = lerp(0.095, 0.084, waist_t) + 0.008 * gaussian(t, 0.42, 0.26);
    let back_z = lerp(0.108, 0.094, waist_t) + 0.018 * gaussian(t, 0.32, 0.26);
    let lumbar_in = 0.012 * gaussian(t, 0.88, 0.18);
    let z_radius = lerp(back_z - lumbar_in, front_z, smootherstep(-0.55, 0.55, cos_p));

    // Slightly flatter lower-back/front torso center shifting gently with natural posture.
    let center_z = lerp(-0.004, -0.008, waist_t);

    // Subtle lower abdomen contour anteriorly (+Z).
    let lower_abdomen = 0.007 * gaussian(t, 0.50, 0.24) * front.powf(1.5) * (1.0 - 0.3 * side_abs);

    // Twin sculpted gluteal cheeks posteriorly (-Z) with a gentle smooth cleft at midline x = 0.
    // Peak cheek fullness around |sin_p| ≈ 0.48, t ≈ 0.32 (y ≈ 0.89m).
    let cheek_lat = gaussian(side_abs, 0.46, 0.27);
    let cheek_vert = gaussian(t, 0.30, 0.23);
    let glute_cheek = 0.029 * cheek_vert * back.powf(1.25) * cheek_lat;

    // Gentle gluteal cleft (smooth rounded trough, never a knife cut).
    let cleft = 0.011 * gaussian(side_abs, 0.0, 0.12) * gaussian(t, 0.30, 0.24) * back.powf(1.6);

    // Slight infragluteal rounding transitioning smoothly down toward back of thighs.
    let x = rx * sin_p * (1.0 + 0.03 * hip_bell * (1.0 - cos_p.abs()));
    let z = center_z + z_radius * cos_p + lower_abdomen - glute_cheek + cleft;

    Vec3::new(x, y, z)
}

/// Build the unified, seamless, porcelain-smooth sculpted lower-body preview mannequin:
/// - Both sculpted legs & asymmetric feet (`s ∈ [0, s_split]`, watertight closed toe fans)
/// - Unified continuous upper pelvis / glutes / abdomen / waist torso (`s ∈ [s_split, 1.0]`)
/// - Rounded organic crotch/perineum arch bridge (eliminating the sharp inverted-V slit)
/// - Smooth rounded dress-form waist bevel & cap
/// - Position-welded area-weighted smooth vertex normals
pub(super) fn build_sculpted_body_preview_with_bands(
    body: &dyn BodyProfile,
    squish_s_end: Option<f32>,
    squish_bands: &[SquishBand],
) -> GeneratedMesh {
    let segments: usize = 36; // Even for clean front/back midline split.
    let half = segments / 2;
    let s_split = 0.835f32;
    let leg_rings = build_adaptive_s_rings(0.0, s_split, 48, squish_s_end);
    let cols = segments + 1;
    let rows = leg_rings.len();

    let mut vertices = Vec::with_capacity(2 * rows * cols + 900);
    let mut quads = Vec::with_capacity(2 * (rows - 1) * segments + 800);
    let mut indices = Vec::with_capacity(2 * (rows - 1) * segments * 6 + 4800);
    let mut squish_morph_deltas = Vec::with_capacity(2 * rows * cols + 900);

    // Track top ring indices of both legs (r = rows - 1).
    let mut left_top_base = 0u32;
    let mut right_top_base = 0u32;

    for side in [LegSide::Left, LegSide::Right] {
        let base_vertex = vertices.len() as u32;

        for (r_idx, &s) in leg_rings.iter().enumerate() {
            let is_toe_ring = r_idx == 0;
            let toe_apex = if is_toe_ring {
                let apex_sample = body.sample_leg_with_squish_bands(side, 0.0, 0.0, squish_bands);
                Some(apex_sample.position)
            } else {
                None
            };

            for c in 0..cols {
                let u = c as f32 / segments as f32;
                let theta = u * TAU;
                let sample = body.sample_leg_with_squish_bands(side, s, theta, squish_bands);
                let unsquished = body.sample_leg(side, s, theta, None, 0.0);

                let (pos, normal, delta) = if let Some(apex) = toe_apex {
                    (apex, Vec3::Z, Vec3::ZERO)
                } else {
                    (
                        sample.position,
                        sample.normal,
                        sample.position - unsquished.position,
                    )
                };

                let handedness = match side {
                    LegSide::Left => 1.0,
                    LegSide::Right => -1.0,
                };
                let t = sample.tangent.normalize_or(Vec3::X);

                vertices.push(GarmentVertex {
                    position: pos.to_array(),
                    normal: normal.to_array(),
                    tangent: [t.x, t.y, t.z, handedness],
                    uv: [u, s],
                    stretch: sample.stretch,
                    s_param: s,
                    joints: sample.joints,
                    weights: sample.weights,
                });
                squish_morph_deltas.push(delta.to_array());
            }
        }

        // Connect adjacent leg rings starting from ring 1 (ring 0 uses explicit apex fan).
        for r in 1..(rows - 1) {
            for c in 0..segments {
                let i0 = base_vertex + (r * cols + c) as u32;
                let i1 = i0 + 1;
                let i2 = i0 + cols as u32 + 1;
                let i3 = i0 + cols as u32;
                match side {
                    LegSide::Left => {
                        quads.push([i0, i1, i2, i3]);
                        indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
                    }
                    LegSide::Right => {
                        quads.push([i0, i3, i2, i1]);
                        indices.extend_from_slice(&[i0, i3, i2, i0, i2, i1]);
                    }
                }
            }
        }

        // Watertight toe apex fan.
        let apex_sample = body.sample_leg_with_squish_bands(side, 0.0, 0.0, squish_bands);
        let apex_idx = vertices.len() as u32;
        let handedness = match side {
            LegSide::Left => 1.0,
            LegSide::Right => -1.0,
        };
        vertices.push(GarmentVertex {
            position: apex_sample.position.to_array(),
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, handedness],
            uv: [0.5, 0.0],
            stretch: apex_sample.stretch,
            s_param: 0.0,
            joints: apex_sample.joints,
            weights: apex_sample.weights,
        });
        squish_morph_deltas.push([0.0, 0.0, 0.0]);

        let ring1_base = base_vertex + cols as u32;
        for c in 0..segments {
            let a = ring1_base + c as u32;
            let b = a + 1;
            match side {
                LegSide::Left => indices.extend_from_slice(&[apex_idx, b, a]),
                LegSide::Right => indices.extend_from_slice(&[apex_idx, a, b]),
            }
        }

        let top_base = base_vertex + ((rows - 1) * cols) as u32;
        match side {
            LegSide::Left => left_top_base = top_base,
            LegSide::Right => right_top_base = top_base,
        }
    }

    // Build outer hip-to-waist loop matching the exact outer arcs of Left and Right legs:
    // k = 0..=half:         Left outer arc  (front -> +X hip -> back)
    // k = half+1..=seg+1:   Right outer arc (back -> -X hip -> front)
    let torso_loop_len = segments + 2;
    let mut base_loop_idx = Vec::with_capacity(torso_loop_len);
    let mut base_loop_pos = Vec::with_capacity(torso_loop_len);
    let mut base_loop_phi = Vec::with_capacity(torso_loop_len);

    for k in 0..=half {
        let idx = left_top_base + k as u32;
        base_loop_idx.push(idx);
        base_loop_pos.push(Vec3::from_array(vertices[idx as usize].position));
        base_loop_phi.push(k as f32 / half as f32 * std::f32::consts::PI);
    }
    for k in (0..=half).rev() {
        let idx = right_top_base + k as u32;
        base_loop_idx.push(idx);
        base_loop_pos.push(Vec3::from_array(vertices[idx as usize].position));
        let phi = std::f32::consts::PI + (half - k) as f32 / half as f32 * std::f32::consts::PI;
        base_loop_phi.push(phi);
    }

    // Compute exact seam height from legs and waist height from body profile.
    let y_start = base_loop_pos.iter().map(|p| p.y).sum::<f32>() / base_loop_pos.len() as f32;
    let y_waist = body
        .sample_leg(LegSide::Left, 1.0, 0.0, None, 0.0)
        .position
        .y
        .max(y_start + 0.18);

    // Extrude unified continuous pelvis -> hips -> glutes -> waist rings.
    let torso_rings = 18usize;
    let mut prev_ring = base_loop_idx;
    let mut waist_ring_pos = Vec::with_capacity(torso_loop_len);

    for r in 1..=torso_rings {
        let t = r as f32 / torso_rings as f32;
        let blend_from_legs = smootherstep(0.0, 0.34, t);
        let s_param = lerp(s_split, 1.0, t);
        let mut curr_ring = Vec::with_capacity(torso_loop_len);

        for k in 0..torso_loop_len {
            let phi = base_loop_phi[k];
            let target = eval_sculpted_torso(t, phi, y_start, y_waist);
            // Smoothly morph directly from actual leg top vertices into the unified sculpted torso.
            let pos = if t < 0.34 {
                let leg_lift = Vec3::new(base_loop_pos[k].x, target.y, base_loop_pos[k].z);
                leg_lift.lerp(target, blend_from_legs)
            } else {
                target
            };

            if r == torso_rings {
                waist_ring_pos.push(pos);
            }

            // Smooth pelvis/thigh skin weights across the lower torso.
            let pelvis = bones::PELVIS as u16;
            let thigh_l = bones::THIGH_L as u16;
            let thigh_r = bones::THIGH_R as u16;
            let w_pelvis = smootherstep(0.0, 0.55, t);
            let w_rem = 1.0 - w_pelvis;
            let side_w = smootherstep(-0.06, 0.06, pos.x);
            let (joints, weights) = (
                [pelvis, thigh_l, thigh_r, pelvis],
                [w_pelvis, w_rem * side_w, w_rem * (1.0 - side_w), 0.0],
            );

            let idx = vertices.len() as u32;
            vertices.push(GarmentVertex {
                position: pos.to_array(),
                normal: [phi.sin(), 0.0, phi.cos()],
                tangent: [phi.cos(), 0.0, -phi.sin(), 1.0],
                uv: [phi / TAU, s_param],
                stretch: 1.0,
                s_param,
                joints,
                weights,
            });
            squish_morph_deltas.push([0.0, 0.0, 0.0]);
            curr_ring.push(idx);
        }

        for k in 0..torso_loop_len {
            let kn = (k + 1) % torso_loop_len;
            let i0 = prev_ring[k];
            let i1 = prev_ring[kn];
            let i2 = curr_ring[kn];
            let i3 = curr_ring[k];
            quads.push([i0, i1, i2, i3]);
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
        prev_ring = curr_ring;
    }

    // Smooth rounded dress-form waist bevel & top cap (closes cleanly at center pole x = 0).
    let waist_center_z =
        waist_ring_pos.iter().map(|p| p.z).sum::<f32>() / waist_ring_pos.len() as f32;
    let waist_center = Vec3::new(0.0, y_waist, waist_center_z);
    let cap_height = 0.022f32;
    let bevel_steps = 4usize;

    for step in 1..=bevel_steps {
        let bt = step as f32 / bevel_steps as f32;
        let angle = bt * (std::f32::consts::FRAC_PI_2 * 0.92);
        let rad_scale = angle.cos();
        let dy = cap_height * angle.sin();
        let mut curr_ring = Vec::with_capacity(torso_loop_len);

        for (k, &base_p) in waist_ring_pos.iter().enumerate() {
            let offset = Vec3::new(base_p.x - waist_center.x, 0.0, base_p.z - waist_center.z);
            let pos = Vec3::new(
                waist_center.x + offset.x * rad_scale,
                y_waist + dy,
                waist_center.z + offset.z * rad_scale,
            );
            let idx = vertices.len() as u32;
            vertices.push(GarmentVertex {
                position: pos.to_array(),
                normal: [0.0, 1.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                uv: [k as f32 / torso_loop_len as f32, 1.0],
                stretch: 1.0,
                s_param: 1.0,
                joints: [bones::PELVIS as u16, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            });
            squish_morph_deltas.push([0.0, 0.0, 0.0]);
            curr_ring.push(idx);
        }

        for k in 0..torso_loop_len {
            let kn = (k + 1) % torso_loop_len;
            let i0 = prev_ring[k];
            let i1 = prev_ring[kn];
            let i2 = curr_ring[kn];
            let i3 = curr_ring[k];
            quads.push([i0, i1, i2, i3]);
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
        prev_ring = curr_ring;
    }

    // Center pole closing the waist dress-form dome at x = 0.0.
    let pole_idx = vertices.len() as u32;
    vertices.push(GarmentVertex {
        position: [0.0, y_waist + cap_height, waist_center_z],
        normal: [0.0, 1.0, 0.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv: [0.5, 1.0],
        stretch: 1.0,
        s_param: 1.0,
        joints: [bones::PELVIS as u16, 0, 0, 0],
        weights: [1.0, 0.0, 0.0, 0.0],
    });
    squish_morph_deltas.push([0.0, 0.0, 0.0]);
    for k in 0..torso_loop_len {
        let kn = (k + 1) % torso_loop_len;
        indices.extend_from_slice(&[prev_ring[k], prev_ring[kn], pole_idx]);
    }

    // Organic rounded crotch / perineum saddle bridge connecting inner thigh arcs smoothly.
    // Bridges left inner arc (c = half..=segments) to right inner arc (c = half..=segments).
    let arch_rows = 4usize;
    let inner_len = half + 1;
    let mut grid: Vec<Vec<u32>> = Vec::with_capacity(arch_rows + 1);

    for a in 0..=arch_rows {
        let t_arch = a as f32 / arch_rows as f32;
        if a == 0 {
            grid.push((0..inner_len).map(|k| left_top_base + (half + k) as u32).collect());
        } else if a == arch_rows {
            grid.push((0..inner_len).map(|k| right_top_base + (half + k) as u32).collect());
        } else {
            let mut row = Vec::with_capacity(inner_len);
            for k in 0..inner_len {
                let p_l = Vec3::from_array(vertices[(left_top_base + (half + k) as u32) as usize].position);
                let p_r = Vec3::from_array(vertices[(right_top_base + (half + k) as u32) as usize].position);
                let arc_u = k as f32 / half as f32; // 0 = back, 1 = front
                let arch_lift = 0.018 * (std::f32::consts::PI * t_arch).sin()
                    * (0.55 + 0.45 * (std::f32::consts::PI * arc_u).sin());
                let pos = p_l.lerp(p_r, t_arch) + Vec3::Y * arch_lift;

                let idx = vertices.len() as u32;
                let w_r = smootherstep(0.0, 1.0, t_arch);
                let w_pelvis = 0.35 * (std::f32::consts::PI * t_arch).sin();
                let w_rem = 1.0 - w_pelvis;
                vertices.push(GarmentVertex {
                    position: pos.to_array(),
                    normal: [0.0, -1.0, 0.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [t_arch, s_split],
                    stretch: 1.0,
                    s_param: s_split,
                    joints: [
                        bones::PELVIS as u16,
                        bones::THIGH_L as u16,
                        bones::THIGH_R as u16,
                        bones::PELVIS as u16,
                    ],
                    weights: [w_pelvis, w_rem * (1.0 - w_r), w_rem * w_r, 0.0],
                });
                squish_morph_deltas.push([0.0, 0.0, 0.0]);
                row.push(idx);
            }
            grid.push(row);
        }
    }

    for a in 0..arch_rows {
        for k in 0..half {
            let i0 = grid[a][k];
            let i1 = grid[a][k + 1];
            let i2 = grid[a + 1][k + 1];
            let i3 = grid[a + 1][k];
            // Winding produces downward-facing (-Y) outward normals across the crotch saddle.
            quads.push([i0, i1, i2, i3]);
            indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
        }
    }

    let mut mesh = GeneratedMesh {
        name: "ReferenceBody_Lower".to_string(),
        vertices,
        quads,
        indices,
        squish_morph_deltas,
    };

    // Smoothly blend pelvis/thigh skin weights across the torso junction without
    // displacing positions away from the stocking's conformal surface.
    smooth_pelvis_weights(&mut mesh, 0.78, 0.90);
    recompute_smooth_normals(&mut mesh);
    mesh
}

/// Blend skin weights smoothly between `pelvis`, `thigh_l`, and `thigh_r` across `[s_min, s_max]`.
pub(super) fn smooth_pelvis_weights(mesh: &mut GeneratedMesh, s_min: f32, s_max: f32) {
    for v in &mut mesh.vertices {
        if v.s_param < s_min || v.s_param > s_max {
            continue;
        }
        let w_pelvis = smootherstep(s_min, s_max, v.s_param);
        let w_rem = 1.0 - w_pelvis;
        let side_l = smootherstep(-0.07, 0.07, v.position[0]);
        v.joints = [
            bones::PELVIS as u16,
            bones::THIGH_L as u16,
            bones::THIGH_R as u16,
            bones::PELVIS as u16,
        ];
        v.weights = [w_pelvis, w_rem * side_l, w_rem * (1.0 - side_l), 0.0];
    }
}

#[inline]
pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub(super) fn smootherstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
pub(super) fn gaussian(x: f32, mu: f32, sigma: f32) -> f32 {
    let z = (x - mu) / sigma;
    (-0.5 * z * z).exp()
}

