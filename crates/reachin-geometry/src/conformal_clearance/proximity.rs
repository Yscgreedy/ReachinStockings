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

    /// The selected nearest normal and its signed projection are separate
    /// local witnesses. Tied triangles can agree on normals but disagree on
    /// which side of their surfaces the probe occupies.
    pub(crate) fn probe_orientation(
        &self,
        point: DVec3,
        closest: DVec3,
        candidate_normal: DVec3,
    ) -> (Option<DVec3>, Option<bool>) {
        const TIE_M: f64 = 1e-9;
        const NORMAL_DOT_TOLERANCE: f64 = 1e-8;
        let normal_side = |closest: DVec3, normal: DVec3| {
            let projection = (point - closest).dot(normal);
            (projection.is_finite() && projection.abs() > TIE_M)
                .then_some(projection < 0.0)
        };
        if candidate_normal == DVec3::ZERO || !candidate_normal.is_finite() {
            return (None, None);
        }
        let radius = point.distance(closest) + TIE_M;
        let side = normal_side(closest, candidate_normal);
        let side_conflict = std::cell::Cell::new(false);
        let extent = DVec3::splat(radius);
        let bounds = Bounds { min: point - extent, max: point + extent };
        let Some(tree) = self.0.as_ref() else {
            return (None, None);
        };
        let normal_conflict = tree.any_in(bounds, &|t| {
            let q = nearest(point, t.points);
            if point.distance_squared(q) > radius * radius {
                return false;
            }
            let [a, b, c] = t.points;
            let n = (b - a).cross(c - a).normalize_or_zero();
            if candidate_normal.dot(n) < 1.0 - NORMAL_DOT_TOLERANCE {
                return true;
            }
            if normal_side(q, n) != side {
                side_conflict.set(true);
            }
            false
        });
        if normal_conflict {
            return (None, None);
        }
        let resolved_side = if side_conflict.get() { None } else { side };
        (Some(candidate_normal), resolved_side)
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
