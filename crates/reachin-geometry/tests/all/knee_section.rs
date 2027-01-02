//! Isolated #255 experiment. All outputs are trial positions, never accepted states.
use glam::{DVec2, DVec3};
use reachin_body::BodySource;
use reachin_core::{Recipe, dynamics::DynamicRegion, strain::Reference};
use reachin_geometry::{
    GeneratedMesh,
    dynamics::LocalDynamicSolver,
    generate_stocking_assets_for_body,
    reference_shell::{ReferenceShell, ShellMaterial},
};

const BLACK: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const COLS: usize = 5;
const CENTER: usize = COLS / 2;

#[derive(Debug)]
struct Source {
    ids: [usize; 3],
    weights: DVec3,
}

impl Source {
    fn sample(&self, mesh: &GeneratedMesh) -> DVec3 {
        let [a, b, c] = self
            .ids
            .map(|i| DVec3::from_array(mesh.vertices[i].position.map(f64::from)));
        a * self.weights.x + b * self.weights.y + c * self.weights.z
    }
}

// Single +X leg, no seam crossings. Require one interior source face.
fn locate(mesh: &GeneratedMesh, free: &[f32], p: DVec2) -> Option<Source> {
    if !p.is_finite() {
        return None;
    }
    let mut hits = mesh.indices.as_chunks::<3>().0.iter().filter_map(|t| {
        let ids = [t[0], t[1], t[2]].map(|i| i as usize);
        if !ids
            .iter()
            .all(|&i| free[i] >= 0. && mesh.vertices[i].position[0] > 0.)
        {
            return None;
        }
        let [a, b, c] = ids.map(|i| DVec2::from_array(mesh.vertices[i].uv.map(f64::from)));
        if ![a, b, c].iter().all(|v| v.is_finite()) {
            return None;
        }
        let det = (b - a).perp_dot(c - a);
        if det.abs() < 1e-12
            || (a.x - b.x)
                .abs()
                .max((b.x - c.x).abs())
                .max((a.x - c.x).abs())
                > 0.5
        {
            return None;
        }
        let u = (p - a).perp_dot(c - a) / det;
        let v = (b - a).perp_dot(p - a) / det;
        let weights = DVec3::new(1. - u - v, u, v);
        (weights.min_element() > 1e-10).then_some(Source { ids, weights })
    });
    let hit = hits.next()?;
    hits.next().is_none().then_some(hit)
}

fn arc(x: &[DVec3]) -> f64 {
    x[CENTER..]
        .iter()
        .step_by(COLS)
        .zip(x[CENTER + COLS..].iter().step_by(COLS))
        .map(|(a, b)| a.distance(*b))
        .sum()
}

#[test]
fn ankle_stays_tensile() {
    probe(DynamicRegion::Ankle);
}
#[test]
fn knee_shortening_fold_and_overtravel() {
    probe(DynamicRegion::Knee);
}

fn authored_scale(raw: &str) -> Option<DVec2> {
    let json: serde_json::Value = serde_json::from_str(raw).ok()?;
    let industrial = json.get("industrial")?;
    for field in ["relaxed_length_mm", "relaxed_circumference_mm"] {
        if industrial.get(field)?.as_f64()? <= 0. {
            return None;
        }
    }
    Some(DVec2::from_array(
        Reference::from_recipe(&Recipe::from_json(raw).ok()?)?
            .metres
            .map(f64::from),
    ))
}

#[test]
fn no_implicit_reference_or_coarse_fold() {
    let mut json: serde_json::Value = serde_json::from_str(BLACK).unwrap();
    json.as_object_mut().unwrap().remove("industrial");
    assert!(authored_scale(&json.to_string()).is_none());
    assert_eq!(drive(0.99, 1., 6), Drive::Underresolved);
    assert_eq!(drive(0.22, 0.30, 48), Drive::NeedsSelfContact);
}

#[derive(Debug, PartialEq)]
enum Drive {
    Taut,
    Underresolved,
    NeedsSelfContact,
    Single,
}

fn drive(arc: f64, relaxed: f64, steps: usize) -> Drive {
    assert!(arc.is_finite() && arc > 0. && relaxed.is_finite() && relaxed > 0.);
    if steps < 12 {
        Drive::Underresolved
    } else if arc >= relaxed {
        Drive::Taut
    } else if arc < 0.97 * relaxed {
        Drive::NeedsSelfContact
    } else {
        Drive::Single
    }
}

