//! Pure geometry, topology, and contact-response helpers for `LocalDynamicSolver`.

use std::collections::HashMap;

use glam::{DVec3, Mat3, Vec2, Vec3};
use reachin_body::BodySource;
use reachin_core::{
    Recipe,
    dynamics::DynamicRegion,
    tension::{Profile, Tension},
};

use crate::GeneratedMesh;

/// Spatial hash cell size for moving body collider triangles (metres).
pub(super) const HASH_CELL_M: f32 = 0.02;

#[derive(Clone)]
pub(super) struct Node {
    pub(super) rest_pos: Vec3,
    pub(super) rest_normal: Vec3,
    pub(super) joints: [u16; 4],
    pub(super) weights: [f32; 4],
    pub(super) s_param: f32,
    pub(super) theta: f32,
    pub(super) is_left: bool,
    pub(super) inv_mass: f32,
    pub(super) pos: Vec3,
    pub(super) prev_pos: Vec3,
    pub(super) vel: Vec3,
    /// Kinematic LBS-skinned reference position for the current substep.
    pub(super) kin_pos: Vec3,
    pub(super) predicted: Vec3,
    /// Initial skin anchor in the collider's barycentric frame (for slip tracking).
    pub(super) ref_tri: Option<(usize, Vec3)>,
    pub(super) initial_tangent: Vec2,
    /// Current closest skin position on the collider.
    pub(super) skin_pos: Vec3,
    /// Normal lift (metres) above `skin_pos + SKIN_OFFSET_M * n_skin`.
    pub(super) gap: f32,
    /// Penetration depth (metres, >= 0) measured after projection.
    pub(super) penetration: f32,
    /// Slip distance (metres) relative to the initial skin material anchor.
    pub(super) slip: f32,
    pub(super) free: bool,
}

#[derive(Clone)]
pub(super) struct StretchEdge {
    pub(super) a: usize,
    pub(super) b: usize,
    pub(super) rest_len: f32,
    pub(super) worn_len: f32,
    pub(super) preload: f32,
    pub(super) weights: Vec2,
    pub(super) width: f32,
    pub(super) history: Option<[Tension; 2]>,
}

impl StretchEdge {
    // Rank-one edge strain projected onto the two material axes.
    pub(super) fn strains(&self, len: f32) -> [f32; 2] {
        (self.weights * (len / self.rest_len - 1.).clamp(0., 2.)).to_array()
    }

    pub(super) fn reset(&mut self, profile: Option<&Profile>, history: bool) {
        self.history = profile.map(|p| {
            let mut axes = std::array::from_fn(|j| {
                let axis = [&p.hoop, &p.axial][j];
                Tension::new(&axis.springs, axis.gauge_mm * f64::from(p.previous_peak[j]))
                    .expect("validated tension profile")
            });
            Self::advance(&mut axes, p, self.strains(self.worn_len));
            axes
        });
        // The worn geometry already balances its static preload. Only drive
        // increments above that equilibrium during motion.
        self.preload = self.force(profile, self.worn_len, history);
    }

    pub(super) fn advance(axes: &mut [Tension; 2], p: &Profile, e: [f32; 2]) {
        for (j, axis) in [&p.hoop, &p.axial].iter().enumerate() {
            axes[j].advance(axis.gauge_mm * (1. + f64::from(e[j])));
        }
    }

    pub(super) fn force(&self, profile: Option<&Profile>, len: f32, history: bool) -> f32 {
        let e = self.strains(len);
        let (Some(p), Some(axes)) = (profile, &self.history) else {
            return self.width
                * self.weights.dot(Vec2::new(55., 42.))
                * (len / self.rest_len - 1.).max(0.);
        };
        // Same tensile cross term and plane stress contribution as Table::stress.
        let modulus = 2. * p.shear_n_m / (1. - p.poisson);
        let loads = std::array::from_fn(|j| {
            let axis = [&p.hoop, &p.axial][j];
            let height = axis.gauge_mm * (1. + f64::from(e[j]));
            let force = axes[j].trial_force(height, history);
            (1000. * force / axis.width_mm) as f32 * p.stiffness_scale[j]
                + p.coupling_n_m * e[0] * e[1] * e[1 - j]
                + modulus * (e[j] + p.poisson * e[1 - j])
        });
        self.width * self.weights.dot(Vec2::from_array(loads))
    }
}

#[derive(Clone)]
pub(super) struct BendEdge {
    pub(super) c: usize,
    pub(super) d: usize,
    pub(super) rest_len: f32,
}

