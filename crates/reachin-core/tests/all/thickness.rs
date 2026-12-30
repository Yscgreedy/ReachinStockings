use Control::*;
use reachin_core::thickness::*;

fn close(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-12 + 1e-8 * b.abs(), "{a} vs {b}")
}

#[test]
fn coupons_two_cycles() {
    for hysteresis in [false, true] {
        for (profile, (mm, phi)) in ThicknessProfile::coupons(hysteresis).into_iter().zip([
            (0.15, 0.20),
            (0.6, 0.25),
            (1.2, 0.20),
            (2., 0.15),
        ]) {
            for j in [1_f64, 1.2, 1.5, 2.] {
                for stretch in [[j, 1.], [j.sqrt(); 2]] {
                    let free =
                        mm * 0.001 * (1. - 0.1 * (stretch[0] - 1.) - 0.15 * (stretch[1] - 1.));
                    let mut load = Session::new(profile.clone(), stretch).unwrap();
                    let mut displacement = load.clone();
                    let mut total = 0.;
                    for cycle in 1..=2 {
                        let mut previous = (0., 0.);
                        for (i, p) in [0., 250., 1000., 2500., 10000., 2500., 1000., 0.]
                            .into_iter()
                            .enumerate()
                        {
                            let knee = if i > 4 && hysteresis { 0.3 } else { 0.2 };
                            let fraction = if p <= 1000. {
                                p / 1000. * knee
                            } else {
                                knee + (0.5 - knee) * (p - 1000.) / 9000.
                            };
                            let d = free * fraction;
                            let a = load.apply(PressurePa(p)).unwrap();
                            let b = displacement.apply(ClosureM(d)).unwrap();
                            total += (p + previous.0) * 0.5 * (d - previous.1);
                            previous = (p, d);
                            for r in [a, b] {
                                close(r.pressure_pa, p);
                                close(r.thickness_m, free - d);
                                close(r.solid_volume_m3, phi * mm * 1e-5);
                                close(r.mass_kg, 1200. * phi * mm * 1e-5);
                                close(r.filling, phi * mm * 0.001 / j / (free - d));
                                close(r.work_j_m2, total);
                                close(r.residual_m, 0.);
                            }
                        }
                        close(
                            total,
                            if hysteresis {
                                cycle as f64 * 500. * free
                            } else {
                                0.
                            },
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn invalid_inputs_and_rejected_steps() {
    let p = ThicknessProfile::coupons(true)[0].clone();
    for mutate in [
        (|p: &mut ThicknessProfile| p.curve[1].unload = 0.1) as fn(&mut ThicknessProfile),
        |p| p.curve[1].load = 0.,
        |p| p.curve[1].pressure_pa = f64::NAN,
        |p| p.constituents[0].density_kg_m3 = 100.,
        |p| p.caliper_mm = f64::INFINITY,
        |p| p.version = 2,
        |p| p.reference_pressure_pa = -1.,
    ] {
        let mut bad = p.clone();
        mutate(&mut bad);
        assert!(Session::new(bad, [1.; 2]).is_err());
    }
    assert!(Session::new(p.clone(), [1., 2.1]).is_err());
    assert!(serde_json::from_str::<Control>(r#"{"pressure_pa":100,"closure_m":0}"#).is_err());
    let mut s = Session::new(p, [1.; 2]).unwrap();
    let old = s.apply(PressurePa(2500.)).unwrap();
    for c in [
        PressurePa(-1.),
        ClosureM(1.),
        PressurePa(10001.),
        ClosureM(f64::NAN),
    ] {
        assert!(s.apply(c).is_err());
        assert_eq!(s.accepted(), old);
    }
    s.apply(PressurePa(250.)).unwrap();
    close(s.apply(PressurePa(2500.)).unwrap().work_j_m2, old.work_j_m2);
}

#[test]
fn reference_pressure_mix_and_permanent_set() {
    let mut p = ThicknessProfile::coupons(true)[1].clone();
    p.caliper_mm *= 0.8;
    p.reference_pressure_pa = 1000.;
    p.curve[0].unload = 0.05;
    p.constituents.push(Constituent {
        retained_kg: 0.001,
        density_kg_m3: 1000.,
    });
    let mut s = Session::new(p, [1.; 2]).unwrap();
    close(s.accepted().solid_volume_m3, 2.5e-6);
    close(s.apply(PressurePa(1000.)).unwrap().thickness_m, 0.00048);
    s.apply(PressurePa(10000.)).unwrap();
    let r = s.apply(PressurePa(0.)).unwrap();
    close(r.residual_m, 0.00003);
    close(r.closure_m, r.residual_m);
    assert!(s.apply(ClosureM(0.)).is_err());
}

#[test]
fn pressure_handoff_keeps_branch_volume_work_and_permanent_set() {
    let mut p = ThicknessProfile::coupons(true)[1].clone();
    p.curve[0].unload = 0.05;
    let mut s = Session::new(p.clone(), [1.; 2]).unwrap();
    let peak = s.apply(PressurePa(2500.)).unwrap();
    let old = s.apply(PressurePa(500.)).unwrap();
    let moved = s.restretch([1.5, 1.]).unwrap();
    close(moved.area_m2, 0.015);
    close(moved.work_j_m2 * moved.area_m2, old.work_j_m2 * old.area_m2);
    close(moved.closure_m, old.closure_m * 0.95);
    close(moved.peak_closure_m, peak.closure_m * 0.95);
    close(moved.maximum_closure_m, peak.closure_m);
    assert!(moved.unloading);
    assert_eq!(moved.mass_kg, old.mass_kg);
    assert_eq!(moved.solid_volume_m3, old.solid_volume_m3);
    assert!(s.restretch([f64::NAN, 1.]).is_err());
    assert_eq!(s.accepted(), moved);
    let set = s.apply(PressurePa(0.)).unwrap();
    assert!(set.residual_m > 0.);
    let returned = s.restretch([1.; 2]).unwrap();
    close(returned.closure_m, old.residual_m);
    assert!(s.apply(ClosureM(0.)).is_err());
    assert_eq!(s.accepted(), returned);
    close(
        s.apply(PressurePa(2500.)).unwrap().closure_m,
        peak.closure_m,
    );
    assert!(!s.accepted().unloading);
}

#[test]
fn full_elastic_rebound_handoff_holds_zero_pressure() {
    let p = ThicknessProfile::coupons(true)[1].clone();
    assert_eq!(p.curve[0].unload, 0.);
    let mut s = Session::new(p.clone(), [1.; 2]).unwrap();
    let peak = s.apply(PressurePa(2500.)).unwrap();
    let released = s.apply(PressurePa(0.)).unwrap();
    assert_eq!(released.pressure_pa, 0.);
    assert_eq!(released.closure_m, 0.);
    assert!(!released.unloading);
    assert!(released.work_j_m2 > 0.);
    let expected_free_m = Session::new(p, [1.5, 1.]).unwrap().accepted().thickness_m;
    let moved = s.restretch([1.5, 1.]).unwrap();
    assert_eq!(moved.pressure_pa, 0.);
    assert_eq!(moved.closure_m, 0.);
    assert!(!moved.unloading);
    close(moved.thickness_m, expected_free_m);
    close(
        moved.work_j_m2 * moved.area_m2,
        released.work_j_m2 * released.area_m2,
    );
    close(moved.maximum_closure_m, peak.closure_m);
    let reloaded = s.apply(PressurePa(1000.)).unwrap();
    assert!(!reloaded.unloading);
    assert_eq!(reloaded.peak_pa, 1000.);
}

#[test]
fn coupon_resolution_and_repeatability() {
    for splits in [1, 4, 16] {
        let mut runs = 0;
        let mut max_error_m = 0_f64;
        for hysteresis in [false, true] {
            for p in ThicknessProfile::coupons(hysteresis) {
                let mut refined = p.clone();
                refined.curve.clear();
                for pair in p.curve.windows(2) {
                    let (a, b) = (&pair[0], &pair[1]);
                    for i in 0..splits {
                        let lerp = |x, y| x + (y - x) * f64::from(i) / f64::from(splits);
                        refined.curve.push(Knot {
                            pressure_pa: lerp(a.pressure_pa, b.pressure_pa),
                            load: lerp(a.load, b.load),
                            unload: lerp(a.unload, b.unload),
                        });
                    }
                }
                refined.curve.push(p.curve.last().unwrap().clone());
                for j in [1_f64, 1.2, 1.5, 2.] {
                    for stretch in [[j, 1.], [j.sqrt(); 2]] {
                        let trial = || {
                            let mut base = Session::new(p.clone(), stretch).unwrap();
                            let mut load = Session::new(refined.clone(), stretch).unwrap();
                            let mut motion = load.clone();
                            let mut error = 0_f64;
                            for _ in 0..2 {
                                for pressure in [0., 250., 1000., 2500., 10000., 2500., 1000., 0.] {
                                    let expected = base.apply(PressurePa(pressure)).unwrap();
                                    let a = load.apply(PressurePa(pressure)).unwrap();
                                    let b = motion.apply(ClosureM(expected.closure_m)).unwrap();
                                    for r in [a, b] {
                                        error =
                                            error.max((r.thickness_m - expected.thickness_m).abs());
                                        close(r.pressure_pa, pressure);
                                        close(r.filling, expected.filling);
                                        close(r.solid_volume_m3, expected.solid_volume_m3);
                                        close(r.residual_m, expected.residual_m);
                                        close(r.work_j_m2, expected.work_j_m2);
                                    }
                                }
                            }
                            (error, load.accepted(), motion.accepted())
                        };
                        let result = trial();
                        assert_eq!(result, trial());
                        max_error_m = max_error_m.max(result.0);
                        runs += 2;
                    }
                }
            }
        }
        assert!(max_error_m <= 1e-6);
        println!(
            "THICKNESS_COUPON knots={} runs={runs} failures=0 max_error_m={max_error_m:e}",
            2 * splits + 1
        );
    }
}
