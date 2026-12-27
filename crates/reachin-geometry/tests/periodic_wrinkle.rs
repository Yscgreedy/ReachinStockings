use std::f64::consts::TAU;

use glam::{DVec2, DVec3};
use reachin_geometry::periodic_wrinkle::{
    PeriodicSpectrum, PeriodicStrip, SpectrumError, periodic_spectrum,
};
use reachin_geometry::reference_shell::{ReferenceShell, ShellMaterial};

const LENGTH_M: f64 = 0.2;
const BASE_BENDING_NM: f64 = 1e-5;
const BASE_WAVELENGTH_M: f64 = 0.025;

fn fixture(nodes: usize, bending_factor: f64) -> PeriodicStrip {
    PeriodicStrip {
        length_m: LENGTH_M,
        nodes,
        bending_nm: BASE_BENDING_NM * bending_factor,
        foundation_n_per_m3: BASE_BENDING_NM * (TAU / BASE_WAVELENGTH_M).powi(4),
    }
}

fn relative(actual: f64, expected: f64) -> f64 {
    (actual - expected).abs() / expected.abs()
}

#[test]
fn whole_spectrum_selects_wavelength_and_refines() {
    let mut diagnostics = [[0.0; 3]; 2];
    let mut preferred = [0.0; 2];
    for (case, factor) in [1.0_f64, 16.0].into_iter().enumerate() {
        let expected_cycles = if factor == 1.0 { 8 } else { 4 };
        let expected_wavelength = BASE_WAVELENGTH_M * factor.powf(0.25);
        for (level, nodes) in [64, 128, 256].into_iter().enumerate() {
            let strip = fixture(nodes, factor);
            let spectrum = periodic_spectrum(strip).unwrap();
            assert_eq!(
                spectrum
                    .modes
                    .iter()
                    .map(|mode| mode.multiplicity)
                    .sum::<usize>(),
                nodes - 1
            );
            assert_eq!(spectrum.critical_cycles, vec![expected_cycles]);
            assert!(spectrum.critical_modes_resolved());
            let selected = spectrum.modes[expected_cycles - 1];
            preferred[case] = selected.wavelength_m;
            assert!(relative(selected.wavelength_m, expected_wavelength) < 1e-13);
            assert!(
                relative(
                    spectrum.continuum_preferred_wavelength_m,
                    expected_wavelength
                ) < 1e-13
            );
            let expected_load = 2.0 * (strip.bending_nm * strip.foundation_n_per_m3).sqrt();
            assert!(
                relative(
                    spectrum.continuum_critical_compression_n_per_m,
                    expected_load
                ) < 1e-13
            );
            diagnostics[case][level] =
                relative(spectrum.critical_compression_n_per_m, expected_load);
        }
        assert!(diagnostics[case][2] < diagnostics[case][1]);
        assert!(diagnostics[case][1] < diagnostics[case][0]);
        assert!(diagnostics[case][2] < 0.001);
    }
    assert!(relative(preferred[1] / preferred[0], 2.0) < 1e-14);
    println!(
        "critical compression error 64/128/256, B and 16 B: {diagnostics:?}; wavelengths {preferred:?} m"
    );
}

fn forward(values: &[f64], h: f64) -> Vec<f64> {
    (0..values.len())
        .map(|i| (values[(i + 1) % values.len()] - values[i]) / h)
        .collect()
}

