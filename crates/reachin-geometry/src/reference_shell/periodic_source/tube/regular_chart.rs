//! Opt-in tensor-product derivatives only for Tube::new's regular chart.
//! Retain the full reference-shell constitutive law, area quadrature, face
//! strains and normal differentiation. Never applied to irregular sources.
use super::*;
use std::collections::BTreeMap;

pub(super) fn regular(scale: usize, cotton: bool) -> Tube {
    let mut t = Tube::new(scale, cotton);
    let (nx, ny) = (t.nx, t.ny);
    let (du, dv) = (TAU * R / nx as f64, L / ny as f64);
    for s in &mut t.shell.stencils {
        let (i, j) = (s.center % nx, s.center / nx);
        let mut w = BTreeMap::<usize, [f64; 5]>::new();
        // Stencil::derivatives already subtracts the center position.
        let mut add = |di: isize, dj: isize, term: usize, value: f64| {
            let u = (i as isize + di).rem_euclid(nx as isize) as usize;
            let v = j.checked_add_signed(dj).unwrap();
            assert!(v <= ny);
            let node = v * nx + u;
            if node != s.center {
                w.entry(node).or_default()[term] += value;
            }
        };
        let axial = if j == 0 || j == ny {
            // One-sided second-order first and second derivatives at open rims.
            let d = if j == 0 { 1 } else { -1 };
            for (step, c) in [(1, -5.), (2, 4.), (3, -1.)] {
                add(0, d * step, 3, c / (dv * dv));
            }
            [
                (0, -1.5 * d as f64),
                (d, 2. * d as f64),
                (2 * d, -0.5 * d as f64),
            ]
        } else {
            for d in [-1, 1] {
                add(0, d, 3, 1. / (dv * dv));
            }
            [(-1, -0.5), (0, 0.), (1, 0.5)]
        };
        for (dj, c) in axial {
            add(0, dj, 1, c / dv);
        }
        for di in [-1, 1] {
            let a = di as f64 / (2. * du);
            add(di, 0, 0, a);
            add(di, 0, 2, 1. / (du * du));
            for (dj, c) in axial {
                add(di, dj, 4, a * c / dv);
            }
        }
        s.weights = w.into_iter().collect();
        let derivatives = s.derivatives(&t.input.bind);
        let (normal, _) = oriented_normal(
            derivatives[0],
            derivatives[1],
            SurfaceSite::Stencil(s.center),
        )
        .unwrap();
        s.rest_curvature = curvature(normal, derivatives);
    }
    let rest = t.shell.evaluate(&t.input.bind).unwrap();
    assert_eq!(rest.energy.total_j(), 0.);
    assert!(rest.gradient_n.iter().all(|v| *v == DVec3::ZERO));
    t
}

#[test]
fn cylinder_patch() {
    for cotton in [false, true] {
        let mut previous = f64::INFINITY;
        for scale in [1, 2, 4] {
            let t = regular(scale, cotton);
            let delta = 0.001;
            let bh = if cotton { 3e-5 } else { 1e-5 };
            let a = TAU / (2. * t.nx as f64);
            let exact = 0.5 * TAU * R * L * bh * (delta / (R * R)).powi(2);
            let p: Vec<_> = t
                .input
                .bind
                .iter()
                .map(|v| *v * DVec3::new(1. + delta / R, 1. + delta / R, 1.))
                .collect();
            let bend = t.shell.energy(&p).unwrap().bending_j;
            let err = (bend / exact - 1.).abs();
            println!(
                "patch cotton={cotton} nx={} bend={bend} continuum={exact} error={err}",
                t.nx
            );
            assert!((bend / exact - (a.sin() / a).powi(4)).abs() < 1e-10);
            assert!(err < previous);
            previous = err;
        }
        assert!(previous < 0.01);
    }
}

