//! Procedural, preview-only fitting props. They never enter a stocking asset set.
use crate::{GarmentVertex, GeneratedMesh, StockingAssetSet};
use glam::{Mat4, Vec2, Vec3};
use reachin_body::{BodySource, SkinPalette, skeleton::bones};
use reachin_core::{PosePreset, Recipe, StudioShoes, StudioSupport};
use std::f32::consts::TAU;
const LEGACY_FLOOR: f32 = -0.0015;
const CLEARANCE: f32 = 0.003;
const N: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PropGroup {
    LeftFootwear,
    RightFootwear,
    Skirt,
    Support,
}

pub struct StudioPropMesh {
    group: PropGroup,
    pub mesh: GeneratedMesh,
    pub color: [f32; 3],
    pub roughness: f32,
    pub metalness: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct StudioContactAnchor {
    pub center: [f32; 2],
    pub radius: [f32; 2],
    pub weight: f32,
}
pub struct StudioScene {
    pub parts: Vec<StudioPropMesh>,
    pub ground_contacts: Vec<StudioContactAnchor>,
    pub replaces_bare_feet: bool,
    pub floor_y: f32,
    pub has_podium: bool,
}
impl Default for StudioScene {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            ground_contacts: Vec::new(),
            replaces_bare_feet: false,
            floor_y: LEGACY_FLOOR,
            has_podium: false,
        }
    }
}
#[derive(Clone, Copy)]
struct Sample {
    rest: Vec3,
    pos: Vec3,
    s: f32,
}
fn posed_points(mesh: &GeneratedMesh, palette: &SkinPalette) -> Vec<Sample> {
    mesh.vertices
        .iter()
        .filter_map(|v| {
            let rest = Vec3::from_array(v.position);
            let weights_sum: f32 = v.weights.iter().sum();
            let pos = if weights_sum > 0.0001 {
                v.joints
                    .iter()
                    .zip(v.weights)
                    .fold(Vec3::ZERO, |acc, (&j, w)| {
                        let m = Mat4::from_cols_array_2d(&palette.matrices[usize::from(j).min(15)]);
                        acc + m.transform_point3(rest) * (w / weights_sum)
                    })
            } else {
                Mat4::from_cols_array_2d(&palette.matrices[usize::from(v.joints[0]).min(15)])
                    .transform_point3(rest)
            };
            (pos.is_finite() && rest.is_finite() && v.s_param.is_finite()).then_some(Sample {
                rest,
                pos,
                s: v.s_param,
            })
        })
        .collect()
}
fn bounds(points: &[Vec3]) -> Option<(Vec3, Vec3)> {
    let (&first, tail) = points.split_first()?;
    Some(
        tail.iter()
            .fold((first, first), |(lo, hi), &p| (lo.min(p), hi.max(p))),
    )
}
fn xz(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}
struct MeshBuilder {
    mesh: GeneratedMesh,
}
impl MeshBuilder {
    fn new(name: &str) -> Self {
        Self {
            mesh: GeneratedMesh {
                name: name.into(),
                vertices: Vec::new(),
                quads: Vec::new(),
                indices: Vec::new(),
                squish_morph_deltas: Vec::new(),
            },
        }
    }
    fn point(&mut self, p: Vec3, uv: [f32; 2]) -> u32 {
        let id = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push(GarmentVertex {
            position: p.to_array(),
            normal: [0.; 3],
            tangent: [1., 0., 0., 1.],
            uv,
            stretch: 1.,
            s_param: 0.,
            joints: [0; 4],
            weights: [1., 0., 0., 0.],
        });
        id
    }
    fn tri(&mut self, a: u32, b: u32, c: u32) {
        let p = |id: u32| Vec3::from_array(self.mesh.vertices[id as usize].position);
        let n = (p(b) - p(a)).cross(p(c) - p(a));
        if n.length_squared() > 1e-16 {
            self.mesh.indices.extend([a, b, c]);
        }
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }
    fn part(
        mut self,
        group: PropGroup,
        color: [f32; 3],
        roughness: f32,
        metalness: f32,
    ) -> StudioPropMesh {
        let mut used = vec![false; self.mesh.vertices.len()];
        for &id in &self.mesh.indices {
            used[id as usize] = true;
        }
        let mut remap = vec![0u32; self.mesh.vertices.len()];
        let mut kept = Vec::new();
        for (i, v) in self.mesh.vertices.into_iter().enumerate() {
            if used[i] {
                remap[i] = kept.len() as u32;
                kept.push(v);
            }
        }
        self.mesh.vertices = kept;
        for id in &mut self.mesh.indices {
            *id = remap[*id as usize];
        }
        let mut normals = vec![Vec3::ZERO; self.mesh.vertices.len()];
        for tri in self.mesh.indices.chunks_exact(3) {
            let p = |id: u32| Vec3::from_array(self.mesh.vertices[id as usize].position);
            let n = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            for &id in tri {
                normals[id as usize] += n;
            }
        }
        for (v, n) in self.mesh.vertices.iter_mut().zip(normals) {
            let n = n.normalize_or(Vec3::Y);
            let t = (Vec3::X - n * n.x).normalize_or(Vec3::Z);
            v.normal = n.to_array();
            v.tangent = [t.x, t.y, t.z, 1.];
        }
        StudioPropMesh {
            group,
            mesh: self.mesh,
            color,
            roughness,
            metalness,
        }
    }
    fn tube(&mut self, center: Vec2, layers: &[(f32, f32)]) {
        let rings: Vec<Vec<u32>> = layers
            .iter()
            .map(|&(y, r)| {
                (0..N)
                    .map(|i| {
                        let a = TAU * i as f32 / N as f32;
                        self.point(
                            Vec3::new(center.x + r * a.cos(), y, center.y + r * a.sin()),
                            [i as f32 / N as f32, y],
                        )
                    })
                    .collect()
            })
            .collect();
        for w in rings.windows(2) {
            for i in 0..N {
                let j = (i + 1) % N;
                self.quad(w[0][i], w[1][i], w[1][j], w[0][j]);
            }
        }
        let c0 = self.point(Vec3::new(center.x, layers[0].0, center.y), [0.5, 0.5]);
        let c1 = self.point(
            Vec3::new(center.x, layers.last().unwrap().0, center.y),
            [0.5, 0.5],
        );
        for i in 0..N {
            let j = (i + 1) % N;
            self.tri(c0, rings[0][i], rings[0][j]);
            self.tri(c1, rings.last().unwrap()[j], rings.last().unwrap()[i]);
        }
    }
    fn rod(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32) {
        let axis = (b - a).normalize_or(Vec3::Y);
        let x = axis.cross(Vec3::Z).normalize_or(Vec3::X);
        let z = x.cross(axis).normalize_or(Vec3::Z);
        let ring = |m: &mut Self, p: Vec3, r: f32| -> Vec<u32> {
            (0..16)
                .map(|i| {
                    let t = TAU * i as f32 / 16.;
                    m.point(p + r * (t.cos() * x + t.sin() * z), [i as f32 / 16., 0.])
                })
                .collect()
        };
        let l = ring(self, a, ra);
        let u = ring(self, b, rb);
        let ac = self.point(a, [0.5, 0.5]);
        let bc = self.point(b, [0.5, 0.5]);
        for i in 0..16 {
            let j = (i + 1) % 16;
            self.quad(l[i], u[i], u[j], l[j]);
            self.tri(ac, l[i], l[j]);
            self.tri(bc, u[j], u[i]);
        }
    }
}
fn contact(points: &[Vec3], floor: f32) -> Option<StudioContactAnchor> {
    let touching: Vec<_> = points
        .iter()
        .copied()
        .filter(|p| p.y <= floor + 0.004)
        .collect();
    let (lo, hi) = bounds(&touching)?;
    Some(StudioContactAnchor {
        center: (xz((lo + hi) * 0.5)).to_array(),
        radius: (xz((hi - lo) * 0.5) + Vec2::splat(0.012)).to_array(),
        weight: 0.82,
    })
}
fn part_points(part: &StudioPropMesh) -> Vec<Vec3> {
    part.mesh
        .vertices
        .iter()
        .map(|v| Vec3::from_array(v.position))
        .collect()
}
fn add_shoe(
    samples: &[Sample],
    palette: &SkinPalette,
    left: bool,
    style: StudioShoes,
    scene: &mut StudioScene,
) -> Result<(), String> {
    let (index, side, label) = if left {
        (bones::FOOT_L, 1., "Left")
    } else {
        (bones::FOOT_R, -1., "Right")
    };
    let group = if left {
        PropGroup::LeftFootwear
    } else {
        PropGroup::RightFootwear
    };
    let matrix = Mat4::from_cols_array_2d(&palette.matrices[index]);
    let anchor = palette.leg_joints[if left { 2 } else { 5 }];
    let origin = Vec3::new(anchor[0], anchor[1], anchor[2]);
    let x = matrix.transform_vector3(Vec3::X).normalize_or(Vec3::X);
    let y = matrix.transform_vector3(Vec3::Y).normalize_or(Vec3::Y);
    let z = matrix.transform_vector3(Vec3::Z).normalize_or(Vec3::Z);
    let local = |p: Vec3| {
        let d = p - origin;
        Vec3::new(d.dot(x), d.dot(y), d.dot(z))
    };
    let world = |p: Vec3| origin + x * p.x + y * p.y + z * p.z;
    let foot: Vec<_> = samples
        .iter()
        .filter(|p| p.rest.x * side > 0.0 && p.s <= 0.115)
        .map(|p| local(p.pos))
        .collect();
    let (lo, hi) = bounds(&foot).ok_or("No valid foot support samples")?;
    if foot.len() < 20
        || !(0.12..=0.35).contains(&(hi.z - lo.z))
        || !(0.045..=0.18).contains(&(hi.x - lo.x))
    {
        return Err(format!(
            "{label} foot is outside the supported sample-shoe dimensions"
        ));
    }
    let steps = 24;
    let loz = lo.z - 0.006;
    let hiz = hi.z + 0.009;
    let dz = (hiz - loz) / steps as f32;
    let mut sections = Vec::with_capacity(steps + 1);
    for k in 0..=steps {
        let depth = loz + dz * k as f32;
        let near: Vec<_> = foot
            .iter()
            .copied()
            .filter(|p| (p.z - depth).abs() <= dz * 1.6)
            .collect();
        let (l, h) = bounds(&near).unwrap_or((lo, hi));
        let c = (l + h) * 0.5;
        let w = ((h.x - l.x) * 0.5 * 1.13 + CLEARANCE).max(0.012);
        let yr = ((h.y - l.y) * 0.5 * 1.13 + CLEARANCE).max(0.010);
        sections.push((depth, c.x, c.y, w, yr));
    }
    let mut upper = MeshBuilder::new(&format!("Studio_{label}_Upper"));
    let mut sole = MeshBuilder::new(&format!("Studio_{label}_Sole"));
    let upper_segments = 48;
    let sole_segments = 24;
    let mut ur = Vec::new();
    let mut sr = Vec::new();
    for (k, &(d, cx, cy, w, yr)) in sections.iter().enumerate() {
        ur.push(
            (0..upper_segments)
                .map(|i| {
                    let a = TAU * i as f32 / upper_segments as f32;
                    let shaped = |q: f32| q.signum() * q.abs().powf(0.52);
                    upper.point(
                        world(Vec3::new(
                            cx + w * shaped(a.cos()),
                            cy + yr * shaped(a.sin()),
                            d,
                        )),
                        [i as f32 / upper_segments as f32, k as f32 / steps as f32],
                    )
                })
                .collect::<Vec<_>>(),
        );
        sr.push(
            (0..sole_segments)
                .map(|i| {
                    let a = TAU * i as f32 / sole_segments as f32;
                    let shaped = |v: f32| v.signum() * v.abs().powf(0.52);
                    sole.point(
                        world(Vec3::new(
                            cx + (w + 0.0015) * shaped(a.cos()),
                            cy - yr - 0.0035 + 0.0035 * shaped(a.sin()),
                            d,
                        )),
                        [i as f32 / sole_segments as f32, k as f32 / steps as f32],
                    )
                })
                .collect::<Vec<_>>(),
        );
    }
    let vamp = if style == StudioShoes::HighHeels {
        0.64
    } else {
        0.48
    };
    for k in 0..steps {
        for i in 0..upper_segments {
            let j = (i + 1) % upper_segments;
            let angle = TAU * (i as f32 + 0.5) / upper_segments as f32;
            let t = (k as f32 + 0.5) / steps as f32;
            let taper = ((t - (vamp - 0.11)) / 0.11).clamp(0., 1.);
            let threshold = 0.30 + 0.70 * taper * taper * (3. - 2. * taper);
            if t < vamp && angle.sin() > threshold {
                continue;
            }
            upper.quad(ur[k][i], ur[k][j], ur[k + 1][j], ur[k + 1][i]);
        }
        for i in 0..sole_segments {
            let j = (i + 1) % sole_segments;
            sole.quad(sr[k][i], sr[k][j], sr[k + 1][j], sr[k + 1][i]);
        }
    }
    for end in [0, steps] {
        let (d, cx, cy, _, yr) = sections[end];
        let c = upper.point(world(Vec3::new(cx, cy, d)), [0.5, 0.5]);
        let q = sole.point(world(Vec3::new(cx, cy - yr - 0.0035, d)), [0.5, 0.5]);
        for i in 0..upper_segments {
            let j = (i + 1) % upper_segments;
            if end == 0 {
                if (TAU * (i as f32 + 0.5) / upper_segments as f32).sin() <= 0.30 {
                    upper.tri(c, ur[end][j], ur[end][i]);
                }
            } else {
                upper.tri(c, ur[end][i], ur[end][j]);
            }
        }
        for i in 0..sole_segments {
            let j = (i + 1) % sole_segments;
            if end == 0 {
                sole.tri(q, sr[end][j], sr[end][i]);
            } else {
                sole.tri(q, sr[end][i], sr[end][j]);
            }
        }
    }
    let pump = style == StudioShoes::HighHeels;
    let outsole = sole.part(
        group,
        if pump {
            [0.32, 0.018, 0.025]
        } else {
            [0.025, 0.020, 0.018]
        },
        0.43,
        0.,
    );
    let shoe_floor = part_points(&outsole)
        .iter()
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min);
    let (depth, cx, cy, w, yr) = sections[steps / 8];
    let heel = world(Vec3::new(cx, cy - yr - 0.008, depth));
    let height = heel.y - shoe_floor;
    if pump && height >= 0.02 {
        let mut post = MeshBuilder::new(&format!("Studio_{label}_Heel"));
        post.rod(
            Vec3::new(heel.x, shoe_floor + 0.004, heel.z),
            heel + Vec3::Y * 0.004,
            0.007,
            (w * 0.52).clamp(0.012, 0.026),
        );
        post.tube(
            xz(heel),
            &[(shoe_floor, 0.007), (shoe_floor + 0.004, 0.0075)],
        );
        scene
            .parts
            .push(post.part(group, [0.20, 0.018, 0.025], 0.22, 0.));
    } else if pump {
        return Err(format!("{label} pose cannot support a high heel"));
    }
    scene.parts.push(upper.part(
        group,
        [0.032, 0.024, 0.025],
        if pump { 0.20 } else { 0.36 },
        0.,
    ));
    scene.parts.push(outsole);
    Ok(())
}
fn support_floor_points(samples: &[Sample], scene: &StudioScene) -> Vec<Vec<Vec3>> {
    if scene.parts.is_empty() {
        [-1., 1.]
            .into_iter()
            .map(|side| {
                samples
                    .iter()
                    .filter(|p| p.rest.x * side > 0. && p.s < 0.14)
                    .map(|p| p.pos)
                    .collect()
            })
            .collect()
    } else {
        scene.parts.iter().map(part_points).collect()
    }
}
fn build_podium(scene: &mut StudioScene, floor_sets: &[Vec<Vec3>], top: f32) -> Result<(), String> {
    let all: Vec<_> = floor_sets.iter().flatten().copied().collect();
    let (lo, hi) = bounds(&all).ok_or("No support for podium")?;
    let center = xz((lo + hi) * 0.5);
    let r = all
        .iter()
        .map(|&p| xz(p).distance(center))
        .fold(0., f32::max)
        + 0.055;
    if !(0.12..=0.6).contains(&r) {
        return Err("Pose exceeds sample podium footprint".into());
    }
    let bottom = top - 0.055;
    let mut podium = MeshBuilder::new("Studio_Podium");
    podium.tube(
        center,
        &[
            (bottom, r - 0.006),
            (bottom + 0.006, r),
            (top - 0.006, r),
            (top, r - 0.006),
        ],
    );
    scene
        .parts
        .push(podium.part(PropGroup::Support, [0.73, 0.73, 0.70], 0.46, 0.));
    scene.floor_y = bottom;
    scene.ground_contacts.clear();
    scene.ground_contacts.push(StudioContactAnchor {
        center: center.to_array(),
        radius: [r, r],
        weight: 0.74,
    });
    scene.has_podium = true;
    Ok(())
}
fn point_segment_dist(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
    p.distance(a + d * t)
}
fn build_stool(samples: &[Sample], scene: &mut StudioScene) -> Result<f32, String> {
    let hips: Vec<_> = samples
        .iter()
        .filter(|p| (0.74..0.96).contains(&p.s))
        .map(|p| p.pos)
        .collect();
    let (lo, hi) = bounds(&hips).ok_or("No posterior hip samples for stool")?;
    let center = Vec2::new((lo.x + hi.x) * 0.5, lo.z + 0.075);
    let r = ((hi.x - lo.x) * 0.47).clamp(0.13, 0.19);
    let pad = r + 0.040;
    let under: Vec<_> = samples
        .iter()
        .filter(|p| p.s > 0.60 && xz(p.pos).distance(center) <= pad)
        .map(|p| p.pos)
        .collect();
    let top = under.iter().map(|p| p.y).fold(f32::INFINITY, f32::min) - 0.004;
    if !top.is_finite() || !(0.30..=0.95).contains(&(top - scene.floor_y)) {
        return Err("Seat contact not available for the selected pose".into());
    }
    let floor = scene.floor_y;
    let outer = r + 0.075;
    let legs = |rotation: f32| -> Vec<(Vec3, Vec3)> {
        (0..4)
            .map(|i| {
                let t = rotation + TAU * i as f32 / 4.;
                let d = Vec2::new(t.cos(), t.sin());
                let b = center + d * outer;
                let a = center + d * (r * 0.68);
                (
                    Vec3::new(b.x, floor + 0.024, b.y),
                    Vec3::new(a.x, top - 0.024, a.y),
                )
            })
            .collect()
    };
    let mut best = None;
    let mut clearance = 0.;
    for i in 0..12 {
        let candidate = legs(TAU * i as f32 / 48.);
        let distance = candidate
            .iter()
            .flat_map(|&(a, b)| {
                samples
                    .iter()
                    .filter(|p| p.s < 0.74)
                    .map(move |p| point_segment_dist(p.pos, a, b))
            })
            .fold(f32::INFINITY, f32::min);
        if distance > clearance {
            clearance = distance;
            best = Some(candidate);
        }
    }
    if clearance < 0.021 {
        return Err("Sample stool legs cannot clear the seated mannequin".into());
    }
    let mut seat = MeshBuilder::new("Studio_Stool_Seat");
    seat.tube(
        center,
        &[
            (top - 0.040, r - 0.008),
            (top - 0.034, r),
            (top - 0.006, r),
            (top, r - 0.006),
        ],
    );
    scene
        .parts
        .push(seat.part(PropGroup::Support, [0.66, 0.59, 0.48], 0.54, 0.));
    for (i, (a, b)) in best.unwrap().into_iter().enumerate() {
        let mut leg = MeshBuilder::new(&format!("Studio_Stool_Leg_{i}"));
        leg.rod(a, b, 0.014, 0.021);
        leg.tube(xz(a), &[(floor, 0.015), (floor + 0.024, 0.015)]);
        scene
            .parts
            .push(leg.part(PropGroup::Support, [0.30, 0.27, 0.22], 0.48, 0.));
        scene.ground_contacts.push(StudioContactAnchor {
            center: xz(a).to_array(),
            radius: [0.025, 0.025],
            weight: 0.74,
        });
    }
    Ok(top)
}
fn build_skirt(
    samples: &[Sample],
    scene: &mut StudioScene,
    seat_top: Option<f32>,
) -> Result<(), String> {
    let waist: Vec<_> = samples
        .iter()
        .filter(|p| p.s >= 0.94)
        .map(|p| p.pos)
        .collect();
    let (lo, hi) = bounds(&waist).ok_or("No waist samples for skirt")?;
    let top = hi.y - 0.012;
    let hem = seat_top.map_or(top - 0.25, |s| (top - 0.32).max(s + 0.012));
    if top - hem < 0.09 {
        return Err("Not enough free waist-to-seat space for sample skirt".into());
    }
    let segments = 144;
    let mut skirt = MeshBuilder::new("Studio_Pleated_Skirt");
    let mut rings = Vec::new();
    for i in 0..=9 {
        let t = i as f32 / 9.;
        let y = top + (hem - top) * t;
        let local: Vec<_> = samples
            .iter()
            .filter(|p| (p.pos.y - y).abs() <= 0.055)
            .map(|p| p.pos)
            .collect();
        let slice = if local.is_empty() { &waist } else { &local };
        let (l, h) = bounds(slice).unwrap_or((lo, hi));
        let center = xz((l + h) * 0.5);
        let margin = 0.016 + t * 0.016;
        let support: Vec<(Vec2, f32)> = (0..72)
            .map(|j| {
                let a = TAU * j as f32 / 72.;
                let n = Vec2::new(a.cos(), a.sin());
                let offset = slice
                    .iter()
                    .map(|p| (xz(*p) - center).dot(n))
                    .fold(0.04, f32::max)
                    + margin;
                (n, offset)
            })
            .collect();
        rings.push(
            (0..segments)
                .map(|j| {
                    let a = TAU * j as f32 / segments as f32;
                    let d = Vec2::new(a.cos(), a.sin());
                    let radius = support
                        .iter()
                        .filter_map(|(n, h)| {
                            let dot = n.dot(d);
                            (dot > 1e-5).then_some(h / dot)
                        })
                        .fold(f32::INFINITY, f32::min);
                    let pleat = 0.007 * t * (0.50 + 0.50 * (a * 24.).cos());
                    let p = center + d * (radius + pleat);
                    skirt.point(Vec3::new(p.x, y, p.y), [j as f32 / segments as f32, t])
                })
                .collect::<Vec<_>>(),
        );
    }
    for w in rings.windows(2) {
        for i in 0..segments {
            let j = (i + 1) % segments;
            skirt.quad(w[0][i], w[0][j], w[1][j], w[1][i]);
        }
    }
    scene
        .parts
        .push(skirt.part(PropGroup::Skirt, [0.055, 0.042, 0.052], 0.70, 0.));
    Ok(())
}
fn posed_mesh(mesh: &GeneratedMesh, palette: &SkinPalette) -> GeneratedMesh {
    let mut out = mesh.clone();
    for vertex in &mut out.vertices {
        let weights = vertex.weights;
        let sum: f32 = weights.iter().sum();
        let rest = Vec3::from_array(vertex.position);
        if sum > 0.0001 {
            let pos = vertex
                .joints
                .iter()
                .zip(weights)
                .fold(Vec3::ZERO, |acc, (&joint, w)| {
                    acc + Mat4::from_cols_array_2d(&palette.matrices[usize::from(joint).min(15)])
                        .transform_point3(rest)
                        * (w / sum)
                });
            vertex.position = pos.to_array();
        } else {
            vertex.position =
                Mat4::from_cols_array_2d(&palette.matrices[usize::from(vertex.joints[0]).min(15)])
                    .transform_point3(rest)
                    .to_array();
        }
    }
    out
}

