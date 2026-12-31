use super::*;
use crate::GarmentVertex;

fn mesh(positions: &[[f32; 3]], indices: &[u32]) -> GeneratedMesh {
    GeneratedMesh {
        name: "common_source_probe_fixture".into(),
        vertices: positions.iter().map(|&position| GarmentVertex {
            position,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [0.0; 2],
            stretch: 1.0,
            s_param: 0.0,
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        }).collect(),
        quads: Vec::new(),
        indices: indices.to_vec(),
        squish_morph_deltas: Vec::new(),
    }
}

fn reference(source_triangle: u32, corners: [[u8; 3]; 3]) -> ReferenceTriangle {
    ReferenceTriangle { source_triangle, corners }
}

fn assert_close(lhs: f64, rhs: f64, tolerance: f64) {
    assert!((lhs - rhs).abs() < tolerance, "{lhs} should be {rhs} ± {tolerance}");
}

#[test]
fn common_source_probes_ignore_tessellation_density_but_detect_real_motion() {
    let mut points = [
        [0.00, 0.00, 0.001], [0.04, 0.00, 0.001], [0.00, 0.04, 0.001],
        [0.06, 0.00, 0.003], [0.08, 0.00, 0.003], [0.06, 0.02, 0.003],
        [0.07, 0.00, 0.003], [0.07, 0.01, 0.003], [0.06, 0.01, 0.003],
    ];
    let source = mesh(&points[..6], &[0, 1, 2, 3, 4, 5]);
    let actual = mesh(&points, &[0, 1, 2, 3, 6, 8, 6, 4, 7, 8, 7, 5, 6, 7, 8]);
    let collider = BodySurface::new(&mesh(
        &[[-1.0, -1.0, 0.0], [2.0, -1.0, 0.0], [-1.0, 2.0, 0.0]],
        &[0, 1, 2],
    ));

    let coarse_refs = [0, 1].map(|face| reference(face, [[1, 0, 0], [0, 1, 0], [0, 0, 1]]));
    let a = [2, 0, 0];
    let b = [0, 2, 0];
    let c = [0, 0, 2];
    let ab = [1, 1, 0];
    let bc = [0, 1, 1];
    let ca = [1, 0, 1];
    let refined_refs = [
        reference(0, [a, b, c]),
        reference(1, [a, ab, ca]),
        reference(1, [ab, b, bc]),
        reference(1, [ca, bc, c]),
        reference(1, [ab, bc, ca]),
    ];
    let coarse = CommonSourceProbes::new(2, &coarse_refs, 1).unwrap()
        .measure(&source, &source, &coarse_refs, 1, &collider).unwrap();
    let plan = CommonSourceProbes::new(2, &refined_refs, 2).unwrap();
    let refined = plan.measure(&source, &actual, &refined_refs, 2, &collider).unwrap();
    assert_eq!(coarse.probe_count, 6);
    assert_eq!(refined.probe_count, 6);
    assert_eq!(refined.body_normal_probe_count, 6);
    assert_eq!(refined.local_side_probe_count, 6);
    assert_close(refined.source_area_m2, 0.001, 1e-9);
    assert_close(coarse.body_distance_rms_mm, 2.6_f64.sqrt(), 1e-6);
    assert_close(refined.body_distance_rms_mm, coarse.body_distance_rms_mm, 1e-6);
    assert_close(refined.source_displacement_rms_mm, 0.0, 1e-5);
    assert_close(refined.body_normal_mean_deg.unwrap(), 0.0, 1e-6);
    assert_eq!(refined.negative_local_side_fraction, Some(0.0));

    for point in &mut points[3..] {
        point[2] = -0.001;
    }
    let displaced = mesh(&points, &actual.indices);
    let moved = plan.measure(&source, &displaced, &refined_refs, 2, &collider).unwrap();
    assert_close(moved.body_distance_rms_mm, 1.0, 1e-6);
    assert_close(moved.source_displacement_rms_mm, 4.0 / 5.0_f64.sqrt(), 1e-6);
    assert_close(moved.negative_local_side_fraction.unwrap(), 0.2, 1e-6);
}