#[derive(Clone)]
pub(super) struct MarkerDef {
    pub(super) name: &'static str,
    pub(super) node: usize,
}

#[derive(Clone)]
pub(super) struct BodyVertex {
    pub(super) rest_pos: Vec3,
    pub(super) joints: [u16; 4],
    pub(super) weights: [f32; 4],
    pub(super) prev_pos: Vec3,
    pub(super) curr_pos: Vec3,
    pub(super) normal: Vec3,
}

#[derive(Clone, Copy)]
pub(super) struct BodyTri {
    pub(super) v: [usize; 3],
}

#[derive(Clone, Copy)]
pub(super) struct ClosestHit {
    pub(super) tri: usize,
    pub(super) bary: Vec3,
    pub(super) point: Vec3,
    pub(super) normal: Vec3,
    pub(super) dist_sq: f32,
}

pub(super) fn closest_point_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, Vec3) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, Vec3::new(1.0, 0.0, 0.0));
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, Vec3::new(0.0, 1.0, 0.0));
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, Vec3::new(1.0 - v, v, 0.0));
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, Vec3::new(0.0, 0.0, 1.0));
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, Vec3::new(1.0 - w, 0.0, w));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, Vec3::new(0.0, 1.0 - w, w));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    (a + ab * v + ac * w, Vec3::new(u, v, w))
}

#[inline]
pub(super) fn cell_coord(p: Vec3) -> [i32; 3] {
    [
        (p.x / HASH_CELL_M).floor() as i32,
        (p.y / HASH_CELL_M).floor() as i32,
        (p.z / HASH_CELL_M).floor() as i32,
    ]
}

#[derive(Clone, Default)]
pub(super) struct Neighborhood {
    pub(super) stretch: Vec<(usize, usize)>,
    pub(super) bend: Vec<(f32, usize)>,
}

pub(super) fn outer(u: Vec3) -> Mat3 {
    Mat3::from_cols(u * u.x, u * u.y, u * u.z)
}

// Frictionless and sticking steps satisfy the same normal gap. Interpolate
// their reactions to the dynamic Coulomb cone, including normal/tangent coupling.
pub(super) fn contact_step(
    h: Mat3,
    inv: Mat3,
    free: Vec3,
    stick: Vec3,
    normal: Vec3,
    mu: f32,
) -> Vec3 {
    let reaction = h * (stick - free);
    let load = reaction.dot(normal);
    let shear = (reaction - load * normal).length();
    if shear <= mu * load {
        return stick;
    }
    let response = inv * normal;
    let pressure = (stick - free).dot(normal) / normal.dot(response);
    let slide = free + response * pressure;
    if mu == 0. {
        return slide;
    }
    let kinetic = 0.85 * mu;
    let fraction = kinetic * pressure / (shear + kinetic * (pressure - load));
    slide.lerp(stick, fraction.clamp(0., 1.))
}

pub(super) fn supports_primitive_contacts(recipe: &Recipe, body: &GeneratedMesh) -> bool {
    matches!(BodySource::from_recipe(recipe), Ok(BodySource::Bundled(_)))
        && is_closed_outward_body(body)
}

pub(super) fn is_closed_outward_body(body: &GeneratedMesh) -> bool {
    let (faces, remainder) = body.indices.as_chunks::<3>();
    if faces.is_empty() || !remainder.is_empty() {
        return false;
    }
    let Some(origin) = body
        .vertices
        .first()
        .map(|v| DVec3::from_array(v.position.map(f64::from)))
    else {
        return false;
    };
    let mut volume6 = 0_f64;
    let mut edges = HashMap::<(u32, u32), (usize, bool, Option<usize>)>::new();
    for (face, &[a, b, c]) in faces.iter().enumerate() {
        let [Some(p), Some(q), Some(r)] = [a, b, c].map(|i| {
            body.vertices
                .get(i as usize)
                .map(|v| DVec3::from_array(v.position.map(f64::from)) - origin)
        }) else {
            return false;
        };
        if !p.is_finite()
            || !q.is_finite()
            || !r.is_finite()
            || (q - p).cross(r - p).length_squared() == 0.
        {
            return false;
        }
        volume6 += p.dot(q.cross(r));
        for (i, j) in [(a, b), (b, c), (c, a)] {
            let forward = i < j;
            let first = edges
                .entry((i.min(j), i.max(j)))
                .or_insert((face, forward, None));
            if first.0 == face {
                continue;
            }
            if first.1 == forward || first.2.replace(face).is_some() {
                return false;
            }
        }
    }
    if !volume6.is_finite() || volume6 <= 0. {
        return false;
    }
    let mut adjacent = vec![Vec::with_capacity(3); faces.len()];
    for (a, _, b) in edges.into_values() {
        let Some(b) = b else { return false };
        adjacent[a].push(b);
        adjacent[b].push(a);
    }
    let mut visited = vec![false; faces.len()];
    let mut stack = vec![0];
    visited[0] = true;
    let mut count = 0;
    while let Some(face) = stack.pop() {
        count += 1;
        for &neighbor in &adjacent[face] {
            if !visited[neighbor] {
                visited[neighbor] = true;
                stack.push(neighbor);
            }
        }
    }
    count == faces.len()
}