fn probe(region: DynamicRegion) {
    let recipe = Recipe::from_json(BLACK).unwrap();
    let scale = authored_scale(BLACK).unwrap();
    let mut cfg = recipe.industrial.dynamics.unwrap_or_default();
    cfg.enabled = true;
    cfg.region = region;
    let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
    let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
    let mut solver = LocalDynamicSolver::new(&assets, body.skeleton(), &recipe, cfg);
    let mut worn = assets.lod0.clone();
    solver.write_kinematic_mesh(&mut worn);
    let mut vbd = worn.clone();
    let free = solver.write_posed_mesh(&mut vbd);
    let mut lbs = worn.clone();
    let (u, v) = match region {
        DynamicRegion::Ankle => (0.062, 0.12),
        DynamicRegion::Knee => (0.45, 0.41),
    };
    let mut records = Vec::new();
    for steps in [12, 24, 48] {
        if region == DynamicRegion::Ankle && steps > 12 {
            break;
        }
        let uv: Vec<_> = (0..=steps)
            .flat_map(|i| {
                (0..COLS).map(move |j| {
                    DVec2::new(u + 0.025 * j as f64, v + 0.06 * i as f64 / steps as f64)
                })
            })
            .collect();
        let sources: Vec<_> = uv
            .iter()
            .map(|&p| locate(&worn, &free, p).expect("unique interior source"))
            .collect();
        let mut broken = worn.clone();
        broken.vertices[sources[0].ids[0]].uv = [f32::NAN; 2];
        assert!(locate(&broken, &free, uv[0]).is_none());
        assert!(locate(&worn, &free, DVec2::NAN).is_none());
        for (s, &p) in sources.iter().zip(&uv) {
            let rebuilt = s
                .ids
                .iter()
                .zip(s.weights.to_array())
                .map(|(&i, w)| DVec2::from_array(worn.vertices[i].uv.map(f64::from)) * w)
                .sum::<DVec2>();
            assert!(rebuilt.distance(p) < 1e-12);
        }
        let sample = |mesh: &GeneratedMesh| {
            assert_eq!(mesh.indices, worn.indices);
            assert_eq!(mesh.vertices.len(), worn.vertices.len());
            assert!(
                mesh.vertices
                    .iter()
                    .zip(&worn.vertices)
                    .all(|(a, b)| a.uv == b.uv && a.s_param == b.s_param)
            );
            sources.iter().map(|s| s.sample(mesh)).collect::<Vec<_>>()
        };
        let relaxed = (uv.last().unwrap().y - uv[0].y) * scale.y;
        for f in 1..=54 {
            solver.step(1. / 60.);
            if ![28, 29, 54].contains(&f) {
                continue;
            }
            solver.write_kinematic_mesh(&mut lbs);
            solver.write_posed_mesh(&mut vbd);
            let base = sample(&lbs);
            let (a, b, c) = (arc(&sample(&worn)), arc(&base), arc(&sample(&vbd)));
            let mode = drive(b, relaxed, steps);
            println!(
                "{region:?} n={steps} frame={f} relaxed={relaxed} worn={a} lbs={b} vbd={c} worn_delta={} relaxed_delta={} {mode:?}",
                a - b,
                relaxed - b
            );
            match (region, f) {
                (DynamicRegion::Ankle, _) => {
                    assert_eq!(mode, Drive::Taut);
                    assert!(b > a && c > relaxed);
                }
                (_, 28) => {
                    assert_eq!(mode, Drive::Taut);
                    assert!(a > b && b > relaxed);
                }
                (_, 54) => {
                    assert_eq!(mode, Drive::NeedsSelfContact);
                    assert!(c < relaxed);
                }
                _ => {
                    assert!(c > relaxed);
                    assert_eq!(mode, Drive::Single);
                    let model = shell(&uv, scale);
                    assert!((model.chart_area_m2() - relaxed * 0.1 * scale.x).abs() < 1e-12);
                    records.push(solve(&model, &base, relaxed));
                }
            }
        }
        solver.reset();
    }
    if region == DynamicRegion::Knee {
        assert_eq!(records.len(), 3);
        for (a, b) in records[1].into_iter().zip(records[2]) {
            assert!((a - b).abs() / b < 0.05);
        }
    }
}

