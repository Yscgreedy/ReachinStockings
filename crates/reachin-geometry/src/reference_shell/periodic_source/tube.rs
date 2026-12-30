//! Opt-in static #258 experiment. Each target starts at the same cylinder.
//! All lengths in m. The fixture imposes uniform axial pitch, radial degrees of freedom
//! between rigid end rings, zero twist, no body, fixed uncompressed gauge.
//! Only accepted endpoints are states. Optimization iterates are scratch.
use super::tests::{TestInput, material, tube_fixture};
use super::*;
use crate::continuous_contact::{Face, Id, Surface, Verdict, certify};
use std::f64::consts::TAU;

const R: f64 = 0.03;
const L: f64 = 0.30;

struct Tube {
    input: TestInput,
    shell: ReferenceShell,
    nx: usize,
    ny: usize,
    half: f64,
}

fn dot(x: &[f64], y: &[f64]) -> f64 {
    x.iter().zip(y).map(|(a, b)| a * b).sum()
}

impl Tube {
    fn new(scale: usize, cotton: bool) -> Self {
        let (nx, ny) = (8 * scale, 32 * scale);
        let (rho, half, b) = if cotton {
            (0.18, 0.00030, 3.)
        } else {
            (0.05, 0.000075, 1.)
        };
        let input = tube_fixture(nx, ny, TAU * R, L, rho);
        let mut mat = material();
        if cotton {
            mat = ShellMaterial::new(
                [[75., 0., 0.], [0., 130., 0.], [0., 0., 35.]],
                [[b * 1e-5, 0., 0.], [0., b * 4e-5, 0.], [0., 0., b * 8e-6]],
            )
            .unwrap();
        }
        let shell = input.build_with(mat).unwrap().0;
        assert!((shell.chart_area_m2() / (TAU * R * L) - 1.).abs() < 1e-10);
        assert!(
            (input.masses.iter().map(|m| m.mass_kg).sum::<f64>() / (rho * TAU * R * L) - 1.).abs()
                < 1e-10
        );
        assert_eq!(shell.energy(&input.bind).unwrap().total_j(), 0.);
        Self {
            input,
            shell,
            nx,
            ny,
            half,
        }
    }

