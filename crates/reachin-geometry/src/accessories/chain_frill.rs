//! Procedural `ChainDrape` (interlocking catenary links) and `LaceFrill` (pleated ruffle).

use std::f32::consts::{PI, TAU};

use glam::Vec3;
use reachin_body::{BodyProfile, SquishBand};
use reachin_core::{AccessoryItem, ParentSocket};

use super::AccessoryLod;
use super::anchors::{MeshBuilder, SocketFrame, SocketRegistry, expand_symmetry, sample_body_surface};

/// Build interlocking oval chain links draping along a catenary curve around the leg or waist.
#[allow(clippy::too_many_arguments)]
pub fn build_chain_drape(
    item: &AccessoryItem,
    base_frame: &SocketFrame,
    end_s_offset: f32,
    end_theta_offset_deg: f32,
    full_wrap: bool,
    link_count: u16,
    sag: f32,
    thickness: f32,
    body: &dyn BodyProfile,
    squish_bands: &[SquishBand],
    lod: AccessoryLod,
    mesh: &mut MeshBuilder,
) {
    let links = match lod {
        AccessoryLod::Lod0 => link_count.clamp(6, 56) as usize,
        AccessoryLod::Lod1 => (link_count.clamp(6, 56) as usize * 2 / 3).max(6),
        AccessoryLod::Lod2 => (link_count.clamp(6, 56) as usize / 2).max(5),
    };
    let (link_segs, tube_sides) = match lod {
        AccessoryLod::Lod0 => (10usize, 6usize),
        AccessoryLod::Lod1 => (8usize, 5usize),
        AccessoryLod::Lod2 => (6usize, 4usize),
    };
    let total_theta = if full_wrap {
        TAU
    } else {
        end_theta_offset_deg.to_radians()
    };
    let ds_total = if full_wrap { 0.0 } else { end_s_offset };
    let base_clear = 0.0028 + thickness;

    for side in expand_symmetry(item.symmetry) {
        let mut centers = Vec::with_capacity(links + 1);
        let mut samples = Vec::with_capacity(links + 1);

        for i in 0..=links {
            let t = i as f32 / links as f32;
            let sag_s = if full_wrap {
                (sag / 1.02) * 0.5 * (1.0 - (t * TAU).cos()) * 0.35
            } else {
                (sag / 1.02) * 4.0 * t * (1.0 - t)
            };
            let s = (base_frame.s + ds_total * t - sag_s).clamp(0.03, 0.96);
            let theta = base_frame.theta + total_theta * t;
            let sample = sample_body_surface(body, side, s, theta, squish_bands);
            centers.push(sample.position + sample.normal * base_clear);
            samples.push((s, sample));
        }

        for i in 0..links {
            let p0 = centers[i];
            let p1 = centers[i + 1];
            let mid = (p0 + p1) * 0.5;
            let seg = p1 - p0;
            let seg_len = seg.length().max(0.002);
            let tangent = seg / seg_len;
            let (_, sample) = samples[i];
            let normal = sample.normal.normalize_or(Vec3::Z);
            let binorm = tangent.cross(normal).normalize_or(Vec3::Y);
            let ortho_n = binorm.cross(tangent).normalize_or(normal);

            // Alternate link roll by 90° so neighboring ovals interlock cleanly.
            let minor_axis = if i % 2 == 0 { binorm } else { ortho_n };
            let rx = seg_len * 0.68;
            let ry = (thickness * 2.2).clamp(0.0014, (rx * 0.72).max(0.0016));
            let pts: Vec<Vec3> = (0..link_segs)
                .map(|j| {
                    let a = (j as f32 / link_segs as f32) * TAU;
                    mid + tangent * (a.cos() * rx) + minor_axis * (a.sin() * ry)
                })
                .collect();

            // Each rigid link inherits weights from its center point on the leg.
            mesh.push_tube_along_curve(
                &pts,
                true,
                thickness,
                tube_sides,
                samples[i].0,
                sample.joints,
                sample.weights,
            );
        }
    }
}