fn shell(uv: &[DVec2], scale: DVec2) -> ReferenceShell {
    let chart: Vec<_> = uv.iter().map(|&p| p * scale).collect();
    let rest: Vec<_> = chart.iter().map(|p| p.extend(0.)).collect();
    let mut faces = Vec::new();
    for a in 0..chart.len() - COLS {
        if a % COLS != COLS - 1 {
            faces.extend([[a, a + 1, a + COLS + 1], [a, a + COLS + 1, a + COLS]]);
        }
    }
    let diag = |a, b, c| [[a, 0., 0.], [0., b, 0.], [0., 0., c]];
    ReferenceShell::new(
        &chart,
        &faces,
        &rest,
        ShellMaterial::new(diag(44., 67., 22.), diag(1e-5, 4e-5, 8e-6)).unwrap(),
    )
    .unwrap()
}

// Project each flank onto the monotone cone with fixed endpoints (PAVA).
fn flank(x: &mut [f64], peak: f64) {
    let mut blocks: Vec<(f64, usize)> = Vec::new();
    for &v in x.iter() {
        blocks.push((v, 1));
        while blocks.len() > 1 {
            let n = blocks.len();
            let (a, i) = blocks[n - 2];
            let (b, j) = blocks[n - 1];
            if a / i as f64 <= b / j as f64 {
                break;
            }
            blocks.pop();
            blocks[n - 2] = (a + b, i + j);
        }
    }
    let mut start = 0;
    for (sum, count) in blocks {
        x[start..start + count].fill((sum / count as f64).clamp(0., peak));
        start += count;
    }
}

fn trial(h: &[f64], g: &[f64], step: f64) -> Vec<f64> {
    let m = h.len() / 2;
    let end = h.len() - 1;
    let mut next = h.to_vec();
    for i in 1..end {
        if i != m {
            next[i] -= step * g[i];
        }
    }
    flank(&mut next[1..m], h[m]);
    next[m + 1..end].reverse();
    flank(&mut next[m + 1..end], h[m]);
    next[m + 1..end].reverse();
    next
}

