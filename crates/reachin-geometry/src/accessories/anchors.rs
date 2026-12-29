//! Shared socket frame resolution and low-poly procedural mesh builder helpers.

use std::collections::HashMap;
use std::f32::consts::TAU;

use glam::Vec3;
use reachin_body::{BodyProfile, LegSide, SquishBand, SurfaceSample};
use reachin_core::{AccessoryAnchor, ParentSocket, SymmetryMode};

use crate::mesh_types::{GarmentVertex, GeneratedMesh};

/// Resolved 3D frame on the body or parent accessory surface.
#[derive(Debug, Clone, Copy)]
pub struct SocketFrame {
    pub side: Option<LegSide>,
    pub s: f32,
    /// Angle in radians following the convention `0 = front`, `+π/2 = outer/lateral`,
    /// `-π/2 = inner/medial`, `±π = back`.
    pub theta: f32,
    pub position: Vec3,
    pub normal: Vec3,
    pub tangent: Vec3,
    pub bitangent: Vec3,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

impl SocketFrame {
    pub fn from_sample(
        side: Option<LegSide>,
        s: f32,
        theta: f32,
        sample: SurfaceSample,
        normal_offset: f32,
    ) -> Self {
        let normal = sample.normal.normalize_or(Vec3::Z);
        let tangent = (sample.tangent - normal * sample.tangent.dot(normal)).normalize_or(Vec3::X);
        // Upward bitangent aligned with +Y when on a vertical leg.
        let mut bitangent = normal.cross(tangent).normalize_or(Vec3::Y);
        if bitangent.y < 0.0 {
            bitangent = -bitangent;
        }
        let mut weights = sample.weights;
        let wsum: f32 = weights.iter().sum();
        if wsum > 1e-6 {
            for w in &mut weights {
                *w /= wsum;
            }
        } else {
            weights = [1.0, 0.0, 0.0, 0.0];
        }
        Self {
            side,
            s,
            theta,
            position: sample.position + normal * normal_offset,
            normal,
            tangent,
            bitangent,
            joints: sample.joints,
            weights,
        }
    }

    pub fn right_dir(&self) -> Vec3 {
        self.bitangent.cross(self.normal).normalize_or(self.tangent)
    }

    pub fn transform(&self, local_x: f32, local_y: f32, local_z: f32) -> Vec3 {
        let r = self.right_dir();
        self.position + r * local_x + self.bitangent * local_y + self.normal * local_z
    }

