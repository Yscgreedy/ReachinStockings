//! Rigid-skinned decorative ornaments: `BowRibbon`, `Hardware`, and `Charm`.

use std::f32::consts::{PI, TAU};

use glam::Vec3;
use reachin_core::{AccessoryItem, CharmShape, HardwareShape, ParentSocket};

use super::AccessoryLod;
use super::anchors::{MeshBuilder, SocketFrame, SocketRegistry};

/// Build a sculpted 3D satin/ribbon bow (`BowRibbon`) at a resolved socket frame.
#[allow(clippy::too_many_arguments)]
pub fn build_bow_ribbon(
    item: &AccessoryItem,
    frame: &SocketFrame,
    loop_width: f32,
    loop_puff: f32,
    double_layer: bool,
    tail_length: f32,
    tail_spread_deg: f32,
    knot_size: f32,
    tilt_deg: f32,
    lod: AccessoryLod,
    mesh: &mut MeshBuilder,
    sockets: &mut SocketRegistry,
) {
    let tilt = tilt_deg.to_radians();
    let ax_x = frame.right_dir() * tilt.cos() + frame.bitangent * tilt.sin();
    let ax_y = -frame.right_dir() * tilt.sin() + frame.bitangent * tilt.cos();
    let ax_z = frame.normal;
    let origin = frame.position + ax_z * (knot_size * 0.55 + 0.0012);

    let to_world = |lx: f32, ly: f32, lz: f32| origin + ax_x * lx + ax_y * ly + ax_z * lz;

    // 1. Center knot pillow.
    let (knot_st, knot_sl) = match lod {
        AccessoryLod::Lod0 => (8, 10),
        AccessoryLod::Lod1 => (6, 8),
        AccessoryLod::Lod2 => (4, 6),
    };
    mesh.push_ellipsoid(
        origin,
        ax_x,
        ax_y,
        ax_z,
        Vec3::new(knot_size * 0.95, knot_size * 1.15, knot_size * 0.72),
        knot_st,
        knot_sl,
        frame.s,
        frame.joints,
        frame.weights,
    );

    // 2. Sculpted puffed ribbon loops (left & right; optional second inner layer).
    let loop_steps: usize = match lod {
        AccessoryLod::Lod0 => 14,
        AccessoryLod::Lod1 => 10,
        AccessoryLod::Lod2 => 7,
    };
    let layer_count = if double_layer && lod != AccessoryLod::Lod2 {
        2
    } else {
        1
    };

    for layer in 0..layer_count {
        let scale = if layer == 0 { 1.0 } else { 0.68 };
        let z_off = if layer == 0 { 0.0 } else { loop_puff * 0.52 };
        let lw = loop_width * scale;
        let lp = loop_puff * scale;

        for sign in [-1.0f32, 1.0f32] {
            let mut top_ring = Vec::with_capacity(loop_steps + 1);
            let mut bot_ring = Vec::with_capacity(loop_steps + 1);
            for i in 0..=loop_steps {
                let t = i as f32 / loop_steps as f32;
                let a = t * TAU;
                // Teardrop bow loop silhouette curving out in X and puffing out in +Z.
                let ex = sign * (lw * 0.5 * (1.0 - a.cos()) + knot_size * 0.25);
                let ey = lw * 0.34 * a.sin() * (0.4 + 0.6 * ((1.0 - a.cos()) * 0.5));
                let ez = z_off + lp * (0.35 + 0.65 * a.sin().abs()) * (1.0 - 0.35 * (a.cos() + 1.0) * 0.5);
                let width_h = lw * (0.14 + 0.20 * ((1.0 - a.cos()) * 0.5));
                let p_c = to_world(ex, ey, ez);
                let n_dir = (ax_z * (0.45 + 0.55 * a.sin().abs()) + ax_x * (sign * 0.25)).normalize_or(ax_z);
                top_ring.push(mesh.push_vertex(
                    p_c + ax_y * width_h,
                    n_dir,
                    ax_x,
                    [t, 0.0],
                    frame.s,
                    frame.joints,
                    frame.weights,
                ));
                bot_ring.push(mesh.push_vertex(
                    p_c - ax_y * width_h,
                    n_dir,
                    ax_x,
                    [t, 1.0],
                    frame.s,
                    frame.joints,
                    frame.weights,
                ));
            }
            for i in 0..loop_steps {
                mesh.push_quad(top_ring[i], top_ring[i + 1], bot_ring[i + 1], bot_ring[i]);
            }
        }
    }

    // 3. Flowing arched ribbon tails hanging downward.
    if tail_length > 0.002 {
        let spread = tail_spread_deg.to_radians();
        let tail_steps: usize = match lod {
            AccessoryLod::Lod0 => 8,
            AccessoryLod::Lod1 => 5,
            AccessoryLod::Lod2 => 4,
        };
        for sign in [-1.0f32, 1.0f32] {
            let mut l_verts = Vec::with_capacity(tail_steps + 1);
            let mut r_verts = Vec::with_capacity(tail_steps + 1);
            for i in 0..=tail_steps {
                let u = i as f32 / tail_steps as f32;
                let dist = u * tail_length;
                let cx = sign * (knot_size * 0.35 + dist * spread.sin());
                let cy = -knot_size * 0.4 - dist * spread.cos();
                // Gentle outward arch so tails clear the thigh smoothly.
                let cz = 0.002 + (u * PI).sin() * 0.0055 - u * 0.002;
                let half_w = loop_width * (0.16 + 0.14 * u);
                let side_dir = (ax_x * spread.cos() + ax_y * (sign * spread.sin())).normalize_or(ax_x);
                let center = to_world(cx, cy, cz);
                l_verts.push(mesh.push_vertex(
                    center - side_dir * half_w,
                    ax_z,
                    side_dir,
                    [0.0, u],
                    frame.s,
                    frame.joints,
                    frame.weights,
                ));
                r_verts.push(mesh.push_vertex(
                    center + side_dir * half_w,
                    ax_z,
                    side_dir,
                    [1.0, u],
                    frame.s,
                    frame.joints,
                    frame.weights,
                ));
            }
            for i in 0..tail_steps {
                mesh.push_quad(l_verts[i], r_verts[i], r_verts[i + 1], l_verts[i + 1]);
            }
        }
    }

    // Expose bottom socket right below knot center for hanging charms/chains.
    let mut bottom = *frame;
    bottom.position = to_world(0.0, -knot_size * 1.1, 0.0);
    sockets.insert(&item.id, frame.side, ParentSocket::Bottom, bottom);
    sockets.insert(&item.id, frame.side, ParentSocket::Front, *frame);
}