    fn points(&self, h: f64, x: &[f64]) -> Vec<DVec3> {
        assert_eq!(x.len(), self.ny - 1);
        self.input
            .bind
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let j = i / self.nx;
                let scale = if j == 0 || j == self.ny {
                    1.
                } else {
                    1. + x[j - 1] / R
                };
                DVec3::new(p.x * scale, p.y * scale, h * j as f64 / self.ny as f64)
            })
            .collect()
    }

    fn basis(&self, j: usize, i: usize) -> f64 {
        (TAU * 0.5 * (i * j) as f64 / self.ny as f64).sin()
    }
    fn radii(&self, a: &[f64]) -> Vec<f64> {
        if a.len() == self.ny - 1 {
            return a.to_vec();
        }
        (1..self.ny)
            .map(|j| {
                a.iter()
                    .enumerate()
                    .map(|(i, v)| v * self.basis(j, i + 1))
                    .sum()
            })
            .collect()
    }
    fn eval(&self, h: f64, a: &[f64]) -> (f64, Vec<f64>) {
        let r = self.radii(a);
        let x = &r;
        let e = self.shell.evaluate(&self.points(h, x)).unwrap();
        let g: Vec<f64> = (1..self.ny)
            .map(|j| {
                (j * self.nx..(j + 1) * self.nx)
                    .map(|i| {
                        let p = self.input.bind[i];
                        DVec3::new(p.x, p.y, 0.).dot(e.gradient_n[i]) / R
                    })
                    .sum()
            })
            .collect();
        if a.len() == self.ny - 1 {
            return (e.energy.total_j(), g);
        }
        (
            e.energy.total_j(),
            (1..=a.len())
                .map(|i| {
                    g.iter()
                        .enumerate()
                        .map(|(j, v)| v * self.basis(j + 1, i))
                        .sum()
                })
                .collect(),
        )
    }

    // Inverse BFGS with a backtracking Armijo search. The perturbation has
    // no wavelength input. Neither the gradient nor the merit uses peak counts.
    fn solve(&self, h: f64, n: usize) -> (Vec<f64>, usize) {
        self.try_solve(h, n).expect("original initialization")
    }

    fn try_solve(&self, h: f64, n: usize) -> Result<(Vec<f64>, usize), (&'static str, usize, f64)> {
        let x: Vec<_> = (1..=n)
            .map(|i| 1e-6 * ((i * i + 3 * i) as f64).sin())
            .collect();

        let mut inv = vec![vec![0.; n]; n];
        for (i, row) in inv.iter_mut().enumerate() {
            row[i] = if n == self.ny - 1 { 0.0005 } else { 0.00001 };
        }
        self.solve_from(h, x, inv)
    }

    fn solve_from(
        &self,
        h: f64,
        mut x: Vec<f64>,
        mut inv: Vec<Vec<f64>>,
    ) -> Result<(Vec<f64>, usize), (&'static str, usize, f64)> {
        let n = x.len();
        let (mut e, mut g) = self.eval(h, &x);
        for k in 0..800 {
            if g.iter()
                .all(|v| v.abs() < if n == self.ny - 1 { 1e-6 } else { 1e-5 })
            {
                return Ok((x, k));
            }
            let p: Vec<_> = inv.iter().map(|row| -dot(row, &g)).collect();
            let slope = dot(&p, &g);
            assert!(slope < 0.);
            let (z, f, q) = (0..50)
                .find_map(|i| {
                    let a = 0.5_f64.powi(i);
                    let z: Vec<_> = x.iter().zip(&p).map(|(u, v)| u + a * v).collect();
                    if self.radii(&z).iter().any(|u| u.abs() >= 0.024) {
                        return None;
                    }
                    let (f, q) = self.eval(h, &z);
                    (f <= e + 1e-4 * a * slope).then_some((z, f, q))
                })
                .ok_or_else(|| {
                    (
                        "no_descent",
                        k,
                        self.radii(&x).iter().map(|v| v.abs()).fold(0., f64::max),
                    )
                })?;
            let s: Vec<_> = z.iter().zip(&x).map(|(u, v)| u - v).collect();
            let y: Vec<_> = q.iter().zip(&g).map(|(u, v)| u - v).collect();
            let ys = dot(&y, &s);
            if ys > 1e-20 {
                let w: Vec<_> = inv.iter().map(|row| dot(row, &y)).collect();
                let c = 1. + dot(&y, &w) / ys;
                for (i, row) in inv.iter_mut().enumerate() {
                    for (j, v) in row.iter_mut().enumerate() {
                        *v += (c * s[i] * s[j] - s[i] * w[j] - w[i] * s[j]) / ys;
                    }
                }
            }
            (x, e, g) = (z, f, q);
        }
        Err((
            "iterations",
            800,
            self.radii(&x).iter().map(|v| v.abs()).fold(0., f64::max),
        ))
    }

    fn faces(&self, end: &[DVec3]) -> Vec<Face> {
        self.input
            .faces
            .iter()
            .map(|f| {
                let ids = f.dense_vertices;
                Face {
                    id: Id {
                        piece_id: 1,
                        primitive_id: f.stable_id,
                    },
                    surface: Surface::Cloth,
                    physical_vertex_id: ids,
                    start: ids.map(|i| self.input.bind[i as usize]),
                    end: ids.map(|i| end[i as usize]),
                    hard_m: self.half,
                    activation_m: self.half,
                }
            })
            .collect()
    }
}

#[test]
#[ignore = "full Release tube matrix"]
fn accumulation() {
    for filtered in [false, true] {
        for scale in [1, 2, 4] {
            for cotton in [false, true] {
                let t = Tube::new(scale, cotton);
                for h in [0.22, 0.16, 0.10] {
                    let now = std::time::Instant::now();
                    let modes = if filtered { 16 } else { t.ny - 1 };
                    let (x, k) = t.solve(h, modes);
                    let (e, g) = t.eval(h, &x);
                    let flat = t.eval(h, &vec![0.; x.len()]).0;
                    let dz = h / t.ny as f64;
                    let r: Vec<_> = std::iter::once(0.).chain(t.radii(&x)).chain([0.]).collect();
                    let arc: f64 = r.windows(2).map(|w| dz.hypot(w[1] - w[0])).sum();
                    let peaks: Vec<_> = r
                        .windows(3)
                        .enumerate()
                        .filter_map(|(i, w)| (w[1] > w[0] && w[1] > w[2]).then_some(i + 1))
                        .collect();
                    let amp =
                        r.iter().copied().fold(0., f64::max) - r.iter().copied().fold(0., f64::min);

                    assert!(e < flat && peaks.len() >= 2);
                    let p = t.points(h, &r[1..r.len() - 1]);
                    let measured: f64 = p
                        .iter()
                        .step_by(t.nx)
                        .zip(p.iter().step_by(t.nx).skip(1))
                        .map(|(a, b)| a.distance(*b))
                        .sum();
                    assert!(((L - arc) + (measured - h) - (L - h)).abs() < 1e-10);
                    assert!(2. * t.half / dz <= 0.8);
                    let curvature = screen(&r, dz, t.half).unwrap();
                    let report = certify(&t.faces(&p));
                    assert_eq!(report.verdict, Verdict::CertifiedClear);
                    let pitch =
                        dz * (peaks.last().unwrap() - peaks[0]) as f64 / (peaks.len() - 1) as f64;
                    let min_pitch =
                        dz * peaks.windows(2).map(|p| p[1] - p[0]).min().unwrap() as f64;
                    assert!(min_pitch > 2. * t.half);
                    let residual = g.iter().map(|v| v.abs()).fold(0., f64::max);
                    let count = peaks.len();
                    let bytes = report.candidates.capacity()
                        * std::mem::size_of::<crate::continuous_contact::Candidate>();
                    eprintln!(
                        "filtered={filtered} scale={scale} cotton={cotton} H={h} iterations={k} E={e} flat={flat} residual={residual} arc={arc} compressed={} stored={} range={amp} peaks={count} pitch={pitch} min_pitch={min_pitch} kh={curvature} CCD={:?} pairs={} proofs={} candidate_bytes={bytes} elapsed={:?}",
                        L - arc,
                        arc - h,
                        report.verdict,
                        report.candidates.len(),
                        report.certificates,
                        now.elapsed()
                    );
                }
            }
        }
    }
}

