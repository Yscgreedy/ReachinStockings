use glam::{DQuat, DVec2, DVec3};
use reachin_geometry::reference_shell::{
    ReferenceShell, ShellError, ShellMaterial, StiffnessKind, SurfaceSite,
};

const AREA_M2: f64 = 0.100 * 0.020;
const MEMBRANE: [[f64; 3]; 3] = [[44.0, 4.0, 1.5], [4.0, 67.0, -3.0], [1.5, -3.0, 22.0]];
const BENDING: [[f64; 3]; 3] = [
    [1.0e-5, 2.0e-6, 1.0e-6],
    [2.0e-6, 4.0e-5, -1.5e-6],
    [1.0e-6, -1.5e-6, 8.0e-6],
];

fn strip(nx: usize, ny: usize, other_diagonal: bool) -> (Vec<DVec2>, Vec<[usize; 3]>) {
    let mut chart = Vec::new();
    let mut faces = Vec::new();
    for y in 0..=ny {
        for x in 0..=nx {
            chart.push(DVec2::new(
                0.100 * (x as f64 / nx as f64 - 0.5),
                0.020 * (y as f64 / ny as f64 - 0.5),
            ));
            if x < nx && y < ny {
                let a = x + (nx + 1) * y;
                let b = a + 1;
                let d = a + nx + 1;
                let c = d + 1;
                if other_diagonal {
                    faces.extend([[a, b, d], [b, c, d]]);
                } else {
                    faces.extend([[a, b, c], [a, c, d]]);
                }
            }
        }
    }
    (chart, faces)
}

fn map_chart(chart: &[DVec2], geometry: impl Fn(DVec2) -> DVec3) -> Vec<DVec3> {
    chart.iter().copied().map(geometry).collect()
}

fn cylinder(uv: DVec2, direction: DVec2, k: f64) -> DVec3 {
    if k == 0.0 {
        return uv.extend(0.0);
    }
    let perpendicular = direction.perp();
    let (s, t) = (uv.dot(direction), uv.dot(perpendicular));
    let angle = k * s;
    (direction * (angle.sin() / k) + t * perpendicular)
        .extend(2.0 * (angle * 0.5).sin().powi(2) / k)
}

fn matmul(matrix: [[f64; 3]; 3], vector: DVec3) -> DVec3 {
    DVec3::from_array(matrix.map(|row| row[0] * vector.x + row[1] * vector.y + row[2] * vector.z))
}

fn moment_and_energy(direction: DVec2, signed_curvature: f64) -> (DVec3, f64) {
    let k = DVec3::new(
        direction.x.powi(2),
        direction.y.powi(2),
        2.0 * direction.x * direction.y,
    ) * signed_curvature;
    let resultants = matmul(BENDING, k);
    (resultants, 0.5 * AREA_M2 * k.dot(resultants))
}

fn relative_error(actual: f64, expected: f64) -> f64 {
    (actual - expected).abs() / expected.abs()
}

fn vector_relative_error(actual: DVec3, expected: DVec3) -> f64 {
    (actual - expected).length() / expected.length()
}

