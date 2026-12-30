use glam::DVec3;
use reachin_geometry::compression_coupon::{CompressionCoupon, CouponError, CouponSpec};

fn spec(refinement: usize, thick: bool) -> CouponSpec {
    CouponSpec {
        relaxed_length_m: 0.1,
        width_m: 0.02,
        worn_span_m: 0.102,
        membrane_n_per_m: DVec3::new(44.0, 67.0, 22.0),
        bending_nm: DVec3::new(1e-5, 4e-5, 8e-6) * if thick { 4.0 } else { 1.0 },
        areal_density_kg_m2: if thick { 0.2 } else { 0.05 },
        refinement,
    }
}

#[test]
fn solve_grid() {
    for thick in [false, true] {
        let mut results = Vec::new();
        for refinement in [1, 2, 4] {
            let mut coupon = CompressionCoupon::new(spec(refinement, thick)).unwrap();
            let s = coupon.solve(0.098).unwrap();
            println!("refinement {refinement}, thick {thick}: {:?}", s.receipt());
            results.push(s.receipt().clone());
        }
        for r in &results {
            assert!(r.energy.total_j() < r.initial_energy_j);
            assert!(r.energy.total_j() < 0.15 * r.flat_energy_j);
            // Independent affine Green strain at constrained span 98/100.
            let face_energy =
                0.1 * 0.02 * 0.5 * 44.0 * (0.5_f64 * (0.98_f64.powi(2) - 1.0)).powi(2);
            assert!((r.flat_energy_j - face_energy).abs() < 1e-13);
            let nominal_mass = if thick { 4e-4_f64 } else { 1e-4_f64 };
            assert!((r.nominal_mass_kg - nominal_mass).abs() / nominal_mass < 1e-10);
            assert!(r.amplitude_m > 0.002);
            assert!(r.right_reaction_n < 0.0);
            assert!(r.half_height_width_m.is_some());
            assert!((r.material_arc_m - 0.1).abs() < 0.001);
            assert!(r.max_free_residual_n < 1e-7);
        }
        let (coarse, a, b) = (&results[0], &results[1], &results[2]);
        for (name, first, x, y) in [
            (
                "energy",
                coarse.energy.total_j(),
                a.energy.total_j(),
                b.energy.total_j(),
            ),
            (
                "amplitude",
                coarse.amplitude_m,
                a.amplitude_m,
                b.amplitude_m,
            ),
            (
                "width",
                coarse.half_height_width_m.unwrap(),
                a.half_height_width_m.unwrap(),
                b.half_height_width_m.unwrap(),
            ),
            (
                "arc length",
                coarse.material_arc_m,
                a.material_arc_m,
                b.material_arc_m,
            ),
            (
                "reaction",
                coarse.right_reaction_n,
                a.right_reaction_n,
                b.right_reaction_n,
            ),
        ] {
            assert!((x - y).abs() / y.abs() < 0.05, "{name} {x} vs {y}");
            assert!(
                (x - y).abs() < (first - x).abs(),
                "no refinement trend {name}: {first} {x} {y}"
            );
        }
    }
}

#[test]
fn path_and_failure() {
    let mut coupon = CompressionCoupon::new(spec(1, false)).unwrap();
    let a = coupon.solve(0.101).unwrap().clone();
    assert!(a.receipt().shortening_from_worn_m > 0.0);
    assert!(a.receipt().shortening_from_relaxed_m < 0.0);
    assert!(a.receipt().amplitude_m < 1e-8 && a.receipt().right_reaction_n > 0.0);
    let b = coupon.solve(0.098).unwrap().clone();
    let held = coupon.solve(0.098).unwrap().clone();
    assert_eq!(b.centerline_m(), held.centerline_m());
    assert_eq!(coupon.solve(0.073), Err(CouponError::UnsupportedTravel));
    assert_eq!(coupon.accepted(), Some(&held));
    let restored = coupon.solve(0.1).unwrap();
    assert!(restored.receipt().energy.total_j() < 1e-16);
    assert!(restored.receipt().amplitude_m < 1e-8);
}

#[test]
fn reaction_is_energy_derivative_and_tension_is_not_a_fold() {
    let mut c = CompressionCoupon::new(spec(2, false)).unwrap();
    let center = c.solve(0.098).unwrap().receipt().clone();
    let h = 1e-5;
    let em = c.solve(0.098 - h).unwrap().receipt().energy.total_j();
    let ep = c.solve(0.098 + h).unwrap().receipt().energy.total_j();
    let fd = (ep - em) / (2.0 * h);
    assert!(
        (center.right_reaction_n - fd).abs() / fd.abs() < 0.01,
        "reaction {} vs derivative {}",
        center.right_reaction_n,
        fd
    );
    let t = c.solve(0.101).unwrap().receipt();
    let lambda = 0.101 / 0.1;
    let reaction = 44.0 * 0.02 * 0.5 * (lambda * lambda - 1.0) * lambda;
    assert!((t.right_reaction_n - reaction).abs() < 1e-10);
    assert!(
        t.shortening_from_worn_m > 0.0
            && t.shortening_from_relaxed_m < 0.0
            && t.amplitude_m < 1e-10
    );
}

#[test]
fn invalid_parameters_fail_closed() {
    let mut s = spec(1, false);
    s.refinement = 0;
    assert!(matches!(
        CompressionCoupon::new(s),
        Err(CouponError::InvalidSpec)
    ));
    s = spec(1, false);
    s.bending_nm.x = 0.0;
    assert!(matches!(
        CompressionCoupon::new(s),
        Err(CouponError::Shell(_))
    ));
    s = spec(1, false);
    s.relaxed_length_m = f64::NAN;
    assert!(matches!(
        CompressionCoupon::new(s),
        Err(CouponError::InvalidSpec)
    ));
}

#[test]
fn quasi_static_clamp_work_matches_elastic_energy_change() {
    // Smooth buckled branch, not an integration of dt or kinetic energy.
    for thick in [false, true] {
        let mut c = CompressionCoupon::new(spec(2, thick)).unwrap();
        let start = c.solve(0.099).unwrap().receipt().clone();
        let mut prev = start.clone();
        let mut work = 0.0;
        for i in 1..=8 {
            let next = c.solve(0.099 - 0.001 * i as f64 / 8.0).unwrap().receipt();
            work += 0.5
                * (prev.right_reaction_n + next.right_reaction_n)
                * (next.target_span_m - prev.target_span_m);
            prev = next.clone();
        }
        let delta = prev.energy.total_j() - start.energy.total_j();
        println!("clamp work: {work:.10e} J, elastic change {delta:.10e} J");
        assert!(delta > 0.0 && (work - delta).abs() / delta < 0.01);
        let returned = c.solve(0.099).unwrap().receipt();
        assert!(
            (returned.energy.total_j() - start.energy.total_j()).abs() / start.energy.total_j()
                < 1e-5
        );
    }
}