// Screen the discrete tangent jump per dual meridian length, and the
// hoop curvature. For the whole linear sweep |delta tangent| <= 2 and
// every segment length >= min(h,L)/ny, independently of radial slope.
fn screen(r: &[f64], dz: f64, half: f64) -> Option<f64> {
    let mut worst: f64 = 0.;
    for &x in r {
        if !x.is_finite() || x.abs() >= 0.024 {
            return None;
        }
        worst = worst.max(half / (R + x));
    }
    for w in r.windows(3) {
        let a = DVec2::new(w[1] - w[0], dz);
        let b = DVec2::new(w[2] - w[1], dz);
        worst = worst
            .max(2. * half * (a.normalize() - b.normalize()).length() / (a.length() + b.length()));
    }
    (worst <= 0.8).then_some(worst)
}

#[test]
fn controls() {
    let t = Tube::new(2, true);
    let h = 0.16;
    let dz = h / t.ny as f64;
    for folds in [6, 8] {
        // Independent analytic positive control. |r''| <= A (2 pi n/h)^2.
        let a = 0.004;
        assert!(a * (TAU * folds as f64 / h).powi(2) * t.half < 0.8);
        let r: Vec<_> = (0..=t.ny)
            .map(|j| a * (TAU * (folds * j) as f64 / t.ny as f64).sin())
            .collect();
        assert!(screen(&r, dz, t.half).is_some());
        let p = t.points(h, &r[1..t.ny]);
        assert_eq!(certify(&t.faces(&p)).verdict, Verdict::CertifiedClear);
    }
    assert!(screen(&[0., 0.0004, 0.], 0.0001, t.half).is_none());
    let mut bad = t.faces(&t.input.bind);
    bad[0].physical_vertex_id[0] = bad[0].physical_vertex_id[1];
    assert_eq!(certify(&bad).verdict, Verdict::Unknown);
    // Endpoint-equivalent rigid half-turn collapses the swept rings at t=1/2.
    let end: Vec<_> = t
        .input
        .bind
        .iter()
        .map(|v| DVec3::new(-v.x, -v.y, v.z))
        .collect();
    let mut sweep = t.faces(&end);
    assert_ne!(certify(&sweep).verdict, Verdict::CertifiedClear);
    for f in &mut sweep {
        f.start = f.end;
    }
    assert_eq!(certify(&sweep).verdict, Verdict::CertifiedClear);
    let mut packed = t.faces(&t.points(0.01, &vec![0.; t.ny - 1]));
    for f in &mut packed {
        f.start = f.end;
    }
    assert_ne!(certify(&packed).verdict, Verdict::CertifiedClear);
}

#[test]
fn reduced_gradient() {
    let t = Tube::new(1, false);
    for modes in [16, t.ny - 1] {
        let mut a: Vec<_> = (1..=modes).map(|i| 0.001 * (i as f64).cos()).collect();
        let (_, g) = t.eval(0.16, &a);
        let eps = 1e-8;
        for (i, &v) in g.iter().enumerate() {
            let base = a[i];
            a[i] = base + eps;
            let plus = t.eval(0.16, &a).0;
            a[i] = base - eps;
            let minus = t.eval(0.16, &a).0;
            a[i] = base;
            assert!(((plus - minus) / (2. * eps) - v).abs() < 1e-6 * v.abs().max(1.));
        }
    }
}

mod regular_chart;
mod spectrum;
