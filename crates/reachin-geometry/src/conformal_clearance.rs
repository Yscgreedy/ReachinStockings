use glam::{DVec3, Vec3};
use reachin_body::{BodyProfile, evaluate_pose};
use reachin_core::{PoseParams, PosePreset};

use crate::skin_palette::{palette_mat4s, skin_point};

use crate::GeneratedMesh;

const CLEARANCE_EPSILON_M: f64 = 1e-7;

#[derive(Clone, Copy)]
struct Bounds {
    min: DVec3,
    max: DVec3,
}

impl Bounds {
    fn of(points: &[DVec3]) -> Self {
        let mut bounds = Self {
            min: points[0],
            max: points[0],
        };
        for &point in &points[1..] {
            bounds.min = bounds.min.min(point);
            bounds.max = bounds.max.max(point);
        }
        bounds
    }

    fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    fn overlaps(self, other: Self) -> bool {
        let epsilon = DVec3::splat(CLEARANCE_EPSILON_M);
        (self.min.cmple(other.max + epsilon) & other.min.cmple(self.max + epsilon)).all()
    }
}

struct Triangle {
    ordinal: usize,
    indices: [u32; 3],
    points: [DVec3; 3],
    bounds: Bounds,
}

enum Node<T = Triangle> {
    Leaf(Bounds, Box<[T]>),
    Branch(Bounds, Box<Node<T>>, Box<Node<T>>),
}

impl<T> Node<T> {
    fn build_by(mut triangles: Vec<T>, bounds_of: fn(&T) -> Bounds) -> Self {
        let bounds = triangles
            .iter()
            .map(bounds_of)
            .reduce(Bounds::union)
            .unwrap();
        if triangles.len() <= 8 {
            return Self::Leaf(bounds, triangles.into_boxed_slice());
        }
        let span = bounds.max - bounds.min;
        let axis = (0..3).max_by(|&a, &b| span[a].total_cmp(&span[b])).unwrap();
        triangles.sort_unstable_by(|a, b| {
            let (a, b) = (bounds_of(a), bounds_of(b));
            (a.min[axis] + a.max[axis]).total_cmp(&(b.min[axis] + b.max[axis]))
        });
        let right = triangles.split_off(triangles.len() / 2);
        Self::Branch(
            bounds,
            Box::new(Self::build_by(triangles, bounds_of)),
            Box::new(Self::build_by(right, bounds_of)),
        )
    }
}

impl Node {
    fn build(triangles: Vec<Triangle>) -> Self {
        Self::build_by(triangles, |t| t.bounds)
    }

    fn overlaps(&self, sweep: &[DVec3; 4], bounds: Bounds) -> bool {
        match self {
            Self::Leaf(node, triangles) => {
                bounds.overlaps(*node)
                    && triangles.iter().any(|triangle| {
                        bounds.overlaps(triangle.bounds)
                            && intersects(sweep, &triangle.points)
                    })
            }
            Self::Branch(node, left, right) => {
                bounds.overlaps(*node)
                    && (left.overlaps(sweep, bounds) || right.overlaps(sweep, bounds))
            }
        }
    }
}

/// Reuse the static tree with caller-supplied swept and padded leaf bounds.
/// Ordinals index the input, independently of the BVH partition order.
pub(crate) fn swept_pairs(boxes: &[(DVec3, DVec3)]) -> Vec<(usize, usize)> {
    fn visit(node: &Node<(usize, Bounds)>, i: usize, query: Bounds, pairs: &mut Vec<(usize, usize)>) {
        match node {
            Node::Leaf(b, triangles) if query.overlaps(*b) => {
                for &(j, b) in triangles {
                    if i < j && query.overlaps(b) {
                        pairs.push((i, j));
                    }
                }
            }
            Node::Branch(b, left, right) if query.overlaps(*b) => {
                visit(left, i, query, pairs);
                visit(right, i, query, pairs);
            }
            _ => {}
        }
    }
    let mut pairs = Vec::new();
    if !boxes.is_empty() {
        let entries = boxes.iter().enumerate()
            .map(|(i, &(min, max))| (i, Bounds { min, max }))
            .collect();
        let tree = Node::build_by(entries, |entry| entry.1);
        for (i, &(min, max)) in boxes.iter().enumerate() {
            visit(&tree, i, Bounds { min, max }, &mut pairs);
        }
        pairs.sort_unstable();
    }
    pairs
}