/// Build rigid-skinned metallic hardware (`ORing`, `DRing`, `HeartRing`, `PinBuckle`, `RivetStud`).
#[allow(clippy::too_many_arguments)]
pub fn build_hardware(
    item: &AccessoryItem,
    frame: &SocketFrame,
    shape: HardwareShape,
    radius: f32,
    tube_radius: f32,
    tilt_deg: f32,
    lod: AccessoryLod,
    mesh: &mut MeshBuilder,
    sockets: &mut SocketRegistry,
) {
    let tilt = tilt_deg.to_radians();
    let ax_x = frame.right_dir() * tilt.cos() + frame.bitangent * tilt.sin();
    let ax_y = -frame.right_dir() * tilt.sin() + frame.bitangent * tilt.cos();
    let ax_z = frame.normal;
    let origin = frame.position + ax_z * (tube_radius * 1.15 + 0.0012);
    let to_world = |lx: f32, ly: f32, lz: f32| origin + ax_x * lx + ax_y * ly + ax_z * lz;

    let (curve_segs, tube_sides) = match lod {
        AccessoryLod::Lod0 => (24usize, 8usize),
        AccessoryLod::Lod1 => (16usize, 6usize),
        AccessoryLod::Lod2 => (10usize, 5usize),
    };

    match shape {
        HardwareShape::ORing => {
            let pts: Vec<Vec3> = (0..curve_segs)
                .map(|i| {
                    let a = (i as f32 / curve_segs as f32) * TAU;
                    to_world(a.cos() * radius, a.sin() * radius, 0.0)
                })
                .collect();
            mesh.push_tube_along_curve(&pts, true, tube_radius, tube_sides, frame.s, frame.joints, frame.weights);
        }
        HardwareShape::DRing => {
            let mut pts = Vec::with_capacity(curve_segs + 2);
            pts.push(to_world(-radius, radius * 0.55, 0.0));
            pts.push(to_world(radius, radius * 0.55, 0.0));
            let arc = curve_segs / 2 + 2;
            for i in 0..=arc {
                let a = -(i as f32 / arc as f32) * PI;
                pts.push(to_world(a.cos() * radius, radius * 0.55 + a.sin() * radius * 1.05, 0.0));
            }
            mesh.push_tube_along_curve(&pts, true, tube_radius, tube_sides, frame.s, frame.joints, frame.weights);
        }
        HardwareShape::HeartRing => {
            let segs = curve_segs.max(16);
            let scale = radius / 16.0;
            let pts: Vec<Vec3> = (0..segs)
                .map(|i| {
                    let t = (i as f32 / segs as f32) * TAU;
                    let hx = 16.0 * t.sin().powi(3);
                    let hy = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                    to_world(hx * scale, hy * scale, 0.0)
                })
                .collect();
            mesh.push_tube_along_curve(&pts, true, tube_radius, tube_sides, frame.s, frame.joints, frame.weights);
        }
        HardwareShape::PinBuckle => {
            let hw = radius * 1.15;
            let hh = radius * 0.78;
            let pts = vec![
                to_world(-hw, -hh, 0.0),
                to_world(hw, -hh, 0.0),
                to_world(hw, hh, 0.0),
                to_world(-hw, hh, 0.0),
            ];
            mesh.push_tube_along_curve(&pts, true, tube_radius, tube_sides, frame.s, frame.joints, frame.weights);
            // Center prong pin.
            mesh.push_box(
                to_world(0.0, 0.0, tube_radius * 0.25),
                ax_x,
                ax_y,
                ax_z,
                Vec3::new(hw * 0.92, tube_radius * 0.55, tube_radius * 0.55),
                frame.s,
                frame.joints,
                frame.weights,
            );
        }
        HardwareShape::RivetStud => {
            mesh.push_ellipsoid(
                origin,
                ax_x,
                ax_y,
                ax_z,
                Vec3::new(radius * 0.75, radius * 0.75, radius * 0.55),
                6,
                10,
                frame.s,
                frame.joints,
                frame.weights,
            );
        }
    }

    let mut bottom = *frame;
    bottom.position = to_world(0.0, -radius * 0.95, 0.0);
    sockets.insert(&item.id, frame.side, ParentSocket::Bottom, bottom);
    sockets.insert(&item.id, frame.side, ParentSocket::Front, *frame);
}

