//! Offline, open-ended swatch visibility. See docs/YARN_VISIBILITY.md.
use super::{Strand, swatch_at};
use glam::DVec3 as V;
use reachin_core::covered::{Bundle, directions::Directions};

const EPS: f64 = 1e-9; // mm
pub const VERSION: u32 = 1;

#[derive(Clone, Copy)]
struct Face {
    a: V,
    e: V,
    f: V,
    layer: usize,
}
impl Face {
    fn vertices(self) -> [V; 3] {
        [self.a, self.a + self.e, self.a + self.f]
    }
    fn hit(self, o: V, d: V) -> Option<f64> {
        let h = d.cross(self.f);
        let det = self.e.dot(h);
        if det.abs() < 1e-20 {
            return None;
        }
        let t = o - self.a;
        let u = t.dot(h) / det;
        if !(0.0..=1.).contains(&u) {
            return None;
        }
        let q = t.cross(self.e);
        let v = d.dot(q) / det;
        if v < 0. || u + v > 1. {
            return None;
        }
        let distance = self.f.dot(q) / det;
        (distance > EPS).then_some(distance)
    }
}

// BVH permutes indices only. The original order is the surface sampling CDF.
struct Node {
    lo: V,
    hi: V,
    children: Option<Box<[Node; 2]>>,
}
impl Node {
    fn build(ids: &mut [usize], faces: &[Face]) -> Self {
        let mut lo = V::splat(f64::INFINITY);
        let mut hi = -lo;
        for &i in ids.iter() {
            for p in faces[i].vertices() {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        let children = if ids.len() > 8 {
            let k = (0..3)
                .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
                .unwrap();
            let mid = ids.len() / 2;
            ids.select_nth_unstable_by(mid, |&a, &b| faces[a].a[k].total_cmp(&faces[b].a[k]));
            let (a, b) = ids.split_at_mut(mid);
            Some(Box::new([Self::build(a, faces), Self::build(b, faces)]))
        } else {
            None
        };
        Self {
            lo: lo - V::splat(EPS),
            hi: hi + V::splat(EPS),
            children,
        }
    }
    fn trace(&self, ids: &[usize], faces: &[Face], o: V, d: V, best: &mut (f64, usize)) {
        let (mut near, mut far) = (0_f64, best.0);
        for k in 0..3 {
            if d[k] == 0. {
                if o[k] < self.lo[k] || o[k] > self.hi[k] {
                    return;
                }
            } else {
                let a = (self.lo[k] - o[k]) / d[k];
                let b = (self.hi[k] - o[k]) / d[k];
                near = near.max(a.min(b));
                far = far.min(a.max(b));
                if near > far {
                    return;
                }
            }
        }
        if let Some(nodes) = &self.children {
            let (a, b) = ids.split_at(ids.len() / 2);
            nodes[0].trace(a, faces, o, d, best);
            nodes[1].trace(b, faces, o, d, best);
        } else {
            for &i in ids {
                if let Some(t) = faces[i].hit(o, d)
                    && (t, i) < *best
                {
                    *best = (t, i);
                }
            }
        }
    }
}

/// Conditional probabilities on a layer. Back faces are disjoint from geometric blockers.
#[derive(Default, Clone, Copy, Debug)]
pub struct Layer {
    pub incoming: f64,
    pub outgoing: f64,
    pub joint: f64,
    pub back_in: f64,
    pub back_out: f64,
    pub blocked_in: [f64; 3],
    pub blocked_out: [f64; 3],
    /// #143 mass before visibility, zero for the separate core.
    pub cover_weight: f64,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Aperture {
    pub hole: f64,
    pub first: [f64; 3],
    pub area_mm2: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Record {
    pub phase_mm: f64,
    pub loop_mm: Option<f64>,
    pub samples: usize,
    pub stretch: f64,
    pub light: V,
    pub view: V,
    pub layers: [Layer; 3],
    pub incident: Aperture,
    pub observed: Aperture,
}
impl Record {
    /// Redistribute a covered budget among jointly visible covers only.
    /// No visible support means fallback. Never multiply opacity by aperture coverage.
    pub fn split_cover(&self, budget: f64) -> Option<[f64; 2]> {
        let [_, a, b] = self.layers;
        let x = a.cover_weight * a.joint;
        let y = b.cover_weight * b.joint;
        if !(0.0..=1.).contains(&budget) || x + y <= 0. {
            return None;
        }
        let inner = budget * (x / (x + y));
        Some([inner, budget - inner])
    }
}

struct Surface {
    start: usize,
    end: usize,
    mass: f64,
}

/// One immutable geometry at fixed stretch and phase. Cache records per geometry.
pub struct Reference {
    phase_mm: f64,
    loop_mm: Option<f64>,
    stretch: f64,
    faces: Vec<Face>,
    cdf: Vec<f64>,
    surfaces: Vec<Surface>,
    ids: Vec<usize>,
    root: Node,
}

fn radical(mut n: usize, base: usize) -> f64 {
    let (mut v, mut w) = (0., 1.);
    while n > 0 {
        w /= base as f64;
        v += (n % base) as f64 * w;
        n /= base;
    }
    v
}

impl Reference {
    /// Phase origin in reference mm is shared by both wraps.
    pub fn new(bundle: &Bundle, loop_mm: Option<f64>, stretch: f64, phase_mm: f64) -> Option<Self> {
        let dirs = Directions::new(bundle)?;
        let mut masses = vec![1.];
        masses.extend(dirs.at(stretch, phase_mm)?.map(|s| s.weight));
        let strands = swatch_at(bundle, loop_mm, stretch, None, phase_mm).ok()?;
        let mut reference = Self::build(&strands, &masses, stretch)?;
        reference.phase_mm = phase_mm;
        reference.loop_mm = loop_mm;
        Some(reference)
    }

    pub(super) fn build(strands: &[Strand], masses: &[f64], stretch: f64) -> Option<Self> {
        let mut faces = Vec::new();
        let mut surfaces = Vec::new();
        let mut cdf = Vec::new();
        if strands.is_empty()
            || strands.len() != masses.len()
            || strands.iter().map(|s| s.points.len()).sum::<usize>() > 62500
        {
            return None;
        }
        for (strand, &mass) in strands.iter().zip(masses) {
            let start = faces.len();
            let mut area = 0.;
            let mut rings = strand.rings();
            let mut a = rings.next()?.map(V::from_array);
            for ring in rings {
                let b = ring.map(V::from_array);
                for j in 0..8 {
                    let k = (j + 1) % 8;
                    for (p, q, r) in [(a[j], a[k], b[j]), (b[j], a[k], b[k])] {
                        let face = Face {
                            a: p,
                            e: q - p,
                            f: r - p,
                            layer: strand.layer,
                        };
                        let da = face.e.cross(face.f).length() * 0.5;
                        if !da.is_finite() || da <= 1e-16 {
                            return None;
                        }
                        area += da;
                        cdf.push(area);
                        faces.push(face);
                    }
                }
                a = b;
            }
            if area <= 0. {
                return None;
            }
            surfaces.push(Surface {
                start,
                end: faces.len(),
                mass,
            });
        }
        let mut ids: Vec<_> = (0..faces.len()).collect();
        let root = Node::build(&mut ids, &faces);
        Some(Self {
            phase_mm: 0.,
            loop_mm: None,
            stretch,
            faces,
            cdf,
            surfaces,
            ids,
            root,
        })
    }

    fn first(&self, o: V, d: V) -> Option<usize> {
        let mut best = (f64::INFINITY, usize::MAX);
        self.root.trace(&self.ids, &self.faces, o, d, &mut best);
        self.faces.get(best.1).map(|f| f.layer)
    }

    fn aperture(&self, d: V, n: usize) -> Aperture {
        let u = d.any_orthonormal_vector();
        let v = d.cross(u);
        let mut lo = V::splat(f64::INFINITY);
        let mut hi = -lo;
        for f in &self.faces {
            for p in f.vertices() {
                let q = V::new(p.dot(u), p.dot(v), p.dot(d));
                lo = lo.min(q);
                hi = hi.max(q);
            }
        }
        let size = hi - lo;
        let mut a = Aperture {
            area_mm2: size.x * size.y,
            ..Default::default()
        };
        for i in 1..=n {
            let o = u * (lo.x + radical(i, 2) * size.x)
                + v * (lo.y + radical(i, 3) * size.y)
                + d * (hi.z + 1.);
            if let Some(l) = self.first(o, -d) {
                a.first[l] += 1. / n as f64;
            } else {
                a.hole += 1. / n as f64;
            }
        }
        a
    }
    /// Both directions point away from the same surface point.
    pub fn query(&self, light: V, view: V, n: usize) -> Option<Record> {
        self.query_with_base(light, view, n, 2)
    }

    pub(super) fn query_with_base(
        &self,
        light: V,
        view: V,
        n: usize,
        base: usize,
    ) -> Option<Record> {
        let light = light.try_normalize()?;
        let view = view.try_normalize()?;
        if !(1..=1_048_576).contains(&n) {
            return None;
        }
        let mut layers = [Layer::default(); 3];
        for surface in &self.surfaces {
            let cdf = &self.cdf[surface.start..surface.end];
            let id = self.faces[surface.start].layer;
            let l = &mut layers[id];
            if id > 0 {
                l.cover_weight += surface.mass;
            }
            let w = surface.mass / n as f64;
            for i in 1..=n {
                let area = radical(i, base) * cdf.last()?;
                let f = self.faces[surface.start + cdf.partition_point(|&x| x <= area)];
                let t = radical(i, 3).sqrt();
                let u = radical(i, 5);
                let p = f.a + t * ((1. - u) * f.e + u * f.f);
                let normal = f.e.cross(f.f);
                let trace = |d: V, back: &mut f64, blocked: &mut [f64; 3], clear: &mut f64| {
                    if normal.dot(d) <= 0. {
                        *back += w;
                    } else if let Some(k) = self.first(p, d) {
                        blocked[k] += w;
                    } else {
                        *clear += w;
                        return true;
                    }
                    false
                };
                let a = trace(light, &mut l.back_in, &mut l.blocked_in, &mut l.incoming);
                let b = trace(view, &mut l.back_out, &mut l.blocked_out, &mut l.outgoing);
                if a && b {
                    l.joint += w;
                }
            }
        }
        for l in &mut layers[1..] {
            if l.cover_weight > 0. {
                for x in [
                    &mut l.incoming,
                    &mut l.outgoing,
                    &mut l.joint,
                    &mut l.back_in,
                    &mut l.back_out,
                ]
                .into_iter()
                .chain(l.blocked_in.iter_mut())
                .chain(l.blocked_out.iter_mut())
                {
                    *x /= l.cover_weight;
                }
            }
        }
        Some(Record {
            phase_mm: self.phase_mm,
            loop_mm: self.loop_mm,
            samples: n,
            stretch: self.stretch,
            light,
            view,
            layers,
            incident: self.aperture(light, n),
            observed: self.aperture(view, n),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rod(layer: usize, y: f64, z: f64) -> Strand {
        Strand {
            layer,
            radius: 0.1,
            aspect: 1.,
            points: vec![[0., y, z], [2., y, z]],
        }
    }
    #[test]
    fn analytic_visibility() {
        for (offset, expected) in [(0., 0.), (0.1, 0.25), (0.3, 0.5)] {
            let r =
                Reference::build(&[rod(0, 0., 0.), rod(1, offset, 0.4)], &[1., 1.], 1.).unwrap();
            let q = r.query(V::Z, V::Z, 4096).unwrap();
            let l = q.layers[0];
            assert!((l.joint - expected).abs() < 0.002, "{l:?}");
            assert_eq!(l.joint, l.incoming);
            assert!((l.blocked_in[1] - (0.5 - expected)).abs() < 0.002);
            assert!((q.layers[1].joint - 0.5).abs() < 0.002);
            assert!((q.incident.hole - if offset > 0.2 { 0.2 } else { 0. }).abs() < 0.002);
        }
    }
    #[test]
    fn ends_reversal_and_invalid_inputs() {
        let r = Reference::build(&[rod(0, 0., 0.)], &[1.], 1.).unwrap();
        assert!(r.query(V::ZERO, V::Z, 64).is_none());
        assert!(r.query(V::Z, V::NAN, 64).is_none());
        assert!(r.query(V::Z, V::Z, 0).is_none());
        assert_eq!(r.query(V::X, -V::Z, 256).unwrap().incident.hole, 1.);
        assert_eq!(r.query(V::Z, -V::Z, 256).unwrap().layers[0].joint, 0.);
        assert!(r.query(V::Z, V::Z, 256).unwrap().split_cover(0.5).is_none());
    }
}