pub(crate) struct BodySurface(Option<Node>);

impl BodySurface {
    pub(crate) fn new(body: &GeneratedMesh) -> Self {
        let triangles: Vec<_> = body
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .map(|(ordinal, triangle)| {
                let points = triangle.map(|index| {
                    DVec3::from(body.vertices[index as usize].position.map(f64::from))
                });
                Triangle {
                    ordinal,
                    indices: *triangle,
                    bounds: Bounds::of(&points),
                    points,
                }
            })
            .collect();
        Self((!triangles.is_empty()).then(|| Node::build(triangles)))
    }

    pub(crate) fn from_indexed(points: &[DVec3], faces: &[[u32; 3]]) -> Self {
        let triangles: Vec<_> = faces.iter().enumerate().map(|(ordinal, &indices)| {
            let points = indices.map(|id| points[id as usize]);
            Triangle { ordinal, indices, points, bounds: Bounds::of(&points) }
        }).collect();
        Self((!triangles.is_empty()).then(|| Node::build(triangles)))
    }

    /// Test the triangle itself, including contact at its edges or corners.
    pub(crate) fn intersects_triangle(&self, triangle: [glam::Vec3; 3]) -> bool {
        let [a, b, c] = triangle.map(|point| point.as_dvec3());
        let points = [a, b, c, c];
        self.0
            .as_ref()
            .is_some_and(|root| root.overlaps(&points, Bounds::of(&points)))
    }

    /// A moved triangle sweeps the convex hull of its three old corners plus
    /// the retained vertex. Reject touching as well as crossing the body.
    pub(crate) fn blocks_collapse(
        &self,
        triangle: [glam::Vec3; 3],
        retained: glam::Vec3,
    ) -> bool {
        let [a, b, c] = triangle.map(|point| point.as_dvec3());
        let sweep = [a, b, c, retained.as_dvec3()];
        self.0
            .as_ref()
            .is_none_or(|root| root.overlaps(&sweep, Bounds::of(&sweep)))
    }
}

/// Reject simplifications which are clear in bind pose but cross skin after
/// the same skeletal deformation is applied to the garment and mannequin.
pub(crate) struct PosedClearance {
    body: BodySurface,
    garment_positions: Vec<Vec3>,
}

impl PosedClearance {
    /// A fixed pose envelope keeps LOD topology independent of the currently
    /// displayed pose and of the matching squish morph endpoints. These are
    /// representative checks, not a collision guarantee for arbitrary motion.
    pub(crate) fn envelope(
        body_profile: &dyn BodyProfile,
        body: &GeneratedMesh,
        garment: &GeneratedMesh,
    ) -> [Self; 4] {
        [
            PosePreset::Seated,
            PosePreset::Squat,
            PosePreset::HighHeel,
            PosePreset::WalkStride,
        ]
        .map(|preset| {
            let pose = PoseParams {
                preset,
                ..Default::default()
            };
            let palette = palette_mat4s(&evaluate_pose(body_profile.skeleton(), &pose, 0.0));
            let skin = |v: &crate::GarmentVertex| {
                skin_point(Vec3::from_array(v.position), &v.joints, &v.weights, &palette)
            };
            let mut posed_body = body.clone();
            for v in &mut posed_body.vertices {
                v.position = skin(v).to_array();
            }
            Self {
                body: BodySurface::new(&posed_body),
                garment_positions: garment.vertices.iter().map(skin).collect(),
            }
        })
    }

    pub(crate) fn blocks_collapse(&self, triangle: [u32; 3], retained: u32) -> bool {
        let triangle = triangle.map(|i| self.garment_positions[i as usize]);
        self.body
            .blocks_collapse(triangle, self.garment_positions[retained as usize])
    }
}

fn intersects(sweep: &[DVec3; 4], triangle: &[DVec3; 3]) -> bool {
    within_margin(sweep, triangle, CLEARANCE_EPSILON_M)
}

