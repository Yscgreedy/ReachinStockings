use super::{DVec3, EPS, Face, Tri, Verdict, Witness, witness::closest};

const DEPTH: u8 = 12;

#[derive(Clone, Copy)]
struct Sweep(Tri, Tri);

impl Sweep {
    fn split(self) -> (Self, Self) {
        let mid = std::array::from_fn(|i| (self.0[i] + self.1[i]) * 0.5);
        (Self(self.0, mid), Self(mid, self.1))
    }

    // Bernstein controls of (q-p) x (r-p), a quadratic under linear motion.
    fn normals(self, p: usize, q: usize, r: usize) -> Tri {
        let u = self.0[q] - self.0[p];
        let v = self.0[r] - self.0[p];
        let x = self.1[q] - self.1[p];
        let y = self.1[r] - self.1[p];
        [u.cross(v), (u.cross(y) + x.cross(v)) * 0.5, x.cross(y)]
    }

    fn regular(self, depth: u8) -> bool {
        let controls = self.normals(0, 1, 2);
        let scale = [self.0, self.1]
            .into_iter()
            .flat_map(|[a, b, c]| [a.distance(b), b.distance(c), c.distance(a)])
            .fold(0., f64::max);
        if controls
            .iter()
            .all(|n| n.dot(controls[0].normalize_or_zero()) > EPS * scale)
        {
            return true;
        }
        if depth == 0 || self.0 == self.1 {
            return false;
        }
        let (l, r) = self.split();
        l.regular(depth - 1) && r.regular(depth - 1)
    }
}

pub(super) fn regular(f: &Face) -> bool {
    Sweep(f.start, f.end).regular(DEPTH)
}

// A single positive projection of all signed generators puts the two
// wedges on opposite sides. Try directions of the closest vertex, edge or
// face of their normalized convex hull. Only the final dot tests certify.
fn hemisphere<const N: usize>(vectors: [DVec3; N], tolerance: f64) -> bool {
    let rays = vectors.map(|v| v.normalize_or_zero());
    let positive = |axis: DVec3| {
        let n = axis.normalize_or_zero();
        vectors.iter().all(|v| v.dot(n) > tolerance)
    };
    if positive(rays.iter().sum()) {
        return true;
    }
    for (i, &u) in rays.iter().enumerate() {
        for (j, &v) in rays.iter().enumerate().skip(i + 1) {
            if positive(u + v) {
                return true;
            }
            for &w in &rays[j + 1..] {
                let n = (v - u).cross(w - u);
                if positive(n) || positive(-n) {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Clone, Copy)]
enum Relation {
    Separate(f64),
    Point(usize, usize),
    Edge([usize; 2], [usize; 2]),
}

impl Relation {
    fn certified(self, a: Sweep, b: Sweep, witness: Witness) -> bool {
        match self {
            Self::Separate(hard) => {
                // Each synchronous difference b_j(t)-a_i(t) is linear.
                // Its endpoint projections bound every convex combination
                // at the same t, cancelling arbitrary common translation.
                let separates = |axis: DVec3| {
                    let n = axis.normalize_or_zero();
                    [(a.0, b.0), (a.1, b.1)].into_iter().all(|(x, y)| {
                        x.iter()
                            .all(|p| y.iter().all(|q| (*q - *p).dot(n) > hard + EPS))
                    })
                };
                witness.normal.is_some_and(separates)
                    || closest(a.1, b.1).normal.is_some_and(separates)
            }
            Self::Point(i, j) => {
                let rays = |t: Tri, k: usize| [t[(k + 1) % 3] - t[k], t[(k + 2) % 3] - t[k]];
                let [u, v] = rays(a.0, i);
                let [x, y] = rays(a.1, i);
                let [s, t] = rays(b.0, j);
                let [p, q] = rays(b.1, j);
                hemisphere([u, v, x, y, -s, -t, -p, -q], EPS)
            }
            Self::Edge([i, j], [k, l]) => {
                // Use the same directed edge on both faces. Same-side
                // overlap would make these two cross products parallel
                // with the same sign at some instant.
                let [u, v, w] = a.normals(i, j, 3 - i - j);
                let [x, y, z] = b.normals(k, l, 3 - k - l);
                let scale = [a.0, a.1, b.0, b.1]
                    .into_iter()
                    .flat_map(|[p, q, r]| [p.distance(q), q.distance(r), r.distance(p)])
                    .fold(0., f64::max);
                hemisphere([u, v, w, -x, -y, -z], EPS * scale)
            }
        }
    }
}

fn check(
    a: Sweep,
    b: Sweep,
    relation: Relation,
    time: std::ops::Range<f64>,
    witness: Witness,
    depth: u8,
    certificates: &mut usize,
) -> Verdict {
    if relation.certified(a, b, witness) {
        *certificates += 1;
        return Verdict::CertifiedClear;
    }
    if depth == 0 || (a.0 == a.1 && b.0 == b.1) {
        return match relation {
            Relation::Separate(_) if witness.normal.is_some() => Verdict::PotentialContact {
                toi_lower: time.start,
            },
            _ => Verdict::Unknown,
        };
    }
    let (al, ar) = a.split();
    let (bl, br) = b.split();
    let mid = (time.start + time.end) * 0.5;
    let left = check(
        al,
        bl,
        relation,
        time.start..mid,
        witness,
        depth - 1,
        certificates,
    );
    if left != Verdict::CertifiedClear {
        return left;
    }
    check(
        ar,
        br,
        relation,
        mid..time.end,
        closest(ar.0, br.0),
        depth - 1,
        certificates,
    )
}

pub(super) fn pair(a: &Face, b: &Face, start: Witness, certificates: &mut usize) -> Verdict {
    let mut common = Vec::new();
    if a.id.piece_id == b.id.piece_id {
        for (i, id) in a.physical_vertex_id.iter().enumerate() {
            if let Some(j) = b.physical_vertex_id.iter().position(|x| x == id) {
                common.push((i, j));
            }
        }
    }
    let relation = match common.as_slice() {
        [] => Relation::Separate(a.hard_m + b.hard_m),
        &[(i, j)] => Relation::Point(i, j),
        &[(i, k), (j, l)] => Relation::Edge([i, j], [k, l]),
        _ => return Verdict::Unknown,
    };
    check(
        Sweep(a.start, a.end),
        Sweep(b.start, b.end),
        relation,
        0. ..1.,
        start,
        DEPTH,
        certificates,
    )
}
