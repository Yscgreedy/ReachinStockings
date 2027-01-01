//! Signed two-control section on original LOD0 triangles. No state writeback.
use super::*;
use std::{collections::BTreeSet, f64::consts::TAU};

const LO: f64 = 0.41;
const HI: f64 = 0.47;

struct Patch {
    ids: Vec<usize>,
    faces: Vec<[usize; 3]>,
    uv: Vec<DVec2>,
    cut: Vec<Source>,
    modes: Vec<DVec2>,
    model: ReferenceShell,
    relaxed: f64,
}

fn interp(s: &Source, p: &[DVec3]) -> DVec3 {
    let [a, b, c] = s.ids.map(|i| p[i]);
    a * s.weights.x + b * s.weights.y + c * s.weights.z
}
fn line(cut: &[Source], p: &[DVec3]) -> Vec<DVec3> {
    cut.iter().map(|s| interp(s, p)).collect()
}
fn length(p: &[DVec3]) -> f64 {
    p.windows(2).map(|s| s[0].distance(s[1])).sum()
}

impl Patch {
    fn new(mesh: &GeneratedMesh, free: &[f32], scale: DVec2) -> Self {
        let uv_of = |i: usize| DVec2::from_array(mesh.vertices[i].uv.map(f64::from));
        // Two signed degrees of freedom with linear interpolation in material V.
        // Keep source triangles containing the endpoints completely fixed.
        let mode = |i: usize| {
            let p = uv_of(i);
            if mesh.vertices[i].position[0] <= 0. || (p.x - 0.5).abs() > 0.07 {
                return DVec2::ZERO;
            }
            let t = (p.y - 0.4181) / 0.039;
            if !(0.0..=1.).contains(&t) {
                return DVec2::ZERO;
            }
            DVec2::new(1. - t, t)
        };
        let mut tris: Vec<_> = mesh
            .indices
            .as_chunks::<3>().0.iter()
            .map(|t| [t[0], t[1], t[2]].map(|i| i as usize))
            .filter(|t| t.iter().any(|&i| mode(i) != DVec2::ZERO))
            .collect();
        for v in [LO, HI] {
            let s = locate(mesh, free, DVec2::new(0.5, v)).unwrap();
            assert!(s.ids.iter().all(|&i| mode(i) == DVec2::ZERO));
            if !tris.contains(&s.ids) {
                tris.push(s.ids);
            }
        }
        let ids: Vec<_> = tris
            .iter()
            .flatten()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        assert!(
            ids.iter()
                .all(|&i| free[i] >= 0. && mesh.vertices[i].position[0] > 0.)
        );
        // Complete the induced source subcomplex, including fixed faces
        // between the moving one-ring and endpoint triangles.
        tris = mesh
            .indices
            .as_chunks::<3>().0.iter()
            .map(|t| [t[0], t[1], t[2]].map(|i| i as usize))
            .filter(|t| t.iter().all(|i| ids.binary_search(i).is_ok()))
            .collect();
        let uv: Vec<_> = ids.iter().copied().map(uv_of).collect();
        let modes = ids.iter().copied().map(mode).collect();
        let local = |i| ids.binary_search(&i).unwrap();
        let faces: Vec<_> = tris.iter().map(|t| t.map(local)).collect();
        let chart: Vec<_> = uv.iter().map(|p| *p * scale).collect();
        let rest: Vec<_> = chart.iter().map(|p| p.extend(0.)).collect();
        let diag = |a, b, c| [[a, 0., 0.], [0., b, 0.], [0., 0., c]];
        let model = ReferenceShell::new(
            &chart,
            &faces,
            &rest,
            ShellMaterial::new(diag(44., 67., 22.), diag(1e-5, 4e-5, 8e-6)).unwrap(),
        )
        .unwrap();

        // Each segment belongs to a single source triangle. Sort by V and check
        // coverage and the shared material edge before joining consecutive pieces.
        let mut spans = Vec::new();
        for &face in &faces {
            let mut hits = Vec::new();
            for k in 0..3 {
                let [i, j] = [face[k], face[(k + 1) % 3]];
                let (a, b) = (uv[i], uv[j]);
                assert_ne!(a.x, 0.5);
                if (a.x - 0.5) * (b.x - 0.5) < 0. {
                    let t = (0.5 - a.x) / (b.x - a.x);
                    let mut w = DVec3::ZERO;
                    w[k] = 1. - t;
                    w[(k + 1) % 3] = t;
                    hits.push((a.lerp(b, t).y, w, [i.min(j), i.max(j)]));
                }
            }
            if hits.is_empty() {
                continue;
            }
            assert_eq!(hits.len(), 2);
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (a, b) = (hits[0], hits[1]);
            let (l, r) = (a.0.max(LO), b.0.min(HI));
            if l >= r {
                continue;
            }
            let sample = |v| Source {
                ids: face,
                weights: a.1.lerp(b.1, (v - a.0) / (b.0 - a.0)),
            };
            spans.push((l, r, a.2, b.2, sample(l), sample(r)));
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cut = Vec::new();
        let mut prev: Option<(f64, [usize; 2])> = None;
        for (l, r, left, right, a, b) in spans {
            if let Some((v, edge)) = prev {
                assert_eq!(left, edge);
                assert!((l - v).abs() < 1e-12);
            } else {
                assert_eq!(l, LO);
                cut.push(a);
            }
            cut.push(b);
            prev = Some((r, right));
        }
        assert_eq!(prev.unwrap().0, HI);
        let relaxed = (HI - LO) * scale.y;
        assert!((length(&line(&cut, &rest)) - relaxed).abs() < 1e-12);
        assert_eq!((ids.len(), faces.len(), cut.len() - 1), (23, 28, 12));
        Self {
            ids,
            faces,
            uv,
            cut,
            modes,
            model,
            relaxed,
        }
    }
    fn sample(&self, mesh: &GeneratedMesh) -> Vec<DVec3> {
        self.ids
            .iter()
            .zip(&self.uv)
            .map(|(&i, &uv)| {
                let v = &mesh.vertices[i];
                assert_eq!(uv, DVec2::from_array(v.uv.map(f64::from)));
                DVec3::from_array(v.position.map(f64::from))
            })
            .collect()
    }
}

struct Frame<'a> {
    patch: &'a Patch,
    base: Vec<DVec3>,
    normal: DVec3,
    center: Vec<DVec3>,
    weights: Vec<DVec2>,
}
impl<'a> Frame<'a> {
    fn new(patch: &'a Patch, base: Vec<DVec3>) -> Self {
        let center = line(&patch.cut, &base);
        let axis = (*center.last().unwrap() - center[0]).normalize();
        let normal = (-DVec3::Z + axis * axis.z).normalize();
        let weights: Vec<_> = line(
            &patch.cut,
            &patch.modes.iter().map(|m| m.extend(0.)).collect::<Vec<_>>(),
        )
        .iter()
        .map(|p| p.truncate())
        .collect();
        assert_eq!(weights[0], DVec2::ZERO);
        assert_eq!(*weights.last().unwrap(), DVec2::ZERO);
        Self {
            patch,
            base,
            normal,
            center,
            weights,
        }
    }
    fn arc(&self, q: DVec2) -> f64 {
        self.center
            .windows(2)
            .zip(self.weights.windows(2))
            .map(|(x, w)| (x[1] - x[0] + self.normal * (w[1] - w[0]).dot(q)).length())
            .sum()
    }
    fn lift(&self, q: DVec2) -> Vec<DVec3> {
        self.base
            .iter()
            .zip(&self.patch.modes)
            .map(|(&p, &w)| p + self.normal * w.dot(q))
            .collect()
    }
    fn energy(&self, q: DVec2) -> f64 {
        self.patch.model.energy(&self.lift(q)).unwrap().total_j()
    }
    // Starting strictly inside a convex arc sublevel gives one crossing per ray.
    fn root(&self, theta: f64) -> DVec2 {
        let dir = DVec2::from_angle(theta);
        let (mut l, mut r) = (0., self.patch.relaxed);
        assert!(
            self.arc(DVec2::ZERO) < self.patch.relaxed && self.arc(dir * r) > self.patch.relaxed
        );
        for _ in 0..46 {
            let m = (l + r) / 2.;
            if self.arc(dir * m) < self.patch.relaxed {
                l = m;
            } else {
                r = m;
            }
        }
        dir * r
    }
    fn minima(&self, n: usize, evaluate: impl Fn(DVec2) -> f64) -> Vec<DVec2> {
        let d = TAU / n as f64;
        let e = |t| evaluate(self.root(t));
        let samples: Vec<_> = (0..n).map(|i| e(i as f64 * d)).collect();
        let mut out = Vec::new();
        for i in 0..n {
            if samples[i] >= samples[(i + n - 1) % n] || samples[i] >= samples[(i + 1) % n] {
                continue;
            }
            let t = i as f64 * d;
            let (mut l, mut r) = (t - d, t + d);
            for _ in 0..42 {
                let h = (r - l) / 3.;
                if e(l + h) < e(r - h) {
                    r -= h;
                } else {
                    l += h;
                }
            }
            out.push(self.root((l + r) / 2.));
        }
        out.sort_by(|&a, &b| evaluate(a).total_cmp(&evaluate(b)));
        out
    }
}
// Strict interior segment/triangle witness only. No result is not clearance.
fn pierces([a, b]: [DVec3; 2], [p, q, r]: [DVec3; 3]) -> bool {
    let n = (q - p).cross(r - p);
    let d = (a - p).dot(n);
    let e = (b - p).dot(n);
    if d * e >= 0. || d.abs().min(e.abs()) <= 1e-9 * n.length() {
        return false;
    }
    let x = a.lerp(b, d / (d - e));
    if ![[p, q], [q, r], [r, p]]
        .iter()
        .all(|&[u, v]| (v - u).cross(x - u).dot(n) > 1e-7 * n.length_squared())
    {
        return false;
    }
    // Independently reconstruct an interior point with a linear solve.
    let hit = glam::DMat3::from_cols(b - a, p - q, p - r).inverse() * (p - a);
    assert!(hit.x > 0. && hit.x < 1. && hit.y > 0. && hit.z > 0. && hit.y + hit.z < 1.);
    assert!(a.lerp(b, hit.x).distance(x) < 1e-11);
    assert!((p + (q - p) * hit.y + (r - p) * hit.z).distance(x) < 1e-11);
    true
}
fn witness(patch: &Patch, points: &[DVec3], body: &GeneratedMesh) -> Option<([usize; 3], usize)> {
    let lo = points.iter().copied().reduce(DVec3::min).unwrap();
    let hi = points.iter().copied().reduce(DVec3::max).unwrap();
    for (bi, t) in body.indices.as_chunks::<3>().0.iter().enumerate() {
        let b = [t[0], t[1], t[2]]
            .map(|i| DVec3::from_array(body.vertices[i as usize].position.map(f64::from)));
        if b[0].min(b[1]).min(b[2]).cmpgt(hi).any() || b[0].max(b[1]).max(b[2]).cmplt(lo).any() {
            continue;
        }
        for face in &patch.faces {
            let a = face.map(|i| points[i]);
            for j in 0..3 {
                let k = (j + 1) % 3;
                if pierces([a[j], a[k]], b) || pierces([b[j], b[k]], a) {
                    return Some((face.map(|i| patch.ids[i]), bi));
                }
            }
        }
    }
    None
}
#[test]
fn transverse_only() {
    let tri = [DVec3::ZERO, DVec3::X, DVec3::Y];
    let center = (DVec3::X + DVec3::Y) * 0.25;
    assert!(pierces([center - DVec3::Z, center + DVec3::Z], tri));
    assert!(!pierces([center, center + DVec3::Z], tri));
    assert!(!pierces([-DVec3::Z, DVec3::Z], tri));
    assert!(!pierces(
        [center * 3. - DVec3::Z, center * 3. + DVec3::Z],
        tri
    ));
    assert!(!pierces([DVec3::X, DVec3::Y], tri));
}

