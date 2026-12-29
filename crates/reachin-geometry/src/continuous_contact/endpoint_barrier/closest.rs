//! Exhaust all vertex/triangle regions and edge/edge interior minima.
//! The final all-nine projection is an independent convex separation/KKT
//! certificate. Merely obtaining a feasible barycentric pair is not enough.
use super::{DVec3, EPS, EndpointWitness, Face, Tri, support, weighted_point};

const NEAR_PARALLEL_SIN2: f64 = 1e-12;
const TIE_DISTANCE_M: f64 = EPS;
const SAME_WEIGHT: f64 = 1e-8;

#[derive(Clone, Copy)]
struct Candidate {
    a: [f64; 3],
    b: [f64; 3],
    distance: f64,
    ill_conditioned: bool,
}

fn vertex(i: usize) -> [f64; 3] {
    let mut w = [0.; 3];
    w[i] = 1.;
    w
}
fn edge(i: usize, t: f64) -> [f64; 3] {
    let mut w = [0.; 3];
    w[i] = 1. - t;
    w[(i + 1) % 3] = t;
    w
}

fn add(
    out: &mut Vec<Candidate>,
    a: Tri,
    b: Tri,
    wa: [f64; 3],
    wb: [f64; 3],
    ill_conditioned: bool,
) {
    // No extrapolated weights. Exact zeros and endpoints are preserved.
    if [wa, wb].iter().all(|w| {
        w.iter().all(|x| (0. ..=1.).contains(x))
            && (w.iter().sum::<f64>() - 1.).abs() <= 8. * f64::EPSILON
    }) {
        let distance = weighted_point(a, wa).distance(weighted_point(b, wb));
        if distance.is_finite() {
            out.push(Candidate {
                a: wa,
                b: wb,
                distance,
                ill_conditioned,
            });
        }
    }
}

fn vertex_triangle(out: &mut Vec<Candidate>, a: Tri, b: Tri, vertex_on_a: bool, i: usize) {
    let (p, t) = if vertex_on_a { (a[i], b) } else { (b[i], a) };
    let mut consider = |w| {
        let v = vertex(i);
        let (wa, wb) = if vertex_on_a { (v, w) } else { (w, v) };
        add(out, a, b, wa, wb, false);
    };
    // Interior projection with a scale-normalized 2D system. The triangle
    // regularity gate already requires a nontrivial altitude; use cross
    // products rather than subtract nearly equal squared dot products.
    let [x, y, z] = t;
    let u = y - x;
    let v = z - x;
    let scale = u.length().max(v.length());
    let u = u / scale;
    let v = v / scale;
    let r = (p - x) / scale;
    let n = u.cross(v);
    let n2 = n.length_squared();
    let s = r.cross(v).dot(n) / n2;
    let t_weight = u.cross(r).dot(n) / n2;
    if s >= 0. && t_weight >= 0. && s + t_weight <= 1. {
        consider([1. - (s + t_weight), s, t_weight]);
    }
    // Every boundary region, including clamped point/edge endpoints. Do
    // not choose just the first nearest edge; retain possible distinct ties.
    for k in 0..3 {
        let d = t[(k + 1) % 3] - t[k];
        let l = d.length();
        let s = ((p - t[k]).dot(d / l) / l).clamp(0., 1.);
        consider(edge(k, s));
    }
}

fn interval_gap(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0].min(a[1]) - b[0].max(b[1]))
        .max(b[0].min(b[1]) - a[0].max(a[1]))
        .max(0.)
}

// Interior/interior optimum requires overlap along both edge directions.
// For an ill-conditioned pair that cannot be excluded this way, compute
// conservative lower bounds using each infinite supporting line and AABB.
// Never treat an unstable solved parameter as proof that an edge is external.
fn near_parallel_lower(a: [DVec3; 2], b: [DVec3; 2], u: DVec3, v: DVec3) -> Option<f64> {
    let origin = a[0];
    if [u, v].into_iter().any(|n| {
        interval_gap(
            a.map(|p| (p - origin).dot(n)),
            b.map(|p| (p - origin).dot(n)),
        ) > EPS
    }) {
        return None;
    }
    let line_lower = |base: DVec3, n: DVec3, s: [DVec3; 2]| {
        let w = s.map(|p| {
            let d = p - base;
            d - n * d.dot(n)
        });
        let dir = w[1] - w[0];
        let h = dir.length();
        if h == 0. {
            w[0].length()
        } else {
            let t = (-w[0].dot(dir / h) / h).clamp(0., 1.);
            (w[0] + dir * t).length()
        }
    };
    let box_lower = (0..3)
        .map(|axis| interval_gap(a.map(|p| p[axis]), b.map(|p| p[axis])).powi(2))
        .sum::<f64>()
        .sqrt();
    Some(
        box_lower
            .max(line_lower(a[0], u, b))
            .max(line_lower(b[0], v, a))
            - EPS,
    )
}

