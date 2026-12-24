//! Procedural `GarterBelt` generator: 360° waistband + smooth suspender straps
//! + rigid-skinned adjuster sliders & garter clasp clips.

use std::f32::consts::{PI, TAU};

use glam::Vec3;
use reachin_body::{BodyProfile, LegSide, SquishBand, SurfaceSample};
use reachin_core::{AccessoryItem, ParentSocket};

use super::AccessoryLod;
use super::anchors::{MeshBuilder, SocketFrame, SocketRegistry, sample_body_surface};

/// Build a complete garter belt with waist strap, smooth suspender straps, sliders, and clips.
#[allow(clippy::too_many_arguments)]
pub fn build_garter_belt(
    item: &AccessoryItem,
    waist_s: f32,
    belt_width: f32,
    strap_count: u8,
    strap_width: f32,
    track_welt: bool,
    target_s: f32,
    include_hardware: bool,
    stocking_s_end: f32,
    body: &dyn BodyProfile,
    squish_bands: &[SquishBand],
    lod: AccessoryLod,
    primary: &mut MeshBuilder,
    hardware: &mut MeshBuilder,
    sockets: &mut SocketRegistry,
) {
    let waist_s = waist_s.clamp(0.78, 0.96);
    let end_s = if track_welt {
        (stocking_s_end - 0.008).clamp(0.28, waist_s - 0.06)
    } else {
        target_s.clamp(0.28, waist_s - 0.06)
    };
    let waist_segs: usize = match lod {
        AccessoryLod::Lod0 => 40,
        AccessoryLod::Lod1 => 26,
        AccessoryLod::Lod2 => 16,
    };
    let strap_steps: usize = match lod {
        AccessoryLod::Lod0 => 18,
        AccessoryLod::Lod1 => 12,
        AccessoryLod::Lod2 => 8,
    };

    let thickness = 0.0030;
    let base_clear = 0.0034;
    let half_waist_s = (belt_width / 1.02).clamp(0.008, 0.04) * 0.5;

    // 1. 360° Waistband ring around pelvis/waist.
    let mut rings = Vec::with_capacity(waist_segs + 1);
    for c in 0..=waist_segs {
        let u = c as f32 / waist_segs as f32;
        let theta = u * TAU;
        let mut ring = Vec::with_capacity(5);
        for p in 0..=4 {
            let (ds, out_off) = match p % 4 {
                0 => (-1.0, base_clear),
                1 => (-1.0, base_clear + thickness),
                2 => (1.0, base_clear + thickness),
                3 => (1.0, base_clear),
                _ => (-1.0, base_clear),
            };
            let s = (waist_s + ds * half_waist_s).clamp(0.76, 0.98);
            let sample = body.sample_waist(s, theta);
            let pos = sample.position + sample.normal * out_off;
            let v = p as f32 / 4.0;
            ring.push(primary.push_vertex(
                pos,
                sample.normal,
                sample.tangent,
                [u * 6.0, v],
                s,
                sample.joints,
                sample.weights,
            ));
        }
        rings.push(ring);
    }
    for c in 0..waist_segs {
        for p in 0..4 {
            primary.push_quad(
                rings[c][p],
                rings[c + 1][p],
                rings[c + 1][p + 1],
                rings[c][p + 1],
            );
        }
    }

    // Register waist-level sockets.
    for (socket, theta_rad) in [
        (ParentSocket::Front, 0.0),
        (ParentSocket::Outer, PI * 0.5),
        (ParentSocket::Inner, -PI * 0.5),
        (ParentSocket::Back, PI),
    ] {
        let sample = body.sample_waist(waist_s, theta_rad);
        sockets.insert(
            &item.id,
            None,
            socket,
            SocketFrame::from_sample(None, waist_s, theta_rad, sample, base_clear + thickness + 0.0006),
        );
    }

    // 2. Vertical suspender straps per leg (2 = front, 4 = front+back, 6 = front+outer+back).
    // Sample directly on the continuous waist manifold down toward the thigh,
    // blend smoothly onto the leg manifold, and relax the strap curve so there
    // are zero hip-junction zig-zags or sub-surface clips on sculpted bodies.
    let strap_angles_deg: &[f32] = match strap_count {
        0..=3 => &[0.0],
        4..=5 => &[16.0, 158.0],
        _ => &[12.0, 88.0, 162.0],
    };
    let half_w = strap_width * 0.5;

    for side in [LegSide::Left, LegSide::Right] {
        let side_sign = side.sign();
        for (idx, &deg) in strap_angles_deg.iter().enumerate() {
            let leg_theta = deg.to_radians();
            let end_sample = sample_body_surface(body, Some(side), end_s, leg_theta, squish_bands);
            // Match waist angle directly to the lower strap's horizontal direction so the strap drops vertically.
            let waist_theta = (end_sample.position.x)
                .atan2(end_sample.position.z)
                .clamp(-PI, PI);
            let waist_sample = body.sample_waist(waist_s, waist_theta);

            let mut path_pts: Vec<Vec3> = Vec::with_capacity(strap_steps + 1);
            let mut path_nrms: Vec<Vec3> = Vec::with_capacity(strap_steps + 1);
            let mut path_s: Vec<f32> = Vec::with_capacity(strap_steps + 1);
            let mut path_samples: Vec<SurfaceSample> = Vec::with_capacity(strap_steps + 1);

            for st in 0..=strap_steps {
                let u = st as f32 / strap_steps as f32;
                let s = waist_s - (waist_s - end_s) * u;
                let sample = if s >= 0.77 {
                    let wt = waist_theta + (leg_theta * side_sign - waist_theta) * u * 0.12;
                    body.sample_waist(s, wt)
                } else {
                    body.sample_leg_with_squish_bands(side, s, leg_theta, squish_bands)
                };
                // Smooth fallback blend across the hip/pelvis crease so the strap glides tautly over skin.
                let chord = waist_sample.position.lerp(end_sample.position, u);
                let out_n = sample.normal.normalize_or(Vec3::Z);
                let raw_p = sample.position + out_n * (base_clear + thickness * 0.9);
                // Keep the strap at least as far outward as the taut straight chord from waist to clip.
                let chord_delta = (chord - sample.position).dot(out_n);
                let lift = chord_delta.max(0.0) * (1.0 - (2.0 * u - 1.0).abs()) * 0.85;
                path_pts.push(raw_p + out_n * lift);
                path_nrms.push(out_n);
                path_s.push(s);
                path_samples.push(sample);
            }

            // Pin endpoints and apply 4 passes of gentle Laplacian smoothing along the strap.
            for _ in 0..4 {
                let prev = path_pts.clone();
                for i in 1..strap_steps {
                    let avg = (prev[i - 1] + prev[i] * 2.0 + prev[i + 1]) * 0.25;
                    // Push slightly outward relative to body surface to prevent sinking into curved pelvis.
                    let base = path_samples[i].position;
                    let n = path_nrms[i];
                    let min_d = base_clear + thickness * 0.9;
                    let d = (avg - base).dot(n).max(min_d);
                    path_pts[i] = avg + n * (d - (avg - base).dot(n));
                }
            }

            let mut left_verts = Vec::with_capacity(strap_steps + 1);
            let mut right_verts = Vec::with_capacity(strap_steps + 1);
            for st in 0..=strap_steps {
                let u = st as f32 / strap_steps as f32;
                let p_prev = path_pts[st.saturating_sub(1)];
                let p_next = path_pts[(st + 1).min(strap_steps)];
                let down = (p_next - p_prev).normalize_or(-Vec3::Y);
                let n = path_nrms[st];
                let right = n.cross(down).normalize_or(Vec3::X);
                let s = path_s[st];
                let sample = &path_samples[st];
                let pos = path_pts[st];

                left_verts.push(primary.push_vertex(
                    pos - right * half_w,
                    n,
                    right,
                    [0.0, u * 3.0],
                    s,
                    sample.joints,
                    sample.weights,
                ));
                right_verts.push(primary.push_vertex(
                    pos + right * half_w,
                    n,
                    right,
                    [1.0, u * 3.0],
                    s,
                    sample.joints,
                    sample.weights,
                ));
            }
            for st in 0..strap_steps {
                primary.push_quad(
                    left_verts[st],
                    right_verts[st],
                    right_verts[st + 1],
                    left_verts[st + 1],
                );
            }

            // Bottom clip frame & sockets.
            let clip_frame = SocketFrame::from_sample(
                Some(side),
                end_s,
                leg_theta,
                end_sample,
                base_clear + thickness + 0.0012,
            );

            if idx == 0 {
                sockets.insert(&item.id, Some(side), ParentSocket::ClipFront, clip_frame);
                sockets.insert(&item.id, Some(side), ParentSocket::Front, clip_frame);
            } else if idx == strap_angles_deg.len() - 1 {
                sockets.insert(&item.id, Some(side), ParentSocket::ClipBack, clip_frame);
                sockets.insert(&item.id, Some(side), ParentSocket::Back, clip_frame);
            } else {
                sockets.insert(&item.id, Some(side), ParentSocket::Outer, clip_frame);
            }

            // Optional metallic adjuster slider & lower clasp clip (rigid-skinned).
            if include_hardware {
                let mid_idx = strap_steps / 2;
                let mid_s = path_s[mid_idx];
                let mid_sample = path_samples[mid_idx];
                let mid_pos = path_pts[mid_idx] + path_nrms[mid_idx] * 0.0012;
                let mid_right = path_nrms[mid_idx]
                    .cross((path_pts[mid_idx + 1] - path_pts[mid_idx - 1]).normalize_or(-Vec3::Y))
                    .normalize_or(Vec3::X);
                let mid_up = mid_right.cross(path_nrms[mid_idx]).normalize_or(Vec3::Y);
                hardware.push_box(
                    mid_pos,
                    mid_right,
                    mid_up,
                    path_nrms[mid_idx],
                    Vec3::new(half_w + 0.0024, 0.0044, 0.0018),
                    mid_s,
                    mid_sample.joints,
                    mid_sample.weights,
                );

                // Lower clasp clip plate + round button stud.
                hardware.push_box(
                    clip_frame.position,
                    clip_frame.right_dir(),
                    clip_frame.bitangent,
                    clip_frame.normal,
                    Vec3::new(half_w + 0.0026, 0.0088, 0.0022),
                    end_s,
                    clip_frame.joints,
                    clip_frame.weights,
                );
                if lod != AccessoryLod::Lod2 {
                    hardware.push_ellipsoid(
                        clip_frame.transform(0.0, -0.003, 0.0024),
                        clip_frame.right_dir(),
                        clip_frame.bitangent,
                        clip_frame.normal,
                        Vec3::new(0.0034, 0.0044, 0.0022),
                        5,
                        8,
                        end_s,
                        clip_frame.joints,
                        clip_frame.weights,
                    );
                }
            }
        }
    }
}