#[test]
fn common_source_probes_record_near_tied_opposed_body_normals_as_unresolved() {
    let source = mesh(&[[0.0, 0.0, 0.0], [0.04, 0.0, 0.0], [0.0, 0.04, 0.0]], &[0, 1, 2]);
    let points = [
        [-1.0, -1.0, -0.001], [2.0, -1.0, -0.001], [-1.0, 2.0, -0.001],
        [-1.0, -1.0, 0.001], [2.0, -1.0, 0.001], [-1.0, 2.0, 0.001],
    ];
    let refs = [reference(0, [[1, 0, 0], [0, 1, 0], [0, 0, 1]])];
    let plan = CommonSourceProbes::new(1, &refs, 1).unwrap();
    for indices in [[0, 1, 2, 3, 5, 4], [3, 5, 4, 0, 1, 2]] {
        let body = mesh(&points, &indices);
        let report = plan.measure(&source, &source, &refs, 1, &BodySurface::new(&body)).unwrap();
        assert_eq!(report.probe_count, 3);
        assert_close(report.body_distance_rms_mm, 1.0, 1e-6);
        assert_eq!(report.body_normal_probe_count, 0);
        assert_eq!(report.body_normal_source_area_fraction, 0.0);
        assert_eq!(report.body_normal_mean_deg, None);
        assert_eq!(report.local_side_probe_count, 0);
        assert_eq!(report.resolved_local_side_source_area_fraction, 0.0);
        assert_eq!(report.negative_local_side_fraction, None);
    }
}

#[test]
fn common_source_probes_accept_agreeing_normals_but_not_conflicting_tied_sides() {
    let source = mesh(&[[0.0, 0.0, 0.0], [0.04, 0.0, 0.0], [0.0, 0.04, 0.0]], &[0, 1, 2]);
    let points = [
        [-1.0, -1.0, -0.001], [2.0, -1.0, -0.001], [-1.0, 2.0, -0.001],
        [-1.0, -1.0, 0.001], [2.0, -1.0, 0.001], [-1.0, 2.0, 0.001],
    ];
    let refs = [reference(0, [[1, 0, 0], [0, 1, 0], [0, 0, 1]])];
    let plan = CommonSourceProbes::new(1, &refs, 1).unwrap();
    // With the same +Z winding on both planes, the near point on the lower
    // plane is positive and on the upper plane negative. Both BVH input orders
    // must retain the normal metric but omit the unresolved side metric.
    for indices in [[0, 1, 2, 3, 4, 5], [3, 4, 5, 0, 1, 2]] {
        let body = mesh(&points, &indices);
        let report = plan.measure(&source, &source, &refs, 1, &BodySurface::new(&body)).unwrap();
        assert_eq!(report.probe_count, 3);
        assert_close(report.body_distance_rms_mm, 1.0, 1e-6);
        assert_eq!(report.body_normal_probe_count, 3);
        assert_close(report.body_normal_source_area_fraction, 1.0, 1e-12);
        assert_close(report.body_normal_mean_deg.unwrap(), 0.0, 1e-9);
        assert_eq!(report.local_side_probe_count, 0);
        assert_eq!(report.resolved_local_side_source_area_fraction, 0.0);
        assert_eq!(report.negative_local_side_fraction, None);
    }

    // Near-ties inside the declared 1 nm band must also be omitted; a
    // distinct farther plane cannot create ambiguity. The body coordinates
    // are f32, so verify the rounded fixture separation before comparing.
    for (upper, negative_fraction) in [(0.0010000005_f32, None), (0.001000002_f32, Some(0.0))] {
        let mut offset = points;
        let separation = f64::from(upper) - f64::from(0.001_f32);
        assert!(separation > 0.0);
        assert_eq!(separation <= 1e-9, negative_fraction.is_none());
        for vertex in &mut offset[3..] {
            vertex[2] = upper;
        }
        let body = mesh(&offset, &[0, 1, 2, 3, 4, 5]);
        let report = plan.measure(&source, &source, &refs, 1, &BodySurface::new(&body)).unwrap();
        assert_eq!(report.body_normal_probe_count, 3);
        assert_eq!(report.local_side_probe_count, if negative_fraction.is_none() { 0 } else { 3 });
        assert_eq!(report.negative_local_side_fraction, negative_fraction);
    }
}

#[test]
fn common_source_probes_are_interior_and_require_unique_child_coverage() {
    let d = 1_i64 << reachin_core::adaptive_refinement::MAX_ADAPTIVE_SUBDIVISION_LEVEL;
    let corners: Vec<_> = (0..=d)
        .flat_map(|x| (0..=d - x).map(move |y| [x * PROBE_DENOMINATOR, y * PROBE_DENOMINATOR]))
        .collect();
    for probe in PROBES {
        let p = [probe[1] * d, probe[2] * d];
        for (i, &a) in corners.iter().enumerate() {
            for &b in &corners[i + 1..] {
                assert_ne!(orient(a, b, p), 0, "probe {probe:?} lies on lattice edge {a:?}–{b:?}");
            }
        }
    }
    let duplicate = reference(0, [[1, 0, 0], [0, 1, 0], [0, 0, 1]]);
    assert!(CommonSourceProbes::new(1, &[duplicate, duplicate], 1)
        .err().unwrap().contains("multiple children"));
    assert!(CommonSourceProbes::new(2, &[duplicate], 1)
        .err().unwrap().contains("uncovered"));
}