    pub fn transform_dir(&self, local_x: f32, local_y: f32, local_z: f32) -> Vec3 {
        let r = self.right_dir();
        (r * local_x + self.bitangent * local_y + self.normal * local_z).normalize_or(self.normal)
    }
}

/// Sample the body manifold using our unified accessory angle convention:
/// - For `Some(side)`: `theta = 0` front, `+π/2` outer/lateral, `-π/2` inner/medial, `±π` back.
/// - For `None` (waist): `theta = 0` front, `+π/2` left (+X), `-π/2` right (-X), `±π` back.
pub fn sample_body_surface(
    body: &dyn BodyProfile,
    side: Option<LegSide>,
    s: f32,
    theta: f32,
    squish_bands: &[SquishBand],
) -> SurfaceSample {
    let s = s.clamp(0.02, 0.98);
    match side {
        Some(leg_side) => body.sample_leg_with_squish_bands(leg_side, s, theta, squish_bands),
        None => body.sample_waist(s, theta),
    }
}

/// Sample a continuous transition surface from waist (`s >= 0.84`) to leg (`s < 0.82`)
/// used by vertical garter suspender straps so they never pinch at the hip junction.
pub fn sample_garter_path_surface(
    body: &dyn BodyProfile,
    side: LegSide,
    s: f32,
    leg_theta: f32,
    waist_theta: f32,
    squish_bands: &[SquishBand],
) -> SurfaceSample {
    let s = s.clamp(0.2, 0.98);
    let t = ((s - 0.80) / 0.08).clamp(0.0, 1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    if smooth <= 0.001 {
        return body.sample_leg_with_squish_bands(side, s, leg_theta, squish_bands);
    }
    if smooth >= 0.999 {
        return body.sample_waist(s, waist_theta);
    }
    let leg = body.sample_leg_with_squish_bands(side, s, leg_theta, squish_bands);
    let waist = body.sample_waist(s, waist_theta);
    SurfaceSample {
        position: leg.position.lerp(waist.position, smooth),
        normal: leg.normal.lerp(waist.normal, smooth).normalize_or(Vec3::Z),
        tangent: leg.tangent.lerp(waist.tangent, smooth).normalize_or(Vec3::X),
        circumference: leg.circumference,
        rest_circumference: leg.rest_circumference,
        stretch: leg.stretch,
        joints: if smooth > 0.5 { waist.joints } else { leg.joints },
        weights: if smooth > 0.5 { waist.weights } else { leg.weights },
    }
}

/// Expand a `SymmetryMode` into concrete leg/waist targets.
pub fn expand_symmetry(mode: SymmetryMode) -> Vec<Option<LegSide>> {
    match mode {
        SymmetryMode::BothMirrored => vec![Some(LegSide::Left), Some(LegSide::Right)],
        SymmetryMode::LeftOnly => vec![Some(LegSide::Left)],
        SymmetryMode::RightOnly => vec![Some(LegSide::Right)],
        SymmetryMode::WaistGlobal => vec![None],
    }
}

/// Registry mapping `(item_id, side, socket)` to resolved parent [`SocketFrame`]s.
#[derive(Default)]
pub struct SocketRegistry {
    map: HashMap<(String, Option<LegSide>, ParentSocket), SocketFrame>,
}

impl SocketRegistry {
    pub fn insert(
        &mut self,
        item_id: &str,
        side: Option<LegSide>,
        socket: ParentSocket,
        frame: SocketFrame,
    ) {
        self.map
            .insert((item_id.to_string(), side, socket), frame);
    }

    pub fn get(
        &self,
        item_id: &str,
        side: Option<LegSide>,
        socket: ParentSocket,
    ) -> Option<SocketFrame> {
        self.map
            .get(&(item_id.to_string(), side, socket))
            .copied()
            .or_else(|| {
                // Fall back to WaistGlobal parent socket when a leg child attaches to a garter belt.
                self.map
                    .get(&(item_id.to_string(), None, socket))
                    .copied()
            })
            .or_else(|| {
                self.map
                    .get(&(item_id.to_string(), side, ParentSocket::Front))
                    .copied()
            })
            .or_else(|| {
                self.map
                    .get(&(item_id.to_string(), None, ParentSocket::Front))
                    .copied()
            })
    }
}

/// Resolve an item's anchor for a single `side` target into a [`SocketFrame`].
pub fn resolve_anchor_frame(
    anchor: &AccessoryAnchor,
    side: Option<LegSide>,
    stocking_s_end: f32,
    body: &dyn BodyProfile,
    squish_bands: &[SquishBand],
    sockets: &SocketRegistry,
) -> SocketFrame {
    const BASE_CLEARANCE: f32 = 0.0024;
    match anchor {
        AccessoryAnchor::Surface {
            s,
            theta_deg,
            normal_offset,
        } => {
            let theta = theta_deg.to_radians();
            let sample = sample_body_surface(body, side, *s, theta, squish_bands);
            SocketFrame::from_sample(side, *s, theta, sample, BASE_CLEARANCE + normal_offset)
        }
        AccessoryAnchor::TrackWelt {
            offset_s,
            theta_deg,
            normal_offset,
        } => {
            let s = (stocking_s_end + *offset_s).clamp(0.03, 0.96);
            let theta = theta_deg.to_radians();
            let sample = sample_body_surface(body, side, s, theta, squish_bands);
            SocketFrame::from_sample(side, s, theta, sample, BASE_CLEARANCE + normal_offset)
        }
        AccessoryAnchor::AttachTo {
            parent_id,
            socket,
            offset_s,
            offset_theta_deg,
            normal_offset,
        } => {
            if let Some(parent) = sockets.get(parent_id, side, *socket) {
                if offset_s.abs() < 1e-4 && offset_theta_deg.abs() < 0.05 {
                    let mut frame = parent;
                    frame.position += frame.normal * *normal_offset;
                    frame.side = side.or(parent.side);
                    return frame;
                }
                let target_side = side.or(parent.side);
                let s = (parent.s + *offset_s).clamp(0.03, 0.96);
                let theta = parent.theta + offset_theta_deg.to_radians();
                let sample = sample_body_surface(body, target_side, s, theta, squish_bands);
                let mut frame =
                    SocketFrame::from_sample(target_side, s, theta, sample, BASE_CLEARANCE + normal_offset);
                // Preserve parent's rigid weights if we're hovering very close to the socket.
                if offset_s.abs() < 0.025 && offset_theta_deg.abs() < 8.0 {
                    frame.joints = parent.joints;
                    frame.weights = parent.weights;
                }
                frame
            } else {
                let s = (stocking_s_end - 0.03 + *offset_s).clamp(0.03, 0.96);
                let theta = offset_theta_deg.to_radians();
                let sample = sample_body_surface(body, side, s, theta, squish_bands);
                SocketFrame::from_sample(side, s, theta, sample, BASE_CLEARANCE + normal_offset)
            }
        }
    }
}

/// Lightweight mesh builder for clean, watertight procedural accessory parts.
pub struct MeshBuilder {
    pub name: String,
    pub vertices: Vec<GarmentVertex>,
    pub quads: Vec<[u32; 4]>,
    pub indices: Vec<u32>,
}

impl MeshBuilder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            vertices: Vec::new(),
            quads: Vec::new(),
            indices: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_vertex(
        &mut self,
        pos: Vec3,
        normal: Vec3,
        tangent: Vec3,
        uv: [f32; 2],
        s_param: f32,
        joints: [u16; 4],
        weights: [f32; 4],
    ) -> u32 {
        let n = normal.normalize_or(Vec3::Y);
        let t_raw = tangent - n * tangent.dot(n);
        let t = if t_raw.length_squared() > 1e-8 {
            t_raw.normalize()
        } else {
            let up = if n.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
            up.cross(n).normalize_or(Vec3::X)
        };
        let idx = self.vertices.len() as u32;
        self.vertices.push(GarmentVertex {
            position: pos.to_array(),
            normal: n.to_array(),
            tangent: [t.x, t.y, t.z, 1.0],
            uv,
            stretch: 1.0,
            s_param,
            joints,
            weights,
        });
        idx
    }

    pub fn push_quad(&mut self, i0: u32, i1: u32, i2: u32, i3: u32) {
        self.quads.push([i0, i1, i2, i3]);
        self.indices.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
    }

    pub fn push_tri(&mut self, i0: u32, i1: u32, i2: u32) {
        self.indices.extend_from_slice(&[i0, i1, i2]);
    }

    /// Sweep a closed circular tube along a 3D closed or open polyline with rigid skin weights.
    #[allow(clippy::too_many_arguments)]
    pub fn push_tube_along_curve(
        &mut self,
        points: &[Vec3],
        closed: bool,
        tube_radius: f32,
        sides: usize,
        s_param: f32,
        joints: [u16; 4],
        weights: [f32; 4],
    ) {
        let n_pts = points.len();
        if n_pts < 2 {
            return;
        }
        let sides = sides.max(4);
        let mut rings = Vec::with_capacity(n_pts);

        for i in 0..n_pts {
            let prev = if i == 0 {
                if closed {
                    points[n_pts - 1]
                } else {
                    points[0]
                }
            } else {
                points[i - 1]
            };
            let next = if i + 1 == n_pts {
                if closed { points[0] } else { points[i] }
            } else {
                points[i + 1]
            };
            let dir = (next - prev).normalize_or(Vec3::Y);
            let up = if dir.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
            let binorm = dir.cross(up).normalize_or(Vec3::X);
            let norm = binorm.cross(dir).normalize_or(Vec3::Z);

            let u = i as f32 / (n_pts - usize::from(!closed)).max(1) as f32;
            let mut ring = Vec::with_capacity(sides + 1);
            for j in 0..=sides {
                let v = j as f32 / sides as f32;
                let a = v * TAU;
                let radial = binorm * a.cos() + norm * a.sin();
                let pos = points[i] + radial * tube_radius;
                ring.push(self.push_vertex(pos, radial, dir, [u, v], s_param, joints, weights));
            }
            rings.push(ring);
        }

        let seg_count = if closed { n_pts } else { n_pts - 1 };
        for i in 0..seg_count {
            let i_next = (i + 1) % n_pts;
            for j in 0..sides {
                self.push_quad(
                    rings[i][j],
                    rings[i_next][j],
                    rings[i_next][j + 1],
                    rings[i][j + 1],
                );
            }
        }
    }

    /// Add a rigid-skinned oriented box (used for clasps, adjuster buckles, pin bars, crosses).
    #[allow(clippy::too_many_arguments)]
    pub fn push_box(
        &mut self,
        center: Vec3,
        ax_x: Vec3,
        ax_y: Vec3,
        ax_z: Vec3,
        half_extents: Vec3,
        s_param: f32,
        joints: [u16; 4],
        weights: [f32; 4],
    ) {
        let hx = ax_x * half_extents.x;
        let hy = ax_y * half_extents.y;
        let hz = ax_z * half_extents.z;
        let faces: [(Vec3, Vec3, Vec3, Vec3, Vec3); 6] = [
            (ax_z, ax_x, center - hx - hy + hz, center + hx - hy + hz, center + hx + hy + hz),
            (-ax_z, -ax_x, center + hx - hy - hz, center - hx - hy - hz, center - hx + hy - hz),
            (ax_x, -ax_z, center + hx - hy + hz, center + hx - hy - hz, center + hx + hy - hz),
            (-ax_x, ax_z, center - hx - hy - hz, center - hx - hy + hz, center - hx + hy + hz),
            (ax_y, ax_x, center - hx + hy + hz, center + hx + hy + hz, center + hx + hy - hz),
            (-ax_y, ax_x, center - hx - hy - hz, center + hx - hy - hz, center + hx - hy + hz),
        ];
        for (n, t, p0, p1, p2) in faces {
            let p3 = p0 + (p2 - p1);
            let i0 = self.push_vertex(p0, n, t, [0.0, 0.0], s_param, joints, weights);
            let i1 = self.push_vertex(p1, n, t, [1.0, 0.0], s_param, joints, weights);
            let i2 = self.push_vertex(p2, n, t, [1.0, 1.0], s_param, joints, weights);
            let i3 = self.push_vertex(p3, n, t, [0.0, 1.0], s_param, joints, weights);
            self.push_quad(i0, i1, i2, i3);
        }
    }

    /// Add a rigid-skinned UV sphere / ellipsoid (pearls, rivets, bell clappers).
    #[allow(clippy::too_many_arguments)]
    pub fn push_ellipsoid(
        &mut self,
        center: Vec3,
        ax_x: Vec3,
        ax_y: Vec3,
        ax_z: Vec3,
        radii: Vec3,
        stacks: usize,
        slices: usize,
        s_param: f32,
        joints: [u16; 4],
        weights: [f32; 4],
    ) {
        let stacks = stacks.max(4);
        let slices = slices.max(6);
        let mut rings = Vec::with_capacity(stacks + 1);
        for st in 0..=stacks {
            let v = st as f32 / stacks as f32;
            let phi = v * std::f32::consts::PI;
            let sin_p = phi.sin();
            let cos_p = phi.cos();
            let mut ring = Vec::with_capacity(slices + 1);
            for sl in 0..=slices {
                let u = sl as f32 / slices as f32;
                let th = u * TAU;
                let local = Vec3::new(sin_p * th.cos(), cos_p, sin_p * th.sin());
                let pos = center
                    + ax_x * (local.x * radii.x)
                    + ax_y * (local.y * radii.y)
                    + ax_z * (local.z * radii.z);
                let n = (ax_x * local.x + ax_y * local.y + ax_z * local.z).normalize_or(ax_y);
                let t = (ax_x * (-th.sin()) + ax_z * th.cos()).normalize_or(ax_x);
                ring.push(self.push_vertex(pos, n, t, [u, v], s_param, joints, weights));
            }
            rings.push(ring);
        }
        for st in 0..stacks {
            for sl in 0..slices {
                self.push_quad(
                    rings[st][sl],
                    rings[st + 1][sl],
                    rings[st + 1][sl + 1],
                    rings[st][sl + 1],
                );
            }
        }
    }

    pub fn build(self) -> GeneratedMesh {
        let squish_morph_deltas = vec![[0.0, 0.0, 0.0]; self.vertices.len()];
        GeneratedMesh {
            name: self.name,
            vertices: self.vertices,
            quads: self.quads,
            indices: self.indices,
            squish_morph_deltas,
        }
    }
}