/// Build a 3D pleated & scalloped lace frill ruffle (`LaceFrill`) around the leg or waist.
#[allow(clippy::too_many_arguments)]
pub fn build_lace_frill(
    item: &AccessoryItem,
    base_frame: &SocketFrame,
    width: f32,
    pleats: u16,
    flare_deg: f32,
    layers: u8,
    scallop: f32,
    body: &dyn BodyProfile,
    squish_bands: &[SquishBand],
    lod: AccessoryLod,
    mesh: &mut MeshBuilder,
    sockets: &mut SocketRegistry,
) {
    let pleats = pleats.clamp(6, 40) as f32;
    let segs: usize = match lod {
        AccessoryLod::Lod0 => ((pleats * 4.0) as usize).clamp(48, 128),
        AccessoryLod::Lod1 => ((pleats * 2.5) as usize).clamp(32, 84),
        AccessoryLod::Lod2 => ((pleats * 1.5) as usize).clamp(20, 48),
    };
    let rows: usize = match lod {
        AccessoryLod::Lod0 => 4,
        AccessoryLod::Lod1 => 3,
        AccessoryLod::Lod2 => 2,
    };
    let layer_count = layers.clamp(1, 2) as usize;
    let flare = flare_deg.to_radians();
    let base_clear = 0.0022;

    for side in expand_symmetry(item.symmetry) {
        for layer_idx in 0..layer_count {
            let layer_scale = if layer_idx == 0 { 1.0 } else { 0.72 };
            let layer_s_off = (layer_idx as f32) * 0.006;
            let layer_out = (layer_idx as f32) * 0.0022;
            let w_m = width * layer_scale;
            let w_s = (w_m / 1.02).clamp(0.01, 0.09);

            let mut grid: Vec<Vec<u32>> = Vec::with_capacity(rows + 1);
            for r in 0..=rows {
                let v = r as f32 / rows as f32; // 0 = attached rim, 1 = outer ruffled hem
                let mut ring = Vec::with_capacity(segs + 1);
                for c in 0..=segs {
                    let u = c as f32 / segs as f32;
                    let theta = u * TAU;
                    let wave = (theta * pleats + (layer_idx as f32) * 1.1).sin();
                    let scallop_mod = 1.0 - scallop.clamp(0.0, 1.0) * 0.25 * (1.0 - wave.abs());
                    let s = (base_frame.s + layer_s_off - v * w_s * flare.cos() * scallop_mod)
                        .clamp(0.03, 0.97);
                    let sample = sample_body_surface(body, side, s, theta, squish_bands);
                    let ruffle_amp = w_m * 0.26 * v;
                    let out_off = base_clear + layer_out + v * w_m * flare.sin() + wave * ruffle_amp;
                    let pos = sample.position + sample.normal * out_off;
                    let n = (sample.normal + sample.tangent * (wave * 0.28 * v)).normalize_or(sample.normal);
                    ring.push(mesh.push_vertex(
                        pos,
                        n,
                        sample.tangent,
                        [u * pleats * 0.5, v],
                        s,
                        sample.joints,
                        sample.weights,
                    ));
                }
                grid.push(ring);
            }
            for r in 0..rows {
                for c in 0..segs {
                    mesh.push_quad(grid[r][c], grid[r][c + 1], grid[r + 1][c + 1], grid[r + 1][c]);
                }
            }
        }

        // Expose semantic sockets on the outer face of the frill's attached rim.
        for (socket, theta_rad) in [
            (ParentSocket::Front, 0.0),
            (ParentSocket::Outer, PI * 0.5),
            (ParentSocket::Inner, -PI * 0.5),
            (ParentSocket::Back, PI),
        ] {
            let sample = sample_body_surface(body, side, base_frame.s, theta_rad, squish_bands);
            sockets.insert(
                &item.id,
                side,
                socket,
                SocketFrame::from_sample(side, base_frame.s, theta_rad, sample, base_clear + 0.003),
            );
        }
    }
}
