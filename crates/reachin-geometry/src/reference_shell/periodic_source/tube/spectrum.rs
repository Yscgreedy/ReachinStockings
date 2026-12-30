//! Single-piece #258 diagnostic. No shared shell/contact code changes.
use super::*;
use crate::periodic_wrinkle::{PeriodicStrip, periodic_spectrum};

fn scales(cotton: bool) -> (f64, f64, f64) {
    if cotton {
        (75. / R.powi(2), 130., 1.2e-4)
    } else {
        (44. / R.powi(2), 67., 4e-5)
    }
}

// Discrete positive Laplacian eigenvalue on the reference interval.
fn mu(n: usize, m: usize) -> f64 {
    (2. * n as f64 / L * (TAU * m as f64 / (4. * n as f64)).sin()).powi(2)
}

#[test]
#[ignore = "Release spectrum"]
fn spectrum() {
    spectrum_for(Tube::new);
}
pub(super) fn spectrum_for(build: fn(usize, bool) -> Tube) {
    for cotton in [false, true] {
        let (k, c, b) = scales(cotton);
        for scale in [1, 2, 4] {
            let t = build(scale, cotton);
            let n = t.ny;
            let oracle = periodic_spectrum(PeriodicStrip {
                length_m: 2. * L,
                nodes: 2 * n,
                bending_nm: b,
                foundation_n_per_m3: k,
            })
            .unwrap();
            let critical = oracle.continuum_critical_compression_n_per_m;
            println!(
                "oracle cotton={cotton} n={n} lambda={} load={critical} m={:?}",
                oracle.continuum_preferred_wavelength_m, oracle.critical_cycles
            );
            for h in [L, L * (1. - 2. * critical / c).sqrt(), 0.22, 0.16, 0.1] {
                let flat = t.shell.energy(&t.points(h, &vec![0.; n - 1])).unwrap();
                let load = 0.5 * c * (1. - (h / L).powi(2));
                assert!((flat.mean_membrane_resultant_n_per_m.y + load).abs() < 1e-8);
                let mut best = (f64::INFINITY, 0);
                let mut first = (f64::INFINITY, 0);
                let mut unstable = 0;
                for m in 1..n {
                    let w = mu(n, m);
                    let rayleigh = |amp: f64| {
                        let energy = |a: f64| {
                            let r: Vec<_> = (1..n).map(|j| a * t.basis(j, m)).collect();
                            t.shell.energy(&t.points(h, &r)).unwrap()
                        };
                        let p = energy(amp);
                        let q = energy(-amp);
                        let norm = 2. / (TAU * R * L * amp.powi(2));
                        (
                            (p.membrane_j + q.membrane_j - 2. * flat.membrane_j) * norm,
                            (p.bending_j + q.bending_j - 2. * flat.bending_j) * norm,
                        )
                    };
                    let (mem, bend) = rayleigh(1e-6);
                    let sum = mem + bend;
                    if sum < best.0 {
                        best = (sum, m);
                    }
                    let equiv = sum / w + load;
                    if equiv < first.0 {
                        first = (equiv, m);
                    }
                    if sum < 0. {
                        unstable += 1;
                    }
                    if [8, 10, 16, n / 2, n - 1].contains(&m) {
                        let (mem2, bend2) = rayleigh(0.5e-6);
                        assert!(
                            (mem2 - mem).abs() + (bend2 - bend).abs()
                                < 0.001 * (k + load * w + b * w * w)
                        );
                    }
                    println!(
                        "ray cotton={cotton} n={n} H={h} m={m} mem={mem} bend={bend} target_mem={} target_bend={} ratio={} total={sum}",
                        k - load * w,
                        b * w * w,
                        bend / (b * w * w)
                    );
                }
                println!(
                    "summary cotton={cotton} n={n} H={h} load={load} unstable={unstable} min={} mode={} eq_load={} eq_mode={}",
                    best.0, best.1, first.0, first.1
                );
            }
        }
    }
}

// SPD full-rank inverse scale. All n-1 coefficients participate, including
// the highest modes. Signed geometric stiffness replaced by its magnitude.
fn inverse(t: &Tube, cotton: bool, h: f64) -> Vec<Vec<f64>> {
    let n = t.ny;
    let (k, c, b) = scales(cotton);
    let load = 0.5 * c * (1. - (h / L).powi(2));
    let mut mat = vec![vec![0.; n - 1]; n - 1];
    for m in 1..n {
        let w = mu(n, m);
        let weight = 4. / (TAU * R * L * (k + load * w + b * w * w));
        let v: Vec<_> = (1..n).map(|j| t.basis(j, m)).collect();
        for (i, row) in mat.iter_mut().enumerate() {
            for (j, z) in row.iter_mut().enumerate() {
                *z += v[i] * weight * v[j];
            }
        }
    }
    mat
}

