//! Procedural circumferential `LegStrap` and diagonal `CrossLacing` generators.

use std::f32::consts::{PI, TAU};

use glam::Vec3;
use reachin_body::{BodyProfile, SquishBand};
use reachin_core::{AccessoryItem, ParentSocket, StrapProfile};

use super::AccessoryLod;
use super::anchors::{MeshBuilder, SocketFrame, SocketRegistry, expand_symmetry, sample_body_surface};

/// Generate a closed 3D circumferential strap band (`LegStrap`), optionally stacked in 1..=3 layers.
#[allow(clippy::too_many_arguments)]
pub fn build_leg_strap(
    item: &AccessoryItem,
    base_frame: &SocketFrame,
    width: f32,
    thickness: f32,
    layers: u8,
    layer_gap: f32,
    profile: StrapProfile,
    body: &dyn BodyProfile,
    squish_bands: &[SquishBand],
    lod: AccessoryLod,
    primary: &mut MeshBuilder,
    sockets: &mut SocketRegistry,
) {
    let segs: usize = match lod {
        AccessoryLod::Lod0 => 36,
        AccessoryLod::Lod1 => 24,
        AccessoryLod::Lod2 => 14,
    };
    let profile_steps: usize = match (profile, lod) {
        (StrapProfile::Flat, _) => 4,
        (StrapProfile::Rolled, AccessoryLod::Lod0) => 8,
        (StrapProfile::Rolled, AccessoryLod::Lod1) => 6,
        (StrapProfile::Rolled, AccessoryLod::Lod2) => 4,
        (StrapProfile::Piped, AccessoryLod::Lod0) => 8,
        (StrapProfile::Piped, AccessoryLod::Lod1) => 6,
        (StrapProfile::Piped, AccessoryLod::Lod2) => 4,
    };

    let base_clear = 0.0020;
    let half_w_s = (width / 1.02).clamp(0.004, 0.055) * 0.5;
    let gap_s = (layer_gap / 1.02).clamp(0.008, 0.09);

    for side in expand_symmetry(item.symmetry) {
        let count = layers.clamp(1, 3) as usize;
        for layer_idx in 0..count {
            let offset_layers = (layer_idx as f32) - (count.saturating_sub(1) as f32) * 0.5;
            let s_center = (base_frame.s + offset_layers * gap_s).clamp(0.04, 0.96);

            let mut rings: Vec<Vec<u32>> = Vec::with_capacity(segs + 1);
            for c in 0..=segs {
                let u = c as f32 / segs as f32;
                let theta = u * TAU;
                let mut ring = Vec::with_capacity(profile_steps + 1);

                for p in 0..=profile_steps {
                    let v = p as f32 / profile_steps as f32;
                    let (ds_norm, out_off) = match profile {
                        StrapProfile::Flat => match p % 4 {
                            0 => (-1.0, base_clear),
                            1 => (-1.0, base_clear + thickness),
                            2 => (1.0, base_clear + thickness),
                            3 => (1.0, base_clear),
                            _ => (-1.0, base_clear),
                        },
                        StrapProfile::Rolled => {
                            let a = v * TAU;
                            (-a.cos(), base_clear + thickness * 0.5 * (1.0 + a.sin()))
                        }
                        StrapProfile::Piped => {
                            let a = v * TAU;
                            let edge_bump = 1.0 + 0.35 * (a.cos().abs()).powf(3.0);
                            (
                                -a.cos(),
                                base_clear + thickness * 0.5 * (1.0 + a.sin()) * edge_bump,
                            )
                        }
                    };
                    let s = (s_center + ds_norm * half_w_s).clamp(0.03, 0.97);
                    let sample = sample_body_surface(body, side, s, theta, squish_bands);
                    let pos = sample.position + sample.normal * out_off;
                    // Compute smooth outward normal for the profile point.
                    let n = match profile {
                        StrapProfile::Flat => {
                            if p % 4 == 0 {
                                (-Vec3::Y).lerp(sample.normal, 0.35).normalize_or(sample.normal)
                            } else if p % 4 == 3 {
                                Vec3::Y.lerp(sample.normal, 0.35).normalize_or(sample.normal)
                            } else {
                                sample.normal
                            }
                        }
                        StrapProfile::Rolled | StrapProfile::Piped => {
                            let a = v * TAU;
                            (sample.normal * a.sin() + Vec3::Y * (-a.cos()))
                                .normalize_or(sample.normal)
                        }
                    };
                    let uv_u = u * 4.0;
                    ring.push(primary.push_vertex(
                        pos,
                        n,
                        sample.tangent,
                        [uv_u, v],
                        s,
                        sample.joints,
                        sample.weights,
                    ));
                }
                rings.push(ring);
            }

            for c in 0..segs {
                for p in 0..profile_steps {
                    primary.push_quad(
                        rings[c][p],
                        rings[c + 1][p],
                        rings[c + 1][p + 1],
                        rings[c][p + 1],
                    );
                }
            }
        }

        // Register semantic sockets on the outer face of the strap for child attachments.
        for (socket, theta_rad, s_off) in [
            (ParentSocket::Front, 0.0, 0.0),
            (ParentSocket::Outer, PI * 0.5, 0.0),
            (ParentSocket::Inner, -PI * 0.5, 0.0),
            (ParentSocket::Back, PI, 0.0),
            (ParentSocket::Bottom, 0.0, -half_w_s),
        ] {
            let s_sock = (base_frame.s + s_off).clamp(0.03, 0.96);
            let sample = sample_body_surface(body, side, s_sock, theta_rad, squish_bands);
            let frame = SocketFrame::from_sample(
                side,
                s_sock,
                theta_rad,
                sample,
                base_clear + thickness + 0.0005,
            );
            sockets.insert(&item.id, side, socket, frame);
        }
    }
}