#[test]
fn strip_energy_and_resultants_converge_for_two_triangulations() {
    let material = ShellMaterial::new(MEMBRANE, BENDING).unwrap();
    let resolutions = [16, 32, 64];
    let mut max_energy_error = [0.0_f64; 3];
    let mut max_moment_error = [0.0_f64; 3];
    let mut max_last_difference = [0.0_f64; 2];
    for degrees in [0.0_f64, 45.0, -45.0, 90.0] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let direction = DVec2::new(cos, sin);
        for k in [0.0_f64, 20.0, 40.0] {
            let (expected_moment, expected_energy) = moment_and_energy(direction, k);
            let mut fine = [(0.0, DVec3::ZERO); 2];
            for (diagonal, other) in [false, true].into_iter().enumerate() {
                let mut prior: Option<(f64, DVec3)> = None;
                let mut errors = [(0.0, 0.0); 3];
                for (level, n) in resolutions.into_iter().enumerate() {
                    let (uv, faces) = strip(n, n / 4, other);
                    let rest = map_chart(&uv, |p| p.extend(0.0));
                    let shell = ReferenceShell::new(&uv, &faces, &rest, material).unwrap();
                    assert!((shell.chart_area_m2() - AREA_M2).abs() <= 1e-14);
                    let deformed = map_chart(&uv, |p| cylinder(p, direction, k));
                    let energy = shell.energy(&deformed).unwrap();
                    if k == 0.0 {
                        assert_eq!(energy, Default::default());
                        continue;
                    }
                    let current = (energy.bending_j, energy.mean_bending_resultant_n);
                    errors[level] = (
                        relative_error(current.0, expected_energy),
                        vector_relative_error(current.1, expected_moment),
                    );
                    max_energy_error[level] = max_energy_error[level].max(errors[level].0);
                    max_moment_error[level] = max_moment_error[level].max(errors[level].1);
                    if level == 2 {
                        let previous = prior.unwrap();
                        fine[diagonal] = current;
                        let delta_energy = relative_error(previous.0, current.0);
                        let delta_moment = vector_relative_error(previous.1, current.1);
                        max_last_difference[0] = max_last_difference[0].max(delta_energy);
                        max_last_difference[1] = max_last_difference[1].max(delta_moment);
                        assert!(delta_energy <= 0.05 && delta_moment <= 0.05);
                    }
                    prior = Some(current);
                }
                if k > 0.0 {
                    for (quantity, error, previous, coarse) in [
                        ("energy", errors[2].0, errors[1].0, errors[0].0),
                        ("resultant", errors[2].1, errors[1].1, errors[0].1),
                    ] {
                        assert!(
                            error <= 0.05,
                            "{quantity}: direction {degrees}°, curvature {k}, diagonal {other}, relative error {error}"
                        );
                        assert!(
                            error < previous && previous < coarse,
                            "no {quantity} convergence at {degrees}°, curvature {k}, diagonal {other}: {coarse} → {previous} → {error}",
                        );
                    }
                }
            }
            if k > 0.0 {
                assert!(relative_error(fine[0].0, fine[1].0) <= 0.05);
                assert!(vector_relative_error(fine[0].1, fine[1].1) <= 0.05);
            }
        }
    }
    println!(
        "100x20 mm strip. Maximum relative analytic bending energy errors [16,32,64] = {max_energy_error:?}; resultant errors = {max_moment_error:?}; final refinement deltas energy/resultant = {max_last_difference:?}"
    );
}

#[test]
fn affine_compression_shear_and_chart_area_are_not_clamped_away() {
    let material = ShellMaterial::new(MEMBRANE, BENDING).unwrap();
    let (chart, faces) = strip(16, 4, true);
    let rest = map_chart(&chart, |p| p.extend(0.0));
    let panel = ReferenceShell::new(&chart, &faces, &rest, material).unwrap();
    // Columns of the prescribed affine map: both engineering stretch ratios < 1.
    let i = DVec3::new(0.78, 0.08, 0.0);
    let j = DVec3::new(0.10, 0.95, 0.0);
    let deformed = map_chart(&chart, |p| p.x * i + p.y * j);
    let result = panel.evaluate(&deformed).unwrap();
    let eps = DVec3::new(
        (0.78_f64.powi(2) + 0.08_f64.powi(2) - 1.0) * 0.5,
        (0.10_f64.powi(2) + 0.95_f64.powi(2) - 1.0) * 0.5,
        0.78 * 0.10 + 0.08 * 0.95,
    );
    let resultants = matmul(MEMBRANE, eps);
    let analytic_energy_j = AREA_M2 * eps.dot(resultants) / 2.0;
    assert!(eps.x < 0.0 && eps.y < 0.0 && eps.z > 0.0);
    assert!(resultants.x < 0.0 && resultants.y < 0.0 && resultants.z > 0.0);
    assert!(relative_error(result.energy.membrane_j, analytic_energy_j) < 1e-12);
    assert!(
        vector_relative_error(result.energy.mean_membrane_resultant_n_per_m, resultants) < 1e-12
    );
    assert_eq!(result.energy.bending_j, 0.0);
    assert_eq!(result.energy.mean_bending_resultant_n, DVec3::ZERO);

    let directional_check = result
        .gradient_n
        .iter()
        .zip(&chart)
        .fold(0.0, |sum, (g, p)| sum + g.x * p.x);
    let analytic_derivative = AREA_M2 * (resultants.x * 0.78 + resultants.z * 0.10);
    assert!(relative_error(directional_check, analytic_derivative) < 1e-12);
}