// Independent central differences of the full ring gradient. Return the
// smallest unpivoted Cholesky pivot, stopping on loss of definiteness.
fn pivot(t: &Tube, h: f64, x: &[f64]) -> f64 {
    let eps = 1e-8;
    let mut a = x.to_vec();
    let mut rows = Vec::new();
    for i in 0..x.len() {
        a[i] = x[i] + eps;
        let p = t.eval(h, &a).1;
        a[i] = x[i] - eps;
        let q = t.eval(h, &a).1;
        a[i] = x[i];
        rows.push(
            p.iter()
                .zip(q)
                .map(|(u, v)| (u - v) / (2. * eps))
                .collect::<Vec<_>>(),
        );
    }
    let mut min = f64::INFINITY;
    for i in 0..x.len() {
        for j in 0..=i {
            let z = 0.5 * (rows[i][j] + rows[j][i]) - dot(&rows[i][..j], &rows[j][..j]);
            rows[i][j] = if i == j {
                if z <= 0. {
                    return z;
                }
                min = min.min(z);
                z.sqrt()
            } else {
                z / rows[j][j]
            };
        }
    }
    min
}

fn seed(n: usize) -> Vec<f64> {
    // Fixed 1 micron-scale material field across all meshes. No dependence
    // on j other than through the position s=j L/n.
    (1..n)
        .map(|j| {
            let s = L * j as f64 / n as f64;
            1e-6 * (TAU * 0.5 * s / L).sin()
                * ((-(s - 0.091).powi(2) / 0.00031).exp()
                    - 0.77 * (-(s - 0.217).powi(2) / 0.00049).exp())
        })
        .collect()
}

#[test]
#[ignore = "Release basin and CCD audit"]
fn basins() {
    basins_for(Tube::new, false);
}
pub(super) fn basins_for(build: fn(usize, bool) -> Tube, regular: bool) {
    for cotton in [false, true] {
        for scale in [1, 2, 4] {
            let t = build(scale, cotton);
            let n = t.ny;
            for h in [0.22, 0.16, 0.1] {
                let mut solved = 0;
                for init in ["grid", "physical", "spd"] {
                    let (x, it) = if init == "grid" {
                        match t.try_solve(h, n - 1) {
                            Ok(state) => state,
                            Err((reason, it, r)) => {
                                println!(
                                    "reject cotton={cotton} n={n} H={h} init={init} reason={reason} iter={it} abs_displacement={r}"
                                );
                                // Only the independently observed budget exhaustion is an
                                // admissible negative control. No stationary state is issued.
                                assert!(
                                    regular
                                        && cotton
                                        && n == 128
                                        && h == 0.1
                                        && reason == "iterations"
                                        && it == 800
                                );
                                continue;
                            }
                        }
                    } else {
                        let mut inv = vec![vec![0.; n - 1]; n - 1];
                        for (i, row) in inv.iter_mut().enumerate() {
                            row[i] = 0.0005;
                        }
                        if init == "spd" {
                            inv = inverse(&t, cotton, h);
                        }
                        match t.solve_from(h, seed(n), inv) {
                            Ok(state) => state,
                            Err((reason, it, r)) => {
                                println!(
                                    "reject cotton={cotton} n={n} H={h} init={init} reason={reason} iter={it} abs_displacement={r}"
                                );
                                assert!(
                                    init == "spd"
                                        && !cotton
                                        && h == 0.1
                                        && reason == "no_descent"
                                        && (r - 0.024).abs() < 1e-10
                                );
                                continue;
                            }
                        }
                    };
                    let p = t.points(h, &x);
                    let energy = t.shell.energy(&p).unwrap();
                    let g = t.eval(h, &x).1.iter().map(|v| v.abs()).fold(0., f64::max);
                    let mut r = vec![0.];
                    r.extend_from_slice(&x);
                    r.push(0.);
                    let dz = h / n as f64;
                    let arc: f64 = r.windows(2).map(|a| dz.hypot(a[1] - a[0])).sum();
                    let actual: f64 = p
                        .iter()
                        .step_by(t.nx)
                        .zip(p.iter().step_by(t.nx).skip(1))
                        .map(|(a, b)| a.distance(*b))
                        .sum();
                    assert!(((L - arc) + (actual - h) - (L - h)).abs() < 1e-10);
                    let indices: Vec<_> = r
                        .windows(3)
                        .enumerate()
                        .filter_map(|(i, v)| (v[1] > v[0] && v[1] > v[2]).then_some(i + 1))
                        .collect();
                    let peaks = indices.len();
                    assert!(peaks >= 2 && g < 1e-6);
                    let pitch = dz * (indices[peaks - 1] - indices[0]) as f64 / (peaks - 1) as f64;
                    let min_pitch =
                        dz * indices.windows(2).map(|w| w[1] - w[0]).min().unwrap() as f64;
                    assert!(min_pitch > 2. * t.half);
                    assert!(energy.total_j() < t.eval(h, &vec![0.; n - 1]).0);
                    let range =
                        r.iter().copied().fold(0., f64::max) - r.iter().copied().fold(0., f64::min);
                    let kh = screen(&r, dz, t.half).unwrap();
                    assert!(2. * t.half / dz <= 0.8);
                    let ch = pivot(&t, h, &x);
                    assert!(ch.is_finite() && ch > 0.);
                    let report = certify(&t.faces(&p));
                    println!(
                        "basin cotton={cotton} n={n} H={h} init={init} iter={it} mem={} bend={} E={} peaks={peaks} pitch={pitch} min_pitch={min_pitch} arc={arc} range={range} g={g} pivot={ch} kh={kh} CCD={:?} pairs={}",
                        energy.membrane_j,
                        energy.bending_j,
                        energy.total_j(),
                        report.verdict,
                        report.candidates.len()
                    );
                    assert_eq!(report.verdict, Verdict::CertifiedClear);
                    solved += 1;
                }
                assert!(solved >= 2);
            }
        }
    }
}

