use reachin_textile::optics::{Filament, opacity_v1};

fn ray(angle: f32) -> [f32; 3] {
    let (x, z) = angle.to_radians().sin_cos();
    [x, 0., z]
}

#[test]
fn probe_matches_analytic_filament_vectors() {
    // The uniform coupon in filament_probe.wgsl, before Charlie fuzz.
    let probe = Filament {
        coverage: 0.6,
        beer_normal: (-0.45_f32).exp(),
        ior: 1.53,
        roughness: 0.32,
        spread: 0.048,
        axis_rad: Some(0.0),
    };
    // Independent double-precision evaluation of the Fresnel + Beer budget.
    for (angle, yarn, reflected) in [
        (0., 0.34973532, 0.03611695),
        (30., 0.33958355, 0.03687128),
        (60., 0.28525534, 0.07202165),
        (89., 0.00299315, 0.54444735),
    ] {
        let b = probe.sample(ray(angle), ray(30.)).unwrap().view;
        assert!((b.hole - 0.4).abs() < 1e-6);
        assert!((b.yarn - yarn).abs() < 1e-6);
        assert!((b.reflected - reflected).abs() < 1e-6);
    }
    let spec = probe
        .sample(ray(-30.), ray(30.))
        .unwrap()
        .directional
        .unwrap();
    assert!((spec - 0.08644887).abs() < 1e-6);
    let off = probe
        .sample(ray(0.), ray(30.))
        .unwrap()
        .directional
        .unwrap();
    let cross = Filament {
        axis_rad: Some(std::f32::consts::FRAC_PI_2),
        ..probe
    };
    assert!(
        off < cross
            .sample(ray(0.), ray(30.))
            .unwrap()
            .directional
            .unwrap()
    );
}

#[test]
fn grazing_holes_and_solid_filaments_are_finite() {
    for rgb in [[0, 0, 0], [255, 0, 0], [255, 255, 0], [121, 66, 0]] {
        for ior in [1.0, 1.54] {
            let probe = Filament::from_v1(rgb, ior, 0.0, 0.0, Some(0.0)).unwrap();
            for v in [ray(0.), ray(89.), [1., 0., 0.]] {
                for l in [ray(0.), ray(-89.), [-1., 0., 0.]] {
                    let sample = probe.sample(v, l).unwrap();
                    let b = sample.view;
                    assert!((b.hole + b.yarn + b.reflected + b.residual - 1.0).abs() < 1e-6);
                    let f = sample.directional.unwrap();
                    assert!(f.is_finite() && f >= 0.0);
                    if rgb[0] == 0 || l[2] == 0. || v[2] == 0. {
                        assert_eq!(f, 0.0);
                    }
                    if rgb[0] == 0 {
                        assert_eq!(b.hole, 1.0);
                    }
                }
            }
        }
    }
}

#[test]
fn v1_replay_does_not_apply_stretch_again() {
    // #60 fixed calf and welt pixels. Alpha is already included in V1.
    let calf = [121., 66., 0.].map(|x| x / 255.);
    let welt = [0., 0., 242. / 255.];
    let normal = opacity_v1(Some(calf), 0., 1., 1.05);
    assert!((normal - 55. / 255.).abs() < 1e-6);
    assert!(
        (opacity_v1(Some(calf), 1., 0.5, 1.0) - (121. / 255.) * (1. - (66_f32 / 121.).powi(2)))
            .abs()
            < 1e-6
    );
    for cos in [-1., 0., 0.2, 1.] {
        assert_eq!(opacity_v1(None, 0.75, cos, 1.05), 0.75);
        assert_eq!(opacity_v1(Some(welt), 0., cos, 1.05), welt[2]);
        assert_eq!(opacity_v1(Some([0.; 3]), 1., cos, 1.05), 0.0);
    }
    assert!(Filament::from_v1([0, 0, 242], 1.54, 0.3, 0.048, None).is_none());
    let tiny = [5e-7, 5e-7, 0.0];
    assert!((opacity_v1(Some(tiny), 0., 1., 1.) - 2.5e-7).abs() < 1e-10);
}

#[test]
fn mixed_opacity_footprint_is_normalized() {
    // Valid linear blend between dynamic yarn and a static-only texel.
    let mixed = [0.6, 0.3, 0.4];
    assert!((opacity_v1(Some(mixed), 0.42, 1., 1.) - 0.70).abs() < 1e-6);
    // Accepted at the boundary despite roundoff in a filtered footprint.
    let rounded = [0.5, 0.25, 0.5 + f32::EPSILON];
    assert!((opacity_v1(Some(rounded), 0.42, 1., 1.) - 0.75).abs() < 1e-6);
    // Invalid partition must use static alpha, never saturate to opaque.
    let invalid = [0.9, 0.6, 0.8];
    for cos in [0., 0.5, 1.] {
        assert_eq!(opacity_v1(Some(invalid), 0.42, cos, 1.), 0.42);
    }
}

#[test]
fn invalid_input_and_missing_axis() {
    for invalid in [[f32::NAN, 0., 0.], [0.2, 0.5, 0.], [1., 1., -1.]] {
        assert_eq!(opacity_v1(Some(invalid), 0.45, 1., 1.), 0.45);
    }
    assert_eq!(opacity_v1(None, f32::NAN, 1., 1.), 1.);
    assert!(Filament::from_v1([1, 2, 0], 1.54, 0.3, 0.048, None).is_none());
    let probe = Filament::from_v1([121, 66, 0], 1.54, 0.3, 0.048, None).unwrap();
    let sample = probe.sample(ray(30.), ray(0.)).unwrap();
    assert!(sample.view.yarn > 0. && sample.directional.is_none());
    assert!(probe.sample([f32::NAN, 0., 1.], ray(0.)).is_err());
    assert!(probe.sample(ray(0.), [0.; 3]).is_err());
    assert!(
        Filament {
            ior: f32::NAN,
            ..probe
        }
        .sample(ray(0.), ray(0.))
        .is_err()
    );
}