fn solve(shell: &ReferenceShell, base: &[DVec3], relaxed: f64) -> [f64; 3] {
    let n = base.len() / COLS;
    assert_eq!(drive(arc(base), relaxed, n - 1), Drive::Single);
    let end = (n - 1) * COLS;
    // Fixture posterior direction, fixed across the whole curved patch.
    let axial = base[end + CENTER] - base[CENTER];
    let across = base[COLS - 1] - base[0] + base[end + COLS - 1] - base[end];
    let mut normal = across.cross(axial).normalize();
    if normal.z > 0. {
        normal = -normal;
    }
    // Degree-eight Bernstein basis. Unimodal coefficients give at most
    // one sign change in the derivative. The actual peak can move.
    const M: usize = 9;
    let basis: Vec<_> = (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            let mut row = [0.; M];
            row[0] = 1.;
            for degree in 1..M {
                for j in (1..=degree).rev() {
                    row[j] = row[j] * (1. - t) + row[j - 1] * t;
                }
                row[0] *= 1. - t;
            }
            row
        })
        .collect();
    let heights = |h: &[f64]| {
        basis
            .iter()
            .map(|b| b.iter().zip(h).map(|(a, x)| a * x).sum::<f64>())
            .collect::<Vec<_>>()
    };
    let lift = |h: &[f64], k: f64| {
        let y = heights(h);
        base.iter()
            .enumerate()
            .map(|(i, &p)| p + normal * (y[i / COLS] * k))
            .collect::<Vec<_>>()
    };
    let reduce = |v: &[f64]| {
        (0..M)
            .map(|j| basis.iter().zip(v).map(|(row, x)| row[j] * x).sum::<f64>())
            .collect::<Vec<_>>()
    };
    // Arc along a ray is convex and starts strictly below relaxed.
    // Scale each trial to the unique positive crossing.
    let project = |h: &mut [f64]| {
        let mut lo = 0.;
        let mut hi = 1.;
        while arc(&lift(h, hi)) < relaxed {
            hi *= 2.;
            assert!(hi < 1e8);
        }
        for _ in 0..48 {
            let mid = (lo + hi) * 0.5;
            if arc(&lift(h, mid)) < relaxed {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        for v in h {
            *v *= hi;
        }
    };
    let mut h = vec![0.; M];
    h[M / 2] = 1e-6;
    project(&mut h);
    let mut step = 0.001;
    for iter in 0..3000 {
        let x = lift(&h, 1.);
        let eval = shell.evaluate(&x).unwrap();
        let e = eval.energy.total_j();
        let forces: Vec<_> = eval
            .gradient_n
            .as_chunks::<COLS>().0.iter()
            .map(|row| row.iter().sum::<DVec3>().dot(normal))
            .collect();
        let mut da = vec![0.; n];
        for i in 1..n {
            let j = i * COLS + CENTER;
            let dl = (x[j] - x[j - COLS]).normalize().dot(normal);
            da[i] += dl;
            da[i - 1] -= dl;
        }
        let mut g = reduce(&forces);
        let da = reduce(&da);
        let dot = |v: &[f64]| v.iter().zip(&h).map(|(a, b)| a * b).sum::<f64>();
        // Differentiate the implicit arc projection at unit scale.
        assert!(dot(&da) > 0.);
        let lambda = dot(&g) / dot(&da);

        for i in 1..M - 1 {
            g[i] -= lambda * da[i];
        }
        let residual = trial(&h, &g, 1e-4)
            .iter()
            .zip(&h)
            .map(|(x, y)| (x - y).abs() / 1e-4)
            .fold(0., f64::max);
        if iter == 0 {
            for i in [1, 3, 6] {
                let energy = |d: f64| {
                    let mut test = h.clone();
                    test[i] += d;
                    project(&mut test);
                    shell.energy(&lift(&test, 1.)).unwrap().total_j()
                };
                let fd = (energy(1e-7) - energy(-1e-7)) / 2e-7;
                assert!((fd - g[i]).abs() < 1e-8 + 1e-5 * fd.abs());
            }
        }
        if residual < 1e-7 {
            assert!(iter > 0 && e < shell.energy(base).unwrap().total_j());
            assert!((arc(&x) - relaxed).abs() < 1e-12);
            assert_eq!(&x[..COLS], &base[..COLS]);
            assert_eq!(&x[end..], &base[end..]);
            // Measure only reconstructed 3D positions relative to same-pose LBS.
            let y: Vec<_> = x
                .iter()
                .zip(base)
                .skip(CENTER)
                .step_by(COLS)
                .map(|(p, q)| (*p - *q).dot(normal))
                .collect();
            let peak = (0..n).max_by(|&i, &j| y[i].total_cmp(&y[j])).unwrap();
            assert!(y[..=peak].windows(2).all(|p| p[0] <= p[1]));
            assert!(y[peak..].windows(2).all(|p| p[0] >= p[1]));
            let half = y[peak] * 0.5;
            let crossings: Vec<_> = y
                .windows(2)
                .enumerate()
                .filter(|(_, p)| (p[0] < half) != (p[1] < half))
                .map(|(i, p)| i as f64 + (half - p[0]) / (p[1] - p[0]))
                .collect();
            assert_eq!(crossings.len(), 2);
            let width = (crossings[1] - crossings[0]) * relaxed / (n - 1) as f64;
            assert!(width > 4. * relaxed / (n - 1) as f64);
            println!(
                "iterations={iter} residual_N={residual} E_J={e} base_J={} arc_m={} amplitude_m={} width_m={width} profile_m={y:?}",
                shell.energy(base).unwrap().total_j(),
                arc(&x),
                y[peak]
            );
            return [e, y[peak], width];
        }
        loop {
            let mut next = trial(&h, &g, step);
            project(&mut next);
            if shell.energy(&lift(&next, 1.)).unwrap().total_j() < e {
                h = next;
                step *= 1.3;
                break;
            }
            step *= 0.5;
            assert!(step > 1e-14);
        }
    }
    panic!("no constrained convergence");
}

#[path = "knee_section/continuation.rs"]
mod continuation;