fn second(values: &[f64], h: f64) -> Vec<f64> {
    let n = values.len();
    (0..n)
        .map(|i| (values[(i + n - 1) % n] - 2.0 * values[i] + values[(i + 1) % n]) / (h * h))
        .collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// Build the discrete second-variation forms on a basis independent of the
// production Fourier diagonalization: e_i - e_last spans the mean-zero space.
fn assembled_spectrum(strip: PeriodicStrip) -> Vec<f64> {
    let n = strip.nodes - 1;
    let h = strip.length_m / strip.nodes as f64;
    let basis: Vec<_> = (0..n)
        .map(|i| {
            let mut v = vec![0.0; strip.nodes];
            v[i] = 1.0;
            v[n] = -1.0;
            (forward(&v, h), second(&v, h), v)
        })
        .collect();
    let mut elastic = vec![vec![0.0; n]; n];
    let mut geometric = elastic.clone();
    for i in 0..n {
        for j in 0..n {
            let (d1, d2, v) = &basis[i];
            let (e1, e2, w) = &basis[j];
            geometric[i][j] = h * dot(d1, e1);
            elastic[i][j] =
                h * (strip.bending_nm * dot(d2, e2) + strip.foundation_n_per_m3 * dot(v, w));
        }
    }
    // Geometric form is SPD after the constant mode has been removed.
    // Cholesky and whitening produce an ordinary symmetric eigensystem.
    let mut lower = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let residual = geometric[i][j] - dot(&lower[i][..j], &lower[j][..j]);
            lower[i][j] = if i == j {
                assert!(residual > 0.0);
                residual.sqrt()
            } else {
                residual / lower[j][j]
            };
        }
    }
    let mut inverse = vec![vec![0.0; n]; n];
    for col in 0..n {
        for i in 0..n {
            let known: f64 = (0..i).map(|k| lower[i][k] * inverse[k][col]).sum();
            inverse[i][col] = (if i == col { 1.0 } else { 0.0 } - known) / lower[i][i];
        }
    }

    let mut left = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..n {
            left[i][j] = (0..n).map(|k| inverse[i][k] * elastic[k][j]).sum();
        }
    }
    let mut whitened = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..n {
            whitened[i][j] = dot(&left[i], &inverse[j]);
        }
    }
    for i in 0..n {
        for j in (i + 1)..n {
            let symmetric = 0.5 * (whitened[i][j] + whitened[j][i]);
            whitened[i][j] = symmetric;
            whitened[j][i] = symmetric;
        }
    }
    jacobi_eigenvalues(whitened)
}

fn jacobi_eigenvalues(mut a: Vec<Vec<f64>>) -> Vec<f64> {
    let n = a.len();
    for _ in 0..(100 * n * n) {
        let mut p = 0;
        let mut q = 1;
        for i in 0..n {
            for j in (i + 1)..n {
                if a[i][j].abs() > a[p][q].abs() {
                    (p, q) = (i, j);
                }
            }
        }
        let diag_scale = (0..n).map(|i| a[i][i].abs()).fold(0.0_f64, f64::max);
        if a[p][q].abs() <= 1e-13 * diag_scale {
            let mut values: Vec<_> = (0..n).map(|i| a[i][i]).collect();
            values.sort_by(f64::total_cmp);
            return values;
        }
        let tau = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = tau.signum() / (tau.abs() + tau.hypot(1.0));
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        let apq = a[p][q];
        a[p][p] -= t * apq;
        a[q][q] += t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for k in 0..n {
            if k != p && k != q {
                let kp = c * a[k][p] - s * a[k][q];
                let kq = s * a[k][p] + c * a[k][q];
                a[k][p] = kp;
                a[p][k] = kp;
                a[k][q] = kq;
                a[q][k] = kq;
            }
        }
    }
    panic!("independent symmetric eigensolver failed to converge");
}

fn expanded_spectrum(result: &PeriodicSpectrum) -> Vec<f64> {
    let mut values: Vec<_> = result
        .modes
        .iter()
        .flat_map(|mode| std::iter::repeat_n(mode.critical_compression_n_per_m, mode.multiplicity))
        .collect();
    values.sort_by(f64::total_cmp);
    values
}

#[test]
fn generalized_matrix_solve_matches_every_mode_on_odd_and_even_grids() {
    let mut largest_relative = 0.0_f64;
    for nodes in [11, 12, 23, 24] {
        let strip = PeriodicStrip {
            length_m: 0.137,
            nodes,
            bending_nm: 2.7e-5,
            foundation_n_per_m3: 18_275.4,
        };
        let actual = periodic_spectrum(strip).unwrap();
        let independent = assembled_spectrum(strip);
        let expanded = expanded_spectrum(&actual);
        assert_eq!(expanded.len(), nodes - 1);
        assert_eq!(independent.len(), expanded.len());
        for (value, expected) in expanded.into_iter().zip(&independent) {
            largest_relative = largest_relative.max(relative(value, *expected));
            assert!(relative(value, *expected) < 1e-9);
        }
        assert!(relative(actual.critical_compression_n_per_m, independent[0]) < 1e-9);
        assert_eq!(
            actual.modes.last().unwrap().multiplicity,
            if nodes % 2 == 0 { 1 } else { 2 }
        );
    }
    println!("largest full generalized-matrix eigenvalue error: {largest_relative:.8e}");
}