fn edge_edge(
    out: &mut Vec<Candidate>,
    uncertain: &mut Vec<f64>,
    a: Tri,
    b: Tri,
    i: usize,
    j: usize,
) {
    let da = a[(i + 1) % 3] - a[i];
    let db = b[(j + 1) % 3] - b[j];
    let (la, lb) = (da.length(), db.length());
    let u = da / la;
    let v = db / lb;
    let n = u.cross(v);
    let sin2 = n.length_squared();
    // Exactly parallel segments attain a minimum at at least one segment
    // endpoint; their continuum, when projected intervals overlap, is
    // represented by multiple distinct point-edge candidates above.
    if sin2 <= NEAR_PARALLEL_SIN2 {
        if let Some(lower) =
            near_parallel_lower([a[i], a[(i + 1) % 3]], [b[j], b[(j + 1) % 3]], u, v)
        {
            uncertain.push(lower);
        }
    }
    if sin2 == 0. {
        return;
    }
    let r = b[j] - a[i];
    let s = r.cross(v).dot(n) / (sin2 * la);
    let t = r.cross(u).dot(n) / (sin2 * lb);
    if (0. ..=1.).contains(&s) && (0. ..=1.).contains(&t) {
        add(
            out,
            a,
            b,
            edge(i, s),
            edge(j, t),
            sin2 <= NEAR_PARALLEL_SIN2,
        );
    }
}

fn equivalent(a: Candidate, b: Candidate, ta: Tri, tb: Tri) -> bool {
    weighted_point(ta, a.a).distance(weighted_point(ta, b.a)) <= EPS
        && weighted_point(tb, a.b).distance(weighted_point(tb, b.b)) <= EPS
        && a.a
            .into_iter()
            .chain(a.b)
            .zip(b.a.into_iter().chain(b.b))
            .all(|(a, b)| (a - b).abs() <= SAME_WEIGHT)
}

pub(super) fn closest(a: &Face, b: &Face) -> EndpointWitness {
    let mut candidates = Vec::with_capacity(33);
    let mut uncertain = Vec::new();
    for i in 0..3 {
        vertex_triangle(&mut candidates, a.end, b.end, true, i);
        vertex_triangle(&mut candidates, a.end, b.end, false, i);
        for j in 0..3 {
            edge_edge(&mut candidates, &mut uncertain, a.end, b.end, i, j);
        }
    }
    // Regular, bounded input always has feasible corner/edge candidates.
    // Deterministic distance order; canonical barycentric order breaks only
    // representational ties, never selects a differentiable ambiguous branch.
    candidates.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then_with(|| a.ill_conditioned.cmp(&b.ill_conditioned))
            .then_with(|| {
                a.a.into_iter()
                    .chain(a.b)
                    .zip(b.a.into_iter().chain(b.b))
                    .map(|(a, b)| a.total_cmp(&b))
                    .find(|o| !o.is_eq())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    let best = candidates[0];
    let aa = support(a, best.a);
    let bb = support(b, best.b);
    let delta = bb.point_m - aa.point_m;
    let normal = delta.try_normalize();
    let lower = normal.map_or(f64::NEG_INFINITY, |n| {
        a.end
            .iter()
            .flat_map(|p| b.end.iter().map(move |q| (*q - *p).dot(n)))
            .fold(f64::INFINITY, f64::min)
    });
    let mut distinct = Vec::new();
    let mut near_parallel = uncertain
        .into_iter()
        .any(|lower| !lower.is_finite() || lower <= best.distance + TIE_DISTANCE_M);
    for c in candidates
        .into_iter()
        .take_while(|c| c.distance <= best.distance + TIE_DISTANCE_M)
    {
        if !distinct.iter().any(|&x| equivalent(x, c, a.end, b.end)) {
            distinct.push(c);
        }
        near_parallel |= c.ill_conditioned;
    }
    EndpointWitness {
        a: aa,
        b: bb,
        distance_m: best.distance,
        normal_a_to_b: normal.filter(|_| lower > EPS),
        separating_lower_m: lower,
        tied_supports: distinct.len(),
        near_parallel,
    }
}