#[test]
fn nonzero_rest_curvature_has_no_elastic_energy_under_rigid_motion() {
    let material = ShellMaterial::new(MEMBRANE, BENDING).unwrap();
    let (chart, faces) = strip(24, 6, false);
    let axis = DVec2::new(0.6, 0.8);
    let rest = map_chart(&chart, |uv| cylinder(uv, axis, 28.0));
    let panel = ReferenceShell::new(&chart, &faces, &rest, material).unwrap();
    let undeformed = panel.evaluate(&rest).unwrap();
    assert_eq!(undeformed.energy, Default::default());
    assert!(undeformed.gradient_n.iter().all(|&g| g == DVec3::ZERO));
    let rot = DQuat::from_axis_angle(DVec3::new(0.8, -0.4, 0.3).normalize(), 1.07);
    let transformed: Vec<_> = rest
        .iter()
        .map(|p| rot * *p + DVec3::new(0.7, -0.4, 1.1))
        .collect();
    let transformed_energy = panel.evaluate(&transformed).unwrap();
    assert!(transformed_energy.energy.total_j() < 1e-22);
    assert!(
        transformed_energy
            .gradient_n
            .iter()
            .all(|g| g.length() < 2e-10)
    );

    // The same bent reference laid flat has the opposite bending resultant
    // of a flat reference on the cylinder, at exactly the same material points.
    let flat = map_chart(&chart, |p| p.extend(0.0));
    let opposite = ReferenceShell::new(&chart, &faces, &flat, material)
        .unwrap()
        .energy(&rest)
        .unwrap();
    let flattening = panel.energy(&flat).unwrap();
    assert!(opposite.bending_j > 1e-6);
    assert!(relative_error(flattening.bending_j, opposite.bending_j) < 1e-13);
    assert!(
        vector_relative_error(
            flattening.mean_bending_resultant_n,
            -opposite.mean_bending_resultant_n
        ) < 1e-13
    );
}

