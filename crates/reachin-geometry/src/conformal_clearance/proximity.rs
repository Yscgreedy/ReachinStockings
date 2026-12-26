use super::synchronous::{incident_overlap, motion_may_hit};
use super::{BodySurface, Bounds, CLEARANCE_EPSILON_M, Node, Triangle, within_margin};
use glam::DVec3;

// Closest point on the actual piecewise-linear collider, including edge and vertex regions.
fn nearest(p: DVec3, [a, b, c]: [DVec3; 3]) -> DVec3 {
    let n = (b - a).cross(c - a);
    let edges = [(a, b), (b, c), (c, a)];
    if n.length_squared() > 0.
        && edges
            .iter()
            .all(|&(x, y)| (y - x).cross(p - x).dot(n) >= 0.)
    {
        return p - n * ((p - a).dot(n) / n.length_squared());
    }
    let mut q = a;
    for (x, y) in edges {
        let e = y - x;
        if e.length_squared() > 0. {
            let r = x + e * ((p - x).dot(e) / e.length_squared()).clamp(0., 1.);
            if r.distance_squared(p) < q.distance_squared(p) {
                q = r;
            }
        }
    }
    q
}

impl Node {
    fn bounds(&self) -> Bounds {
        match self {
            Self::Leaf(b, _) | Self::Branch(b, ..) => *b,
        }
    }
    fn search(&self, p: DVec3, best: &mut (f64, DVec3, DVec3)) {
        let lower = |node: &Node| {
            let b = node.bounds();
            p.distance_squared(p.clamp(b.min, b.max))
        };
        if lower(self) > best.0 {
            return;
        }
        match self {
            Self::Leaf(_, tris) => {
                for t in tris {
                    let q = nearest(p, t.points);
                    let r = p.distance_squared(q);
                    if r < best.0 {
                        let [a, b, c] = t.points;
                        *best = (r, q, (b - a).cross(c - a).normalize_or_zero());
                    }
                }
            }
            Self::Branch(_, a, b) => {
                let (first, second) = if lower(a) < lower(b) { (a, b) } else { (b, a) };
                first.search(p, best);
                second.search(p, best);
            }
        }
    }

    fn any_in(&self, b: Bounds, test: &impl Fn(&Triangle) -> bool) -> bool {
        if !self.bounds().overlaps(b) {
            return false;
        }
        match self {
            Self::Leaf(_, ts) => ts.iter().any(|t| t.bounds.overlaps(b) && test(t)),
            Self::Branch(_, l, r) => l.any_in(b, test) || r.any_in(b, test),
        }
    }
}

impl BodySurface {
    pub(crate) fn closest(&self, p: DVec3) -> (DVec3, DVec3) {
        let mut best = (f64::INFINITY, DVec3::NAN, DVec3::ZERO);
        if let Some(tree) = &self.0 {
            tree.search(p, &mut best)
        }
        (best.1, best.2)
    }

    // Reject unless one separating axis certifies the entire swept simplex.
    pub(crate) fn blocks_step(&self, sweep: [DVec3; 4], margin: f64) -> bool {
        let mut b = Bounds::of(&sweep);
        b.min -= DVec3::splat(margin);
        b.max += DVec3::splat(margin);
        self.0
            .as_ref()
            .is_none_or(|root| root.any_in(b, &|t| within_margin(&sweep, &t.points, margin)))
    }

    /// Conservative simultaneous swept triangle test, used only by #119.
    pub(crate) fn blocks_triangle_motion(
        &self,
        old: [DVec3; 3],
        new: [DVec3; 3],
        margin: f64,
    ) -> bool {
        if !margin.is_finite() || margin < 0. || old.iter().chain(&new).any(|p| !p.is_finite()) {
            return true;
        }
        let mut b = Bounds::of(&old).union(Bounds::of(&new));
        b.min -= DVec3::splat(margin + CLEARANCE_EPSILON_M);
        b.max += DVec3::splat(margin + CLEARANCE_EPSILON_M);
        self.0
            .as_ref()
            .is_none_or(|root| root.any_in(b, &|t| motion_may_hit(old, new, &t.points, margin)))
    }

    /// Ignore the face itself by ordinal, not every face sharing a vertex.
    /// Test intersection beyond the shared point or edge at the final shape.
    pub(crate) fn final_triangle_hit(
        &self,
        ordinal: usize,
        ids: [u32; 3],
        tri: [DVec3; 3],
    ) -> bool {
        let [a, b, c] = tri;
        self.0.as_ref().is_none_or(|root| {
            root.any_in(Bounds::of(&tri), &|t| {
                if t.ordinal == ordinal {
                    return false;
                }
                if ids.iter().any(|i| t.indices.contains(i)) {
                    incident_overlap(ids, tri, t.indices, t.points)
                } else {
                    within_margin(&[a, b, c, c], &t.points, CLEARANCE_EPSILON_M)
                }
            })
        })
    }

    pub(crate) fn nonincident_hit(&self, ids: [u32; 3], tri: [DVec3; 3]) -> bool {
        let [a, b, c] = tri;
        self.0.as_ref().is_none_or(|root| {
            root.any_in(Bounds::of(&tri), &|t| {
                !ids.iter().any(|i| t.indices.contains(i))
                    && within_margin(&[a, b, c, c], &t.points, CLEARANCE_EPSILON_M)
            })
        })
    }
}