// Clip the garment face to the body triangle's infinite prism, retaining
// garment barycentric coordinates. Its deepest point supplies a unilateral
// primitive contact only when the clipped polygon crosses the body plane.
pub(super) fn face_contact_witness(garment: [Vec3; 3], skin: [Vec3; 3]) -> Option<(f32, Vec3, Vec3)> {
    let garment = garment.map(|p| p.as_dvec3());
    let skin = skin.map(|p| p.as_dvec3());
    let [a, b, c] = skin;
    let normal = (b - a).cross(c - a).try_normalize()?;
    let gaps = DVec3::from_array(garment.map(|p| (p - a).dot(normal)));
    if gaps.min_element() >= 0. || gaps.max_element() < 0. {
        return None;
    }
    let mut polygon = vec![DVec3::X, DVec3::Y, DVec3::Z];
    let mut scratch = Vec::with_capacity(6);
    for (p, q) in [(a, b), (b, c), (c, a)] {
        let side = normal.cross(q - p);
        let signs = DVec3::from_array(garment.map(|g| (g - p).dot(side)));
        let mut previous = *polygon.last()?;
        let mut prev_signed = signs.dot(previous);
        scratch.clear();
        for &current in &polygon {
            let signed = signs.dot(current);
            if (prev_signed >= 0.) != (signed >= 0.) {
                scratch.push(previous.lerp(current, prev_signed / (prev_signed - signed)));
            }
            if signed >= 0. {
                scratch.push(current);
            }
            previous = current;
            prev_signed = signed;
        }
        std::mem::swap(&mut polygon, &mut scratch);
    }
    let worst = *polygon
        .iter()
        .min_by(|x, y| x.dot(gaps).total_cmp(&y.dot(gaps)))?;
    let gap = worst.dot(gaps);
    // Numerical contact tolerance only; do not add any garment thickness.
    if gap >= -1e-7 || polygon.iter().all(|p| p.dot(gaps) < -1e-7) {
        return None;
    }
    Some((-gap as f32, normal.as_vec3(), worst.as_vec3()))
}

pub(super) fn select_markers(nodes: &[Node], region: DynamicRegion) -> Vec<MarkerDef> {
    let specs: &[(&'static str, f32, f32)] = match region {
        DynamicRegion::Knee => &[
            ("patella_front", 0.505, 0.0),
            ("popliteal_back", 0.505, std::f32::consts::PI),
            ("medial_knee", 0.505, std::f32::consts::FRAC_PI_2),
            ("lateral_knee", 0.505, -std::f32::consts::FRAC_PI_2),
            ("upper_patella", 0.585, 0.0),
            ("lower_patella", 0.425, 0.0),
        ],
        DynamicRegion::Ankle => &[
            ("instep_front", 0.20, 0.0),
            ("achilles_back", 0.21, std::f32::consts::PI),
            ("medial_malleolus", 0.215, std::f32::consts::FRAC_PI_2),
            ("lateral_malleolus", 0.21, -std::f32::consts::FRAC_PI_2),
        ],
    };

    specs
        .iter()
        .filter_map(|&(name, target_s, target_theta)| {
            let best = nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| n.free && n.is_left)
                .min_by(|(_, a), (_, b)| {
                    let da = (a.s_param - target_s).powi(2)
                        + (1.0 - (a.theta - target_theta).cos()) * 0.04;
                    let db = (b.s_param - target_s).powi(2)
                        + (1.0 - (b.theta - target_theta).cos()) * 0.04;
                    da.total_cmp(&db)
                })?;
            Some(MarkerDef { name, node: best.0 })
        })
        .collect()
}