/// Generate criss-cross ribbon lacing (`CrossLacing`) with optional metallic eyelets.
#[allow(clippy::too_many_arguments)]
pub fn build_cross_lacing(
    item: &AccessoryItem,
    base_frame: &SocketFrame,
    s_start: f32,
    s_end: f32,
    span_deg: f32,
    crossings: u8,
    ribbon_width: f32,
    thickness: f32,
    include_eyelets: bool,
    body: &dyn BodyProfile,
    squish_bands: &[SquishBand],
    lod: AccessoryLod,
    primary: &mut MeshBuilder,
    hardware: &mut MeshBuilder,
    sockets: &mut SocketRegistry,
) {
    let half_span = span_deg.to_radians() * 0.5;
    let s0 = s_start.clamp(0.06, 0.90);
    let s1 = s_end.clamp(s0 + 0.05, 0.96);
    let count = crossings.clamp(2, 10) as usize;
    let steps: usize = match lod {
        AccessoryLod::Lod0 => 10,
        AccessoryLod::Lod1 => 7,
        AccessoryLod::Lod2 => 5,
    };
    let half_w = ribbon_width * 0.5;
    let base_clear = 0.0024;

    for side in expand_symmetry(item.symmetry) {
        let center_theta = base_frame.theta;
        let theta_l = center_theta - half_span;
        let theta_r = center_theta + half_span;

        for k in 0..count {
            let t0 = k as f32 / count as f32;
            let t1 = (k + 1) as f32 / count as f32;
            let sk0 = s0 + (s1 - s0) * t0;
            let sk1 = s0 + (s1 - s0) * t1;

            // Draw both diagonals (with a tiny radial stagger so ribbons never Z-fight).
            for (diag_idx, (ta, tb)) in [(theta_l, theta_r), (theta_r, theta_l)].iter().enumerate() {
                let lift = base_clear + thickness * 0.6 + (diag_idx as f32) * (thickness * 0.55);
                let mut left_top = Vec::with_capacity(steps + 1);
                let mut right_top = Vec::with_capacity(steps + 1);

                for st in 0..=steps {
                    let u = st as f32 / steps as f32;
                    let s = sk0 + (sk1 - sk0) * u;
                    let theta = ta + (tb - ta) * u;
                    let sample = sample_body_surface(body, side, s, theta, squish_bands);
                    let up = Vec3::Y;
                    let side_dir = sample.tangent;
                    let ribbon_dir = (side_dir * (tb - ta) + up * (sk1 - sk0) * 10.0)
                        .normalize_or(side_dir);
                    let width_dir = sample.normal.cross(ribbon_dir).normalize_or(up);
                    let center = sample.position + sample.normal * lift;

                    left_top.push(primary.push_vertex(
                        center - width_dir * half_w,
                        sample.normal,
                        ribbon_dir,
                        [u, 0.0],
                        s,
                        sample.joints,
                        sample.weights,
                    ));
                    right_top.push(primary.push_vertex(
                        center + width_dir * half_w,
                        sample.normal,
                        ribbon_dir,
                        [u, 1.0],
                        s,
                        sample.joints,
                        sample.weights,
                    ));
                }
                for st in 0..steps {
                    primary.push_quad(
                        left_top[st],
                        left_top[st + 1],
                        right_top[st + 1],
                        right_top[st],
                    );
                }
            }

            // Optional metallic grommet eyelets along left & right edges.
            if include_eyelets && lod != AccessoryLod::Lod2 {
                let eye_sides = if lod == AccessoryLod::Lod0 { 8 } else { 6 };
                let ring_r = (ribbon_width * 0.42).clamp(0.0028, 0.006);
                let tube_r = (ring_r * 0.34).clamp(0.0009, 0.002);
                for &th in &[theta_l, theta_r] {
                    let sample = sample_body_surface(body, side, sk0, th, squish_bands);
                    let frame = SocketFrame::from_sample(side, sk0, th, sample, base_clear + 0.0006);
                    let pts: Vec<Vec3> = (0..eye_sides)
                        .map(|i| {
                            let a = (i as f32 / eye_sides as f32) * TAU;
                            frame.transform(a.cos() * ring_r, a.sin() * ring_r, 0.0)
                        })
                        .collect();
                    hardware.push_tube_along_curve(
                        &pts,
                        true,
                        tube_r,
                        5,
                        sk0,
                        frame.joints,
                        frame.weights,
                    );
                }
            }
        }

        let top_sample = sample_body_surface(body, side, s1, center_theta, squish_bands);
        let top_frame = SocketFrame::from_sample(side, s1, center_theta, top_sample, base_clear + thickness);
        sockets.insert(&item.id, side, ParentSocket::Front, top_frame);
        sockets.insert(&item.id, side, ParentSocket::Outer, top_frame);
        sockets.insert(&item.id, side, ParentSocket::Bottom, *base_frame);
    }
}