#[test]
fn analytic_gradient_matches_nodal_difference_and_rigid_covariance() {
    let material = ShellMaterial::new(MEMBRANE, BENDING).unwrap();
    let (chart, faces) = strip(12, 4, true);
    let rest = map_chart(&chart, |uv| cylinder(uv, DVec2::new(0.6, 0.8), 11.0));
    let panel = ReferenceShell::new(&chart, &faces, &rest, material).unwrap();
    let bent = map_chart(&chart, |uv| {
        let stretched = DVec2::new(0.98 * uv.x + 0.09 * uv.y, 1.05 * uv.y);
        cylinder(stretched, DVec2::new(0.8, 0.6), 25.0) + DVec3::new(0.0, 0.0, 2.1 * uv.x * uv.y)
    });
    let evaluation = panel.evaluate(&bent).unwrap();
    assert_eq!(evaluation.energy, panel.energy(&bent).unwrap());
    assert!(evaluation.energy.bending_j > 1e-6 && evaluation.energy.membrane_j > 1e-6);
    let mut worst_error = 0.0_f64;
    let interior = 2 * 13 + 6;
    for node in [0, 8, interior, 12 + 4 * 13] {
        for axis in 0..3 {
            let expected = evaluation.gradient_n[node][axis];
            let mut estimates = [0.0; 2];
            for (slot, step) in estimates.iter_mut().zip([1e-6, 5e-7]) {
                let mut trial = bent.clone();
                trial[node][axis] += step;
                let positive_j = panel.energy(&trial).unwrap().total_j();
                trial[node][axis] -= 2.0 * step;
                let negative_j = panel.energy(&trial).unwrap().total_j();
                *slot = (positive_j - negative_j) / (2.0 * step);
            }
            let finite_diff = estimates[1];
            worst_error =
                worst_error.max((finite_diff - expected).abs() / expected.abs().max(1e-6));
            assert!(
                (finite_diff - expected).abs() <= 1e-10 + 1e-4 * expected.abs(),
                "node {node} axis {axis}: derivative {expected}, finite difference {finite_diff}"
            );
            assert!((estimates[0] - estimates[1]).abs() <= 3e-9 + 1e-4 * finite_diff.abs());
        }
    }
    let r = DQuat::from_axis_angle(DVec3::new(-0.3, 0.4, 0.8).normalize(), 1.88);
    let moved: Vec<_> = bent
        .iter()
        .map(|p| r * *p + DVec3::new(0.3, 0.68, -0.96))
        .collect();
    let moved_result = panel.evaluate(&moved).unwrap();
    assert!(relative_error(moved_result.energy.total_j(), evaluation.energy.total_j()) < 1e-10);
    for (&before, &after) in evaluation.gradient_n.iter().zip(&moved_result.gradient_n) {
        assert!((r * before - after).length() <= 2e-10 * (1.0 + before.length()));
    }
    let sum: DVec3 = evaluation.gradient_n.iter().sum();
    let moment: DVec3 = bent
        .iter()
        .zip(&evaluation.gradient_n)
        .map(|(r, g)| r.cross(*g))
        .sum();
    assert!(sum.length() < 1e-12 && moment.length() < 1e-12);
    println!("worst centered finite-difference gradient error, 12 entries: {worst_error:.8e}");
}