fn validate_prop_clearance(
    scene: &StudioScene,
    assets: &StockingAssetSet,
    palette: &SkinPalette,
) -> Result<(), String> {
    use crate::conformal_clearance::BodySurface;
    let body = BodySurface::new(&posed_mesh(&assets.body_preview, palette));
    let garment = BodySurface::new(&posed_mesh(&assets.lod0, palette));
    let surfaces: Vec<_> = scene
        .parts
        .iter()
        .map(|part| BodySurface::new(&part.mesh))
        .collect();
    for (index, part) in scene.parts.iter().enumerate() {
        for tri in part.mesh.indices.as_chunks::<3>().0 {
            let points = tri.map(|i| Vec3::from_array(part.mesh.vertices[i as usize].position));
            if body.intersects_triangle(points) || garment.intersects_triangle(points) {
                return Err(format!(
                    "Sample prop {} does not clear the posed mannequin/stocking",
                    part.mesh.name
                ));
            }
            // A manufactured shoe can consist of attached upper, sole and heel,
            // and a stool has attached seat and legs. Disjoint groups cannot overlap.
            for (other, surface) in scene.parts[..index].iter().zip(&surfaces[..index]) {
                if part.group != other.group && surface.intersects_triangle(points) {
                    return Err(format!(
                        "Sample props {} and {} intersect",
                        part.mesh.name, other.mesh.name
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Build studio-only sample props from the actual selected mannequin's current CPU skin palette.
/// No simulated contact pressure and no changes to the garment, its exports, or the solver.
pub fn build_studio_props(
    recipe: &Recipe,
    assets: &StockingAssetSet,
    palette: &SkinPalette,
) -> Result<StudioScene, String> {
    let props = recipe.style.studio_props;
    if !props.is_enabled() {
        return Ok(StudioScene::default());
    }
    if BodySource::from_recipe(recipe)?.is_external() {
        return Err("Sample props currently support bundled CC0 mannequins only".into());
    }
    if recipe.pose.animate_walk || recipe.industrial.dynamics.is_some_and(|c| c.enabled) {
        return Err("Sample props require a static studio pose".into());
    }
    let pose = recipe.pose.preset;
    let seated = matches!(pose, PosePreset::Seated | PosePreset::SeatedCrossed);
    let standing = matches!(
        pose,
        PosePreset::APose | PosePreset::Relaxed | PosePreset::Contrapposto | PosePreset::HighHeel
    );
    if !seated && !standing {
        return Err("Sample props currently support standing or seated presets".into());
    }
    if props.shoes == StudioShoes::HighHeels && pose != PosePreset::HighHeel {
        return Err("Select the High-Heel pose for sample pumps".into());
    }
    if props.shoes == StudioShoes::Loafers && pose == PosePreset::HighHeel {
        return Err("Use the flat-foot standing or seated pose for sample loafers".into());
    }
    if props.support == StudioSupport::TallStool && !seated {
        return Err("Select a seated pose for the sample stool".into());
    }
    if props.support == StudioSupport::Podium && !standing {
        return Err("Select a standing pose for the sample podium".into());
    }
    let mut samples = posed_points(&assets.body_preview, palette);
    samples.extend(posed_points(&assets.lod0, palette));
    if samples.is_empty() {
        return Err("No posed mannequin samples".into());
    }
    let mut scene = StudioScene::default();
    if props.shoes != StudioShoes::None {
        add_shoe(&samples, palette, true, props.shoes, &mut scene)?;
        add_shoe(&samples, palette, false, props.shoes, &mut scene)?;
    }
    let floor_sets = support_floor_points(&samples, &scene);
    let min = floor_sets
        .iter()
        .flatten()
        .chain(samples.iter().map(|p| &p.pos))
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min);
    if !min.is_finite() {
        return Err("Cannot determine posed floor height".into());
    }
    scene.floor_y = min - 0.0005;
    scene.replaces_bare_feet = true;
    scene.ground_contacts = floor_sets
        .iter()
        .filter_map(|p| contact(p, scene.floor_y))
        .collect();
    let seat_top = match props.support {
        StudioSupport::None => None,
        StudioSupport::Podium => {
            let top = scene.floor_y;
            build_podium(&mut scene, &floor_sets, top)?;
            None
        }
        StudioSupport::TallStool => Some(build_stool(&samples, &mut scene)?),
    };
    if props.skirt {
        build_skirt(&samples, &mut scene, seat_top)?;
    }
    validate_prop_clearance(&scene, assets, palette)?;
    Ok(scene)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate_stocking_assets_for_body;
    use reachin_body::evaluate_pose;
    use reachin_core::{BuiltinMannequin, StudioProps};
    fn check(scene: &StudioScene) {
        assert!(scene.floor_y.is_finite() && !scene.parts.is_empty());
        assert!(!scene.ground_contacts.is_empty() && scene.ground_contacts.len() <= 16);
        for p in &scene.parts {
            assert!(!p.mesh.indices.is_empty());
            assert!(p.mesh.indices.len() % 3 == 0);
            for v in &p.mesh.vertices {
                let pos = Vec3::from_array(v.position);
                let n = Vec3::from_array(v.normal);
                assert!(pos.is_finite() && n.is_finite());
                assert!(
                    pos.y >= scene.floor_y - 0.0002,
                    "{} under floor",
                    p.mesh.name
                );
                assert!((n.length() - 1.).abs() < 1e-4);
            }
            assert!(
                p.mesh
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < p.mesh.vertices.len())
            );
            for tri in p.mesh.indices.chunks_exact(3) {
                let q = |i| Vec3::from_array(p.mesh.vertices[i as usize].position);
                assert!(
                    (q(tri[1]) - q(tri[0]))
                        .cross(q(tri[2]) - q(tri[0]))
                        .length_squared()
                        > 1e-16
                );
            }
            if p.mesh.name.ends_with("_Upper") {
                let mut edges = std::collections::HashMap::new();
                for tri in p.mesh.indices.chunks_exact(3) {
                    for i in 0..3 {
                        let a = tri[i];
                        let b = tri[(i + 1) % 3];
                        *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                    }
                }
                assert!(
                    edges.values().any(|&n| n == 1),
                    "shoe mouth must remain open"
                );
                assert!(edges.values().all(|&n| n <= 2), "shoe nonmanifold edge");
            }
        }
        for a in &scene.ground_contacts {
            assert!(a.center.iter().all(|v| v.is_finite()));
            assert!(a.radius.iter().all(|v| v.is_finite() && *v > 0.));
        }
    }
    #[test]
    fn sample_props_fit_real_supported_cc0_variants() {
        for mannequin in [
            BuiltinMannequin::Cc0FemaleStandard,
            BuiltinMannequin::Cc0FemaleGeneric,
            BuiltinMannequin::Cc0FemaleAthletic,
        ] {
            let mut r = Recipe::default();
            r.pose.mannequin = mannequin;
            r.silhouette.s_end = r.default_s_end_for_cut(r.silhouette.cut_type);
            let b = BodySource::from_recipe(&r).unwrap().load().unwrap();
            let assets = generate_stocking_assets_for_body(&r, b.as_ref());
            let original = assets
                .lod0
                .vertices
                .iter()
                .map(|v| v.position)
                .collect::<Vec<_>>();
            r.pose.preset = PosePreset::HighHeel;
            let p = evaluate_pose(b.skeleton(), &r.pose, 0.);
            let off = build_studio_props(&r, &assets, &p).unwrap();
            assert!(off.parts.is_empty() && off.floor_y == LEGACY_FLOOR);
            r.style.studio_props = StudioProps {
                shoes: StudioShoes::HighHeels,
                skirt: true,
                support: StudioSupport::Podium,
            };
            let stand = build_studio_props(&r, &assets, &p).unwrap();
            check(&stand);
            assert!(stand.has_podium);
            r.pose.preset = PosePreset::SeatedCrossed;
            let p = evaluate_pose(b.skeleton(), &r.pose, 0.);
            assert!(build_studio_props(&r, &assets, &p).is_err());
            r.style.studio_props = StudioProps {
                shoes: StudioShoes::Loafers,
                skirt: true,
                support: StudioSupport::TallStool,
            };
            let seated = build_studio_props(&r, &assets, &p).unwrap();
            check(&seated);
            assert!(!seated.has_podium);
            assert_eq!(
                original,
                assets
                    .lod0
                    .vertices
                    .iter()
                    .map(|v| v.position)
                    .collect::<Vec<_>>()
            );
            r.pose.animate_walk = true;
            assert!(build_studio_props(&r, &assets, &p).is_err());
        }
    }
}
