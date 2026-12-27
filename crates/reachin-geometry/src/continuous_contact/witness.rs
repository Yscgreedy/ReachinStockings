use super::{DVec3, EPS, Tri};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feature {
    VertexTriangle { vertex_on_a: bool, vertex: usize },
    EdgeEdge { edge_a: usize, edge_b: usize },
}

/// Closest boundary features for disjoint faces. A penetrating configuration
/// may have no meaningful normal, even when boundary features have a gap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Witness {
    pub feature: Feature,
    pub weights_a: [f64; 3],
    pub weights_b: [f64; 3],
    pub distance_m: f64,
    /// Unit direction A to B, only when verified by a separating projection.
    pub normal: Option<DVec3>,
}

fn edge(i: usize, t: f64) -> [f64; 3] {
    let mut w = [0.; 3];
    w[i] = 1. - t;
    w[(i + 1) % 3] = t;
    w
}

fn point(t: Tri, w: [f64; 3]) -> DVec3 {
    t[0] * w[0] + t[1] * w[1] + t[2] * w[2]
}

fn nearest(p: DVec3, t: Tri) -> [f64; 3] {
    let [a, b, c] = t;
    let n = (b - a).cross(c - a);
    let v = (p - a).cross(c - a).dot(n) / n.length_squared();
    let w = (b - a).cross(p - a).dot(n) / n.length_squared();
    if v >= 0. && w >= 0. && v + w <= 1. {
        return [1. - (v + w), v, w];
    }
    (0..3)
        .map(|i| {
            let d = t[(i + 1) % 3] - t[i];
            edge(i, ((p - t[i]).dot(d) / d.length_squared()).clamp(0., 1.))
        })
        .min_by(|x, y| {
            point(t, *x)
                .distance_squared(p)
                .total_cmp(&point(t, *y).distance_squared(p))
        })
        .unwrap()
}

pub(super) fn closest(a: Tri, b: Tri) -> Witness {
    let mut best = None;
    let mut consider = |feature, weights_a, weights_b| {
        let delta = point(b, weights_b) - point(a, weights_a);
        let distance_m = delta.length();
        if best
            .as_ref()
            .is_none_or(|w: &Witness| distance_m < w.distance_m)
        {
            best = Some(Witness {
                feature,
                weights_a,
                weights_b,
                distance_m,
                normal: delta.try_normalize(),
            });
        }
    };
    for i in 0..3 {
        consider(
            Feature::VertexTriangle {
                vertex_on_a: true,
                vertex: i,
            },
            edge(i, 0.),
            nearest(a[i], b),
        );
        consider(
            Feature::VertexTriangle {
                vertex_on_a: false,
                vertex: i,
            },
            nearest(b[i], a),
            edge(i, 0.),
        );
        // Clamped and parallel edge minima are covered by the VT edge regions.
        for j in 0..3 {
            let u = a[(i + 1) % 3] - a[i];
            let v = b[(j + 1) % 3] - b[j];
            let n = u.cross(v);
            let r = b[j] - a[i];
            let s = r.cross(v).dot(n) / n.length_squared();
            let t = r.cross(u).dot(n) / n.length_squared();
            if (0. ..=1.).contains(&s) && (0. ..=1.).contains(&t) {
                consider(
                    Feature::EdgeEdge {
                        edge_a: i,
                        edge_b: j,
                    },
                    edge(i, s),
                    edge(j, t),
                );
            }
        }
    }
    let mut w = best.unwrap();
    w.normal = w
        .normal
        .filter(|&n| a.iter().all(|p| b.iter().all(|q| (*q - *p).dot(n) > EPS)));
    w
}