#[test]
fn signed_knee() {
    let recipe = Recipe::from_json(BLACK).unwrap();
    let mut cfg = recipe.industrial.dynamics.unwrap_or_default();
    cfg.enabled = true;
    cfg.region = DynamicRegion::Knee;
    let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
    let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
    let mut solver = LocalDynamicSolver::new(&assets, body.skeleton(), &recipe, cfg);
    let mut mesh = assets.lod0.clone();
    let free = solver.write_posed_mesh(&mut mesh);
    solver.write_kinematic_mesh(&mut mesh);
    let patch = Patch::new(&mesh, &free, authored_scale(BLACK).unwrap());
    let worn = length(&line(&patch.cut, &patch.sample(&mesh)));
    println!("worn {worn} relaxed {}", patch.relaxed);
    // An unconstrained diagnostic trace. Never advance a physical state
    // from a witnessed crossing or from an unresolved clearance check.
    let mut prev = DVec2::ZERO;
    let mut frames = 0;
    let mut comparison = None;
    for f in 1..=120 {
        solver.step(1. / 240.);
        if f < 112 {
            continue;
        }
        solver.write_kinematic_mesh(&mut mesh);
        let frame = Frame::new(&patch, patch.sample(&mesh));
        let arc = frame.arc(DVec2::ZERO);
        println!("{f} arc={arc} E={}", frame.energy(DVec2::ZERO));
        let mode = drive(arc, patch.relaxed, patch.cut.len() - 1);
        assert!(arc < worn);
        match f {
            112..=114 => {
                assert_eq!(mode, Drive::Taut);
                continue;
            }
            120 => {
                assert_eq!(mode, Drive::NeedsSelfContact);
                continue;
            }
            _ => assert_eq!(mode, Drive::Single),
        }
        frames += 1;
        if f == 116 {
            comparison = Some(arc);
        }
        let body = solver.posed_body_mesh();
        let energy = |q| frame.energy(q);
        let distance = |q: DVec2| {
            patch
                .modes
                .iter()
                .map(|w| w.dot(q - prev).powi(2))
                .sum::<f64>()
        };
        let minima = frame.minima(128, energy);
        let fine = frame.minima(256, energy);
        assert_eq!((minima.len(), fine.len()), (1, 1));
        let best = fine[0];
        assert!(best.distance(minima[0]) < 1e-8);
        let near = frame.minima(256, distance)[0];
        assert!(near.distance(frame.minima(128, distance)[0]) < 1e-8);
        // Opposite small virtual displacements on the same line reduce
        // or increase arc before any equality projection.
        assert!(frame.arc(DVec2::splat(1e-6)) < arc);
        assert!(frame.arc(DVec2::splat(-1e-6)) > arc);
        let pos = frame.root(TAU / 8.);
        let neg = frame.root(5. * TAU / 8.);
        assert!(pos.length() > neg.length());
        assert!(energy(best) < energy(near) && energy(best) < energy(neg));
        assert!(energy(neg) < energy(DVec2::ZERO) && energy(DVec2::ZERO) < energy(pos));
        assert!(distance(near) < distance(best));
        assert!(witness(&patch, &frame.base, &body).is_none());
        for (name, q, crossed) in [
            ("energy", best, f >= 117),
            ("near", near, f >= 118),
            ("positive", pos, false),
            ("negative", neg, f >= 118),
        ] {
            let x = frame.lift(q);
            let y: Vec<_> = frame.weights.iter().map(|w| w.dot(q)).collect();
            let min = y.iter().copied().fold(0., f64::min);
            let max = y.iter().copied().fold(0., f64::max);
            let trace = line(&patch.cut, &x);
            assert_eq!(trace[0], frame.center[0]);
            assert_eq!(trace.last(), frame.center.last());
            assert!((length(&trace) - patch.relaxed).abs() < 1e-12);
            let hit = witness(&patch, &x, &body);
            println!(
                "{name} q={q:?} E={} min={min} max={max} witness={hit:?}",
                energy(q)
            );
            assert_eq!(hit.is_some(), crossed);
        }
        prev = near;
    }
    assert_eq!(frames, 5);
    // Compare the exact piecewise-linear cut and the original 48 chords
    // on one and the same 60 Hz frame. Keep clock error separate.
    solver.reset();
    for _ in 0..29 {
        solver.step(1. / 60.);
    }
    solver.write_kinematic_mesh(&mut mesh);
    let exact = length(&line(&patch.cut, &patch.sample(&mesh)));
    let sampled: Vec<_> = (0..=48)
        .map(|i| {
            let uv = DVec2::new(0.5, LO + (HI - LO) * i as f64 / 48.);
            locate(&assets.lod0, &free, uv).unwrap().sample(&mesh)
        })
        .collect();
    let chords = length(&sampled);
    println!(
        "60Hz source={exact} chords={chords} 240Hz source={}",
        comparison.unwrap()
    );
    assert!(chords < exact && exact < patch.relaxed);
    assert!((exact - comparison.unwrap()).abs() < 1e-6);
}