fn rayleigh_numerator(strip: PeriodicStrip, compression: f64, samples: &[f64]) -> f64 {
    let h = strip.length_m / strip.nodes as f64;
    let d1 = forward(samples, h);
    let d2 = second(samples, h);
    h * (strip.bending_nm * dot(&d2, &d2) + strip.foundation_n_per_m3 * dot(samples, samples)
        - compression * dot(&d1, &d1))
}

#[test]
fn first_instability_is_minimal_and_constant_mode_stays_stable() {
    let strip = fixture(64, 1.0);
    let report = periodic_spectrum(strip).unwrap();
    let critical = report.critical_compression_n_per_m;
    assert_eq!(
        report.constant_mode_foundation_n_per_m3,
        strip.foundation_n_per_m3
    );
    assert!(rayleigh_numerator(strip, 10.0 * critical, &vec![1.0; strip.nodes]) > 0.0);
    for candidate in &report.modes {
        for phase in 0..candidate.multiplicity {
            let values: Vec<_> = (0..strip.nodes)
                .map(|i| {
                    let a = TAU * candidate.cycles as f64 * i as f64 / strip.nodes as f64;
                    if phase == 0 { a.cos() } else { a.sin() }
                })
                .collect();
            assert!(rayleigh_numerator(strip, 0.999 * critical, &values) > 0.0);
            if report.critical_cycles.contains(&candidate.cycles) {
                assert!(rayleigh_numerator(strip, 1.001 * critical, &values) < 0.0);
                let h = report.grid_step_m;
                let d1 = forward(&values, h);
                let d2 = second(&values, h);
                let quotient = (strip.bending_nm * dot(&d2, &d2)
                    + strip.foundation_n_per_m3 * dot(&values, &values))
                    / dot(&d1, &d1);
                assert!(relative(quotient, critical) < 1e-12);
            }
        }
    }
}

#[test]
fn mode_crossing_and_underresolved_nyquist_are_explicit() {
    let mut strip = fixture(32, 1.0);
    // Adjacent modes tie when K = B * mu_m * mu_(m+1).
    let reference = periodic_spectrum(strip).unwrap();
    let (mu_3, mu_4) = (
        reference.modes[2].laplacian_per_m2,
        reference.modes[3].laplacian_per_m2,
    );
    strip.foundation_n_per_m3 = strip.bending_nm * mu_3 * mu_4;
    let tie = periodic_spectrum(strip).unwrap();
    assert_eq!(tie.critical_cycles, vec![3, 4]);
    strip.foundation_n_per_m3 *= 1.000_001;
    assert_eq!(periodic_spectrum(strip).unwrap().critical_cycles, vec![4]);
    strip.foundation_n_per_m3 *= 0.999_998;
    assert_eq!(periodic_spectrum(strip).unwrap().critical_cycles, vec![3]);

    let coarse = periodic_spectrum(fixture(16, 1.0)).unwrap();
    assert_eq!(coarse.critical_cycles, vec![8]);
    assert_eq!(coarse.modes[7].multiplicity, 1);
    assert!(!coarse.critical_modes_resolved());
}

#[test]
fn invalid_nominal_inputs_and_unrepresentable_spectra_are_rejected() {
    let strip = fixture(64, 1.0);
    for length_m in [0.0, -1.0, f64::INFINITY, f64::NAN] {
        assert_eq!(
            periodic_spectrum(PeriodicStrip { length_m, ..strip }),
            Err(SpectrumError::InvalidLength)
        );
    }
    for nodes in [0, 3, 65_537, usize::MAX] {
        assert_eq!(
            periodic_spectrum(PeriodicStrip { nodes, ..strip }),
            Err(SpectrumError::UnsupportedNodeCount)
        );
    }
    for v in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            periodic_spectrum(PeriodicStrip {
                bending_nm: v,
                ..strip
            }),
            Err(SpectrumError::InvalidBending)
        );
        assert_eq!(
            periodic_spectrum(PeriodicStrip {
                foundation_n_per_m3: v,
                ..strip
            }),
            Err(SpectrumError::InvalidFoundation)
        );
    }
    assert_eq!(
        periodic_spectrum(PeriodicStrip {
            length_m: 1e-300,
            ..strip
        }),
        Err(SpectrumError::UnrepresentableSpectrum)
    );
}