/// Build a rigid-skinned hanging pendant (`Charm`) suspended from a socket frame.
pub fn build_charm(
    frame: &SocketFrame,
    shape: CharmShape,
    size: f32,
    drop_length: f32,
    lod: AccessoryLod,
    mesh: &mut MeshBuilder,
) {
    let ax_x = frame.right_dir();
    let ax_y = frame.bitangent;
    let ax_z = frame.normal;
    let origin = frame.position + ax_z * (size * 0.45 + 0.0018);
    let to_world = |lx: f32, ly: f32, lz: f32| origin + ax_x * lx + ax_y * ly + ax_z * lz;

    // Small jump link / bail stem connecting socket to charm.
    let stem = vec![to_world(0.0, 0.0, 0.0), to_world(0.0, -drop_length, 0.0)];
    mesh.push_tube_along_curve(
        &stem,
        false,
        (size * 0.08).clamp(0.0007, 0.0018),
        5,
        frame.s,
        frame.joints,
        frame.weights,
    );

    let center = to_world(0.0, -drop_length - size * 0.55, 0.0);
    let (st, sl) = match lod {
        AccessoryLod::Lod0 => (8, 12),
        AccessoryLod::Lod1 => (6, 8),
        AccessoryLod::Lod2 => (4, 6),
    };

    match shape {
        CharmShape::PearlDrop => {
            mesh.push_ellipsoid(
                center,
                ax_x,
                ax_y,
                ax_z,
                Vec3::new(size * 0.62, size * 0.80, size * 0.62),
                st,
                sl,
                frame.s,
                frame.joints,
                frame.weights,
            );
        }
        CharmShape::Heart => {
            let scale = size / 16.0;
            let pts: Vec<Vec3> = (0..18)
                .map(|i| {
                    let t = (i as f32 / 18.0) * TAU;
                    let hx = 16.0 * t.sin().powi(3);
                    let hy = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                    center + ax_x * (hx * scale) + ax_y * (hy * scale)
                })
                .collect();
            mesh.push_tube_along_curve(
                &pts,
                true,
                size * 0.22,
                6,
                frame.s,
                frame.joints,
                frame.weights,
            );
        }
        CharmShape::Cross => {
            let bar = size * 0.16;
            mesh.push_box(
                center,
                ax_x,
                ax_y,
                ax_z,
                Vec3::new(bar, size * 0.95, bar * 0.85),
                frame.s,
                frame.joints,
                frame.weights,
            );
            mesh.push_box(
                center + ax_y * (size * 0.26),
                ax_x,
                ax_y,
                ax_z,
                Vec3::new(size * 0.62, bar, bar * 0.85),
                frame.s,
                frame.joints,
                frame.weights,
            );
        }
        CharmShape::Bell => {
            mesh.push_ellipsoid(
                center + ax_y * (size * 0.1),
                ax_x,
                ax_y,
                ax_z,
                Vec3::new(size * 0.65, size * 0.72, size * 0.65),
                st,
                sl,
                frame.s,
                frame.joints,
                frame.weights,
            );
            mesh.push_ellipsoid(
                center - ax_y * (size * 0.58),
                ax_x,
                ax_y,
                ax_z,
                Vec3::splat(size * 0.22),
                4,
                6,
                frame.s,
                frame.joints,
                frame.weights,
            );
        }
        CharmShape::Star => {
            let segs = 10usize;
            let pts: Vec<Vec3> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU + PI * 0.5;
                    let r = if i % 2 == 0 { size * 0.9 } else { size * 0.42 };
                    center + ax_x * (a.cos() * r) + ax_y * (a.sin() * r)
                })
                .collect();
            mesh.push_tube_along_curve(
                &pts,
                true,
                size * 0.14,
                5,
                frame.s,
                frame.joints,
                frame.weights,
            );
        }
        CharmShape::Diamond => {
            let top = center + ax_y * (size * 0.9);
            let bot = center - ax_y * (size * 0.9);
            let r = size * 0.58;
            let eq = [
                center + ax_x * r,
                center + ax_z * r,
                center - ax_x * r,
                center - ax_z * r,
            ];
            for i in 0..4 {
                let p0 = eq[i];
                let p1 = eq[(i + 1) % 4];
                let n_top = (p0 - top).cross(p1 - top).normalize_or(ax_z);
                let i0 = mesh.push_vertex(top, n_top, ax_x, [0.5, 1.0], frame.s, frame.joints, frame.weights);
                let i1 = mesh.push_vertex(p0, n_top, ax_x, [0.0, 0.5], frame.s, frame.joints, frame.weights);
                let i2 = mesh.push_vertex(p1, n_top, ax_x, [1.0, 0.5], frame.s, frame.joints, frame.weights);
                mesh.push_tri(i0, i1, i2);

                let n_bot = (p1 - bot).cross(p0 - bot).normalize_or(ax_z);
                let b0 = mesh.push_vertex(bot, n_bot, ax_x, [0.5, 0.0], frame.s, frame.joints, frame.weights);
                let b1 = mesh.push_vertex(p1, n_bot, ax_x, [1.0, 0.5], frame.s, frame.joints, frame.weights);
                let b2 = mesh.push_vertex(p0, n_bot, ax_x, [0.0, 0.5], frame.s, frame.joints, frame.weights);
                mesh.push_tri(b0, b1, b2);
            }
        }
    }
}