// Explicit counterexample test, never used as a solver or initializer.
// Alternate iso-length segments by integral half-periods. The second
// difference proxy captures tangent reversal at each turn, independently
// of the QR fit. It is not added to the objective.
#[test]
#[ignore = "Release aliasing control"]
fn alternating_control() {
    for cotton in [false, true] {
        for scale in [1, 2, 4] {
            let t = Tube::new(scale, cotton);
            let n = t.ny;
            let h = 0.1;
            let ds = L / n as f64;
            let dz = h / n as f64;
            let a = (ds * ds - dz * dz).sqrt();
            // Alternate signs symmetrically; keep clamped radii.
            let mut r = vec![0.];
            r.extend((1..n).map(|j| if j % 2 == 1 { a / 2. } else { -a / 2. }));
            r.push(0.);
            let p = t.points(h, &r[1..n]);
            let e = t.shell.energy(&p).unwrap();
            let b = scales(cotton).2;
            let mut proxy = 0.;
            for w in r.windows(3) {
                let tangent = DVec2::new((w[2] - w[0]) * 0.5, dz).normalize();
                let second = (w[0] - 2. * w[1] + w[2]) / ds.powi(2);
                proxy += 0.5 * b * TAU * R * ds * (tangent.y * second).powi(2);
            }
            let arc: f64 = r.windows(2).map(|w| dz.hypot(w[1] - w[0])).sum();
            assert!((arc - ((n - 2) as f64 * ds + 2. * dz.hypot(0.5 * a))).abs() < 1e-12);
            let kh = screen(&r, dz, t.half).unwrap();
            assert!(2. * t.half / dz <= 0.8);
            let report = certify(&t.faces(&p));
            assert_eq!(report.verdict, Verdict::CertifiedClear);
            println!(
                "alternating cotton={cotton} n={n} arc={arc} kh={kh} mem={} bend={} proxy={proxy} ratio={} pairs={}",
                e.membrane_j,
                e.bending_j,
                e.bending_j / proxy,
                report.candidates.len()
            );
        }
    }
}

// Group the actual axial second-derivative weights by material ring.
// The scalar transfer excludes rotation of the radial direction around
// the tube. The full finite-amplitude and Rayleigh tests include it.
#[test]
fn axial_transfer() {
    for scale in [1, 2, 4] {
        let t = Tube::new(scale, false);
        let ds = L / t.ny as f64;
        for s in &t.shell.stencils {
            let j = s.center / t.nx;
            if j < 2 || j > t.ny - 2 {
                continue;
            }
            let mut w = [0.; 5];
            for (node, q) in &s.weights {
                let a = q[3] * ds * ds;
                w[node / t.nx + 2 - j] += a;
                w[2] -= a;
            }
            for (v, p) in w.iter().zip([3., 1., -8., 1., 3.]) {
                assert!((v - p / 13.).abs() < 1e-11);
            }
            let alt = dot(&w, &[1., -1., 1., -1., 1.]);
            assert!((alt / (-4.) - 1. / 13.).abs() < 1e-11);
        }
    }
}