pub(crate) fn within_margin(sweep: &[DVec3; 4], triangle: &[DVec3; 3], margin: f64) -> bool {
    let separated = |axis: DVec3| {
        let length = axis.length();
        if length <= 1e-30 {
            return false;
        }
        let project = |points: &[DVec3]| {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for &point in points {
                let distance = (point - sweep[0]).dot(axis);
                min = min.min(distance);
                max = max.max(distance);
            }
            (min, max)
        };
        let (a_min, a_max) = project(sweep);
        let (b_min, b_max) = project(triangle);
        let epsilon = length * margin;
        a_max + epsilon < b_min || b_max + epsilon < a_min
    };
    let [a, b, c, d] = *sweep;
    let [u, v, w] = *triangle;
    let swept_edges = [b - a, c - a, d - a, c - b, d - b, d - c];
    let triangle_edges = [v - u, w - v, u - w];
    let swept_faces = [
        (b - a).cross(c - a),
        (b - a).cross(d - a),
        (c - a).cross(d - a),
        (c - b).cross(d - b),
    ];
    let triangle_normal = (v - u).cross(w - u);

    if separated(triangle_normal) || swept_faces.into_iter().any(separated) {
        return false;
    }
    if swept_edges
        .into_iter()
        .any(|edge| triangle_edges.into_iter().any(|other| separated(edge.cross(other))))
    {
        return false;
    }

    // A planar sweep can be disjoint from a coplanar body triangle even when
    // face normals and edge crosses are all parallel to their shared plane.
    !swept_faces.into_iter().any(|normal| {
        swept_edges
            .into_iter()
            .any(|edge| separated(normal.cross(edge)))
    }) && !triangle_edges
        .into_iter()
        .any(|edge| separated(triangle_normal.cross(edge)))
}

mod proximity;
mod synchronous;
pub(crate) use synchronous::{keeps_orientation, motion_may_hit};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_surface_contacts_include_hidden_face_interior_crossings() {
        use crate::GarmentVertex;
        use glam::Vec3;

        let v = |position: [f32; 3]| GarmentVertex {
            position,
            normal: [0., 0., 1.],
            tangent: [1., 0., 0., 1.],
            uv: [0.; 2],
            stretch: 1.,
            joints: [0; 4],
            weights: [1., 0., 0., 0.],
            s_param: 0.,
        };
        let body = GeneratedMesh {
            name: "body".into(),
            vertices: vec![v([-0.1, 0.3, -0.1]), v([0.1, 0.3, -0.1]), v([0., 0.3, 0.1])],
            quads: vec![],
            indices: vec![0, 1, 2],
            squish_morph_deltas: vec![],
        };
        let surface = BodySurface::new(&body);
        let garment = [Vec3::new(-1., 0., 0.), Vec3::new(1., 0., 0.), Vec3::Y];
        assert!(surface.intersects_triangle(garment));
        assert!(!surface.intersects_triangle(garment.map(|p| p + Vec3::Z)));
        for corner in garment {
            assert!(!surface.intersects_triangle([corner; 3]));
        }
    }

    #[test]
    fn sweep_rejects_hidden_intersection_clear_at_both_ends() {
        let a = DVec3::new(-1., 0., 0.);
        let b = DVec3::new(1., 0., 0.);
        let c = DVec3::new(0., 1., 1.);
        let d = DVec3::new(0., 1., -1.);
        let skin = [
            DVec3::new(-0.1, 0.4, 0.),
            DVec3::new(0.1, 0.4, 0.),
            DVec3::new(0., 0.6, 0.),
        ];
        assert!(!intersects(&[a, b, c, c], &skin));
        assert!(!intersects(&[a, b, d, d], &skin));
        assert!(intersects(&[a, b, c, d], &skin));
    }

    #[test]
    fn sweep_handles_coplanar_separation_and_touching() {
        let sweep = [DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::Y];
        let separated = [
            DVec3::new(0.8, 0.8, 0.),
            DVec3::new(1., 0.8, 0.),
            DVec3::new(0.8, 1., 0.),
        ];
        let touching = [DVec3::X, 2. * DVec3::X, DVec3::X + DVec3::Y];
        assert!(!intersects(&sweep, &separated));
        assert!(intersects(&sweep, &touching));
    }
}