#[test]
fn invalid_material_chart_and_trial_fail_closed() {
    for bad in [
        [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        [[1.0, 2.0, 0.0], [2.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[1.0, 0.0, 0.0], [0.0, 1e-17, 0.0], [0.0, 0.0, 1.0]],
        [[1.0, 0.2, 0.0], [0.1, 1.0, 0.0], [0.0, 0.0, 1.0]],
        [[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    ] {
        assert_eq!(
            ShellMaterial::new(bad, BENDING).unwrap_err(),
            ShellError::InvalidStiffness(StiffnessKind::Membrane),
        );
        assert_eq!(
            ShellMaterial::new(MEMBRANE, bad).unwrap_err(),
            ShellError::InvalidStiffness(StiffnessKind::Bending),
        );
    }
    let material = ShellMaterial::new(MEMBRANE, BENDING).unwrap();
    let (chart, faces) = strip(8, 4, false);
    let rest = map_chart(&chart, |p| p.extend(0.0));
    let mut bad_chart = chart.clone();
    bad_chart[1] = bad_chart[0];
    assert_eq!(
        ReferenceShell::new(&bad_chart, &faces, &rest, material).unwrap_err(),
        ShellError::DegenerateChartFace(0),
    );
    bad_chart[1].x = f64::INFINITY;
    assert_eq!(
        ReferenceShell::new(&bad_chart, &faces, &rest, material).unwrap_err(),
        ShellError::NonFiniteChart(1),
    );
    let mut bad_faces = faces.clone();
    bad_faces.push([faces[0][1], faces[0][2], faces[0][0]]);
    assert_eq!(
        ReferenceShell::new(&chart, &bad_faces, &rest, material).unwrap_err(),
        ShellError::DuplicateFace(faces.len()),
    );
    *bad_faces.last_mut().unwrap() = [0, 1, 9];
    assert_eq!(
        ReferenceShell::new(&chart, &bad_faces, &rest, material).unwrap_err(),
        ShellError::InconsistentEdge(faces.len()),
    );
    let mut reversed = faces.clone();
    reversed[0].swap(1, 2);
    assert_eq!(
        ReferenceShell::new(&chart, &reversed, &rest, material).unwrap_err(),
        ShellError::DegenerateChartFace(0),
    );
    bad_faces[0] = [0, 0, 1];
    assert_eq!(
        ReferenceShell::new(&chart, &bad_faces, &rest, material).unwrap_err(),
        ShellError::InvalidFace(0),
    );

    // Every triangle is valid but a two-row chart cannot resolve a quadratic in axial.
    let (rows, triangles) = strip(8, 1, true);
    let two_rows = map_chart(&rows, |p| p.extend(0.0));
    assert_eq!(
        ReferenceShell::new(&rows, &triangles, &two_rows, material).unwrap_err(),
        ShellError::RankDeficientStencil(0),
    );

    let panel = ReferenceShell::new(&chart, &faces, &rest, material).unwrap();
    assert_eq!(
        panel.evaluate(&rest[..rest.len() - 1]).unwrap_err(),
        ShellError::PositionCount
    );
    let collapsed = map_chart(&chart, |p| DVec3::new(p.x, 0.0, 0.0));
    assert_eq!(
        panel.energy(&collapsed).unwrap_err(),
        ShellError::DegenerateSurface(SurfaceSite::Face(0)),
    );
    let mut nonfinite = rest.clone();
    nonfinite[3].z = f64::NAN;
    assert_eq!(
        panel.energy(&nonfinite).unwrap_err(),
        ShellError::NonFinitePosition(3)
    );
    assert_eq!(panel.energy(&rest).unwrap(), Default::default());
}

#[test]
fn vertex_fans_follow_material_identity_not_coincident_coordinates() {
    let material = ShellMaterial::new(MEMBRANE, BENDING).unwrap();
    let (chart, faces) = strip(4, 4, false);
    let count = chart.len();

    // Two valid disks share exactly one material vertex, not an edge.
    // The second lies opposite the first about their shared chart corner;
    // each triangle stays CCW and each incident edge passes edge checks.
    let corner = chart[0];
    let mut pinched_chart = chart.clone();
    pinched_chart.extend(chart[1..].iter().map(|p| 2.0 * corner - *p));
    let mut pinched_faces = faces.clone();
    pinched_faces.extend(
        faces
            .iter()
            .map(|face| face.map(|i| if i == 0 { 0 } else { count + i - 1 })),
    );
    let pinched_rest = map_chart(&pinched_chart, |p| p.extend(0.0));
    assert_eq!(
        ReferenceShell::new(&pinched_chart, &pinched_faces, &pinched_rest, material).unwrap_err(),
        ShellError::InvalidVertexFan(0),
    );

    // The same chart coordinates and world positions are legitimate on two
    // distinct material pieces. Motion of one must not affect the other.
    let mut separate_chart = chart.clone();
    separate_chart.extend(&chart);
    let mut separate_faces = faces.clone();
    separate_faces.extend(faces.iter().map(|face| face.map(|i| count + i)));
    let separate_rest = map_chart(&separate_chart, |p| p.extend(0.0));
    let panel =
        ReferenceShell::new(&separate_chart, &separate_faces, &separate_rest, material).unwrap();
    assert!((panel.chart_area_m2() - 2.0 * AREA_M2).abs() < 1e-14);
    let pivot = corner.extend(0.0);
    let rotated: Vec<_> = separate_rest
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let angle = if i < count { -0.3 } else { 0.3 };
            pivot + DQuat::from_rotation_y(angle) * (*p - pivot)
        })
        .collect();
    let independently_rigid = panel.evaluate(&rotated).unwrap();
    assert!(independently_rigid.energy.total_j() < 1e-22);
    assert!(
        independently_rigid
            .gradient_n
            .iter()
            .all(|g| g.length() < 2e-10)
    );

    let mut deformed = separate_rest.clone();
    for p in &mut deformed[count..] {
        p.x *= 0.92;
    }
    let loaded = panel.evaluate(&deformed).unwrap();
    assert!(loaded.energy.membrane_j > 0.0);
    assert!(loaded.gradient_n[..count].iter().all(|&g| g == DVec3::ZERO));
    assert!(loaded.gradient_n[count..].iter().any(|&g| g != DVec3::ZERO));
}