#[test]
fn derivative_and_seam() {
    for cotton in [false, true] {
        let t = regular(2, cotton);
        let old = Tube::new(2, cotton);
        let mut p = t.input.bind.clone();
        for (i, x) in p.iter_mut().enumerate() {
            let f = i as f64;
            *x += 0.0002 * DVec3::new(f.sin(), (1.3 * f).cos(), (0.9 * f).sin());
        }
        let eval = t.shell.evaluate(&p).unwrap();
        assert_eq!(
            eval.energy.membrane_j,
            old.shell.energy(&p).unwrap().membrane_j
        );
        // Independent face-only gradient for isolating bending components.
        let mut membrane = vec![DVec3::ZERO; p.len()];
        for face in &t.shell.faces {
            let (u, v) = face.tangents(&p);
            let strain = (metric(u, v) - face.rest_metric) * 0.5;
            let m = t.shell.material.membrane.energy_and_resultant(strain).1 * face.area_m2;
            face.scatter(&mut membrane, m.x * u + m.z * v, m.y * v + m.z * u);
        }
        let eps = 1e-8;
        let mut worst: f64 = 0.;
        for i in [
            0,
            t.nx - 1,
            t.nx * 17,
            t.nx * 19 + 5,
            t.nx * t.ny,
            p.len() - 1,
        ] {
            for k in 0..3 {
                let x = p[i][k];
                p[i][k] = x + eps;
                let plus = t.shell.energy(&p).unwrap();
                p[i][k] = x - eps;
                let minus = t.shell.energy(&p).unwrap();
                p[i][k] = x;
                let g = eval.gradient_n[i][k];
                for (fd, predicted) in [
                    (
                        (plus.bending_j - minus.bending_j) / (2. * eps),
                        g - membrane[i][k],
                    ),
                    ((plus.total_j() - minus.total_j()) / (2. * eps), g),
                ] {
                    worst = worst.max((fd - predicted).abs() / predicted.abs().max(1e-6));
                }
            }
        }
        println!("gradient cotton={cotton} worst={worst}");
        assert!(worst < 1e-4);
        let rotated: Vec<_> = p
            .iter()
            .map(|x| DVec3::new(x.y, x.z, x.x) + DVec3::splat(0.1))
            .collect();
        let moved = t.shell.evaluate(&rotated).unwrap();
        assert!((moved.energy.total_j() / eval.energy.total_j() - 1.).abs() < 1e-10);
        for (g, h) in eval.gradient_n.iter().zip(moved.gradient_n) {
            assert!((DVec3::new(g.y, g.z, g.x) - h).length() < 1e-9);
        }
    }
}

#[test]
#[ignore = "Release regular-chart spectrum"]
fn response() {
    spectrum::spectrum_for(regular);
}

#[test]
#[ignore = "Release regular-chart stationary points and CCD"]
fn stationary() {
    spectrum::basins_for(regular, true);
}

// Smooth manufactured surface of revolution; not an optimization start.
// Integrate the analytical change of second fundamental form independently.
#[test]
fn smooth_meridian() {
    let a = 0.004;
    let k = 2. * TAU / L;
    let stretch = 0.16 / L;
    let samples = 8192;
    for cotton in [false, true] {
        let (bh, ba, cross) = if cotton {
            (3e-5, 1.2e-4, 0.)
        } else {
            (1e-5, 4e-5, 2e-6)
        };
        let exact = (0..samples)
            .map(|j| {
                let s = (j as f64 + 0.5) * L / samples as f64;
                let y = a * (k * s).sin();
                let nr = stretch / stretch.hypot(a * k * (k * s).cos());
                let hoop = 1. / R - (R + y) * nr / R.powi(2);
                let axial = -k * k * y * nr;
                0.5 * (bh * hoop.powi(2) + 2. * cross * hoop * axial + ba * axial.powi(2))
            })
            .sum::<f64>()
            * TAU
            * R
            * L
            / samples as f64;
        let mut previous = f64::INFINITY;
        for scale in [1, 2, 4] {
            let t = regular(scale, cotton);
            let r: Vec<_> = (1..t.ny)
                .map(|j| a * (k * L * j as f64 / t.ny as f64).sin())
                .collect();
            let bend = t
                .shell
                .energy(&t.points(stretch * L, &r))
                .unwrap()
                .bending_j;
            let err = (bend / exact - 1.).abs();
            println!("smooth cotton={cotton} scale={scale} exact={exact} bend={bend} err={err}");
            assert!(err < previous);
            previous = err;
        }
        assert!(previous < 0.01);
    }
}