fn open_strip(nx: usize, ny: usize, width_m: f64) -> (Vec<DVec2>, Vec<[usize; 3]>) {
    let mut uv = Vec::new();
    let mut faces = Vec::new();
    for j in 0..=ny {
        for i in 0..=nx {
            uv.push(DVec2::new(
                LENGTH_M * i as f64 / nx as f64,
                width_m * j as f64 / ny as f64,
            ));
            if i < nx && j < ny {
                let a = i + j * (nx + 1);
                let b = a + 1;
                let d = a + nx + 1;
                let c = d + 1;
                faces.extend([[a, b, c], [a, c, d]]);
            }
        }
    }
    (uv, faces)
}

#[test]
fn actual_shell_small_slope_energy_changes_sign_around_periodic_critical_load() {
    let width_m = 0.020;
    let area_m2 = LENGTH_M * width_m;
    let c_n_per_m = 1000.0;
    let amplitude_m = 1e-5;
    let (uv, faces) = open_strip(256, 24, width_m);
    let rest: Vec<_> = uv.iter().map(|p| p.extend(0.0)).collect();
    let mut measured_errors = [0.0; 2];
    for (case, factor) in [1.0, 16.0].into_iter().enumerate() {
        let strip = fixture(256, factor);
        let report = periodic_spectrum(strip).unwrap();
        let critical = report.critical_compression_n_per_m;
        assert_eq!(report.critical_cycles.len(), 1);
        let k = TAU * report.critical_cycles[0] as f64 / LENGTH_M;
        let material = ShellMaterial::new(
            [
                [c_n_per_m, 0.0, 0.0],
                [0.0, c_n_per_m, 0.0],
                [0.0, 0.0, 0.5 * c_n_per_m],
            ],
            [
                [strip.bending_nm, 0.0, 0.0],
                [0.0, 4e-5, 0.0],
                [0.0, 0.0, 1e-5],
            ],
        )
        .unwrap();
        let shell = ReferenceShell::new(&uv, &faces, &rest, material).unwrap();
        let mut deltas = [0.0; 2];
        for (sample, load_factor) in [0.8, 1.2].into_iter().enumerate() {
            let compression = critical * load_factor;
            // The flat reference's exact Green membrane strain gives N_h = -compression.
            let stretch = (1.0 - 2.0 * compression / c_n_per_m).sqrt();
            let flat: Vec<_> = uv
                .iter()
                .map(|p| DVec3::new(stretch * p.x, p.y, 0.0))
                .collect();
            let baseline = shell.energy(&flat).unwrap();
            assert!(relative(baseline.mean_membrane_resultant_n_per_m.x, -compression) < 1e-10);
            let shape = |sign: f64| {
                uv.iter()
                    .map(|p| DVec3::new(stretch * p.x, p.y, sign * amplitude_m * (k * p.x).cos()))
                    .collect::<Vec<_>>()
            };
            let positive = shell.energy(&shape(1.0)).unwrap();
            let negative = shell.energy(&shape(-1.0)).unwrap();
            // For an integer number of periods, the reference-area mean of z² is a²/2.
            let foundation_j = 0.25 * area_m2 * strip.foundation_n_per_m3 * amplitude_m.powi(2);
            deltas[sample] =
                0.5 * (positive.total_j() + negative.total_j()) - baseline.total_j() + foundation_j;
            let expected = 0.25
                * area_m2
                * amplitude_m.powi(2)
                * (strip.bending_nm * k.powi(4) + strip.foundation_n_per_m3
                    - compression * k.powi(2));
            assert_eq!(
                deltas[sample].is_sign_positive(),
                expected.is_sign_positive()
            );
            assert!(
                relative(deltas[sample], expected) < 0.1,
                "A1 finite amplitude delta {}, expected {expected}",
                deltas[sample]
            );
        }
        assert!(deltas[0] > 0.0 && deltas[1] < 0.0);
        // Interpolate the zero crossing only as a separate A1 quadratic-energy check.
        let interpolated = 0.8 * critical + 0.4 * critical * deltas[0] / (deltas[0] - deltas[1]);
        measured_errors[case] = relative(interpolated, critical);
        assert!(measured_errors[case] < 0.05);
        println!(
            "B×{factor}: A1 open chart ±{amplitude_m} m incremental energies {deltas:?} J; A1 crossing {interpolated:.8} vs periodic {critical:.8} N/m"
        );
    }
    println!("A1 energy crossing relative differences: {measured_errors:?}");
}
