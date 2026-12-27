use super::{
    BundleStatus, StockingRenderer,
    filament_tests::dispatch_sweep,
    tests::{render_offscreen, request_test_device},
};
mod coverage;
mod footprint;
mod layers;
use crate::{
    ViewportState,
    bundle::{Preview, component_modes, modes},
};
use glam::DVec3;
use reachin_core::{
    covered::{Bundle, DcyProcess, Hand, directions::Directions},
    find_preset,
    industrial::{Covering, IndustrialSpec},
};
use reachin_geometry::yarn::visibility::Reference;
use reachin_textile::optics::{
    Filament,
    bundle::{Mode, sample, validate},
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

fn spec() -> IndustrialSpec {
    let mut s = IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap();
    s.covering = Covering::DCY;
    let p = s.scy.take().unwrap();
    s.components[1].filaments = 7;
    s.components[1].linear_density = 8.;
    s.components.push(s.components[1].clone());
    s.components[2].linear_density = 12.;
    s.dcy = Some(DcyProcess {
        draft: p.draft,
        inner_turns_per_m: 900.,
        inner_hand: Hand::S,
        outer_turns_per_m: 1800.,
        outer_hand: Hand::Z,
        reference_mm: p.reference_mm,
        core_kg_m3: p.core_kg_m3,
        inner_kg_m3: p.cover_kg_m3,
        outer_kg_m3: p.cover_kg_m3,
    });
    s
}
fn ray(deg: f32) -> [f32; 3] {
    let (x, z) = deg.to_radians().sin_cos();
    [x, 0., z]
}

fn coupon() -> Filament {
    let scene: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../validation/optical-coupon-v1/scene.json"
    ))
    .unwrap();
    let m = &scene["synthetic_material"];
    let rgb = serde_json::from_value(m["optics_rgb8"].clone()).unwrap();
    Filament::from_v1(
        rgb,
        m["openpbr"]["specular_ior"].as_f64().unwrap() as f32,
        m["openpbr"]["specular_roughness"].as_f64().unwrap() as f32,
        0.048,
        Some(0.),
    )
    .unwrap()
}

#[test]
fn bundle_gpu() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let groups = crate::bundle::preview(&spec()).unwrap();
    let run = || {
        dispatch_sweep(
            &device,
            &queue,
            "bundle_sweep",
            bytemuck::cast_slice(&groups),
            6,
        )
    };
    let rows = run();
    assert_eq!(rows, run());
    let mut err = [0_f32; 5];
    for (i, row) in rows.iter().enumerate() {
        let moving = ray((i % 357) as f32 * 0.5 - 89.);
        let (v, l) = if (i / 357) % 2 == 0 {
            (moving, ray(30.))
        } else {
            (ray(30.), moving)
        };
        let (y, x) = ((i / 714) as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        let (v, l) = ([v[0] * x, v[0] * y, v[2]], [l[0] * x, l[0] * y, l[2]]);
        let r = sample(coupon(), &crate::bundle::lookup(&groups, v, l), v, l).unwrap();
        let b = sample(
            coupon(),
            &crate::bundle::lookup(&groups, v, [-v[0], -v[1], v[2]]),
            v,
            l,
        )
        .unwrap()
        .view;
        for (k, x) in [
            b.hole,
            b.yarn,
            b.reflected,
            b.residual,
            r.directional.unwrap(),
        ]
        .iter()
        .enumerate()
        {
            assert!(row[k].is_finite());
            err[k] = err[k].max((x - row[k]).abs());
        }
    }
    eprintln!("GPU errors {err:?}");
    assert!(err.iter().all(|&x| x < 5e-6));
    let blocked = dispatch_sweep(
        &device,
        &queue,
        "bundle_sweep",
        bytemuck::cast_slice(&Preview::default()),
        6,
    );
    assert_eq!(blocked.len(), rows.len());
    for row in blocked {
        let coverage = coupon().coverage;
        assert!((row[0] - (1. - coverage)).abs() < 1e-6);
        assert_eq!((row[1], row[2], row[4]), (0., 0., 0.));
        assert!((row[3] - coverage).abs() < 1e-6);
    }

    // A single deliberately asymmetric directed support anchor prevents
    // this test from passing merely because the source happened symmetric.
    let mut asymmetric = Preview::default();
    asymmetric[1] = [0.23, 0.25, 0.25, 0.4];
    for j in 0..4 {
        asymmetric[3 + 4 + j] = [0.3, 0.1, 0.15, 0.4];
    }
    let rows = dispatch_sweep(
        &device,
        &queue,
        "bundle_director_probe",
        bytemuck::cast_slice(&asymmetric),
        4,
    );
    assert_eq!(rows.len(), 4 * 357);
    let mut differences = [0_f32; 2];
    let mut positive = 0_f32;
    for i in 0..357 {
        for (k, j) in [0, 2].into_iter().enumerate() {
            let a = rows[j * 357 + i];
            let b = rows[(j + 1) * 357 + i];
            for (a, b) in a.into_iter().zip(b) {
                assert!(a.is_finite() && b.is_finite());
                differences[k] = differences[k].max((a - b).abs());
            }
            positive = positive.max(a[4]);
        }
    }
    eprintln!("director reversal and half-angle branch errors {differences:?}");
    assert!(positive > 0. && differences[0] < 5e-6 && differences[1] < 1e-4);
}

#[test]
fn bundle_selection_skips_ineligible_draws() {
    use reachin_core::{DebugViewMode, StyleProfile, WeaveType};
    let mut r = find_preset("sheer_20d_black").unwrap();
    let mut gpu = StockingRenderer::new(Arc::new(Mutex::new(ViewportState::new(r.clone()))));
    gpu.set_bundle_filter(true);
    assert_eq!(gpu.select_bundle(&r, true), BundleStatus::Off);
    gpu.set_bundle_scattering(true);
    r.style.profile = StyleProfile::AnimeNpr;
    assert_eq!(gpu.select_bundle(&r, true), BundleStatus::RequiresShadedPbr);
    r.style.profile = StyleProfile::PhotorealPbr;
    r.style.debug_view = DebugViewMode::UvGrid;
    assert_eq!(gpu.select_bundle(&r, true), BundleStatus::RequiresShadedPbr);
    r.style.debug_view = DebugViewMode::Shaded;
    assert_eq!(gpu.select_bundle(&r, false), BundleStatus::MissingChart);
    assert!(!gpu.bundle_attempted);
    gpu.bundle_attempted = true;
    gpu.groups = Some(Preview::default());
    assert_eq!(gpu.select_bundle(&r, true), BundleStatus::FilterUnavailable);
    gpu.deviations = [0.1, 0.2];
    r.textile.weave_type = WeaveType::Fishnet;
    assert_eq!(gpu.select_bundle(&r, true), BundleStatus::FilterUnavailable);
    r.textile.weave_type = WeaveType::PlainSheerNylon;
    assert_eq!(gpu.select_bundle(&r, true), BundleStatus::Filtered);
}

#[test]
fn bundle_frame() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial = spec();
    recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
    let industrial = recipe.industrial.clone();
    let mut state = ViewportState::new(recipe);
    state.camera.set_yarn_closeup(0., 0.78);
    state.camera.distance = 0.35;
    let mut renderer = StockingRenderer::new(Arc::new(Mutex::new(state)));
    renderer.prepare(&device, &queue);
    assert_eq!(renderer.drawn_bundle_status(), None);
    let mut run = |enabled| {
        renderer.set_bundle_scattering(enabled);
        let t = Instant::now();
        let a = render_offscreen(&device, &queue, &mut renderer, 512);
        let cold = t.elapsed();
        let material_path = if enabled {
            BundleStatus::Ready
        } else {
            BundleStatus::Off
        };
        assert_eq!(renderer.bundle_status(), material_path);
        assert_eq!(renderer.drawn_bundle_status(), Some((1, material_path)));
        let t = Instant::now();
        for _ in 0..5 {
            let b = render_offscreen(&device, &queue, &mut renderer, 512);
            assert_eq!(a.iter().zip(b).filter(|(x, y)| **x != *y).count(), 0);
        }
        eprintln!(
            "enabled={enabled} cold {cold:?} warm including readback {:?}",
            t.elapsed() / 5
        );
        a
    };
    let a = run(false);
    let b = run(true);
    let c = run(false);
    let warm = run(true);
    assert!(b == warm, "re-enabling changed a fixed frame");
    let changed = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    eprintln!("changed bytes {changed}");
    assert!(a == c && changed > 100);
    drop(run);
    renderer.set_bundle_filter(true);
    let _ = render_offscreen(&device, &queue, &mut renderer, 512);
    assert_eq!(renderer.bundle_status(), BundleStatus::Filtered);
    renderer.set_bundle_filter(false);
    // A valid zero-support table is active, not the unsupported/disabled
    // fallback. Pin the cache key so this test reaches the actual draw.
    renderer.set_bundle_scattering(true);
    renderer.yarn_spec = Some(industrial);
    renderer.groups = Some(Preview::default());
    let zero = render_offscreen(&device, &queue, &mut renderer, 512);
    assert!(zero.iter().zip(&a).filter(|(x, y)| x != y).count() > 100);
    assert_eq!(renderer.bundle_status(), BundleStatus::Ready);
    renderer.groups = None;
    let fallback = render_offscreen(&device, &queue, &mut renderer, 512);
    assert_eq!(fallback, a);
    assert_eq!(renderer.bundle_status(), BundleStatus::UnsupportedYarn);

    // Editing industrial parameters while disabled must evict both positive
    // and negative cache entries. Camera or UI changes alone do not.
    renderer.set_bundle_scattering(false);
    let mut edited = renderer.state.lock().unwrap().recipe.clone();
    edited.industrial.dcy.as_mut().unwrap().outer_turns_per_m = 1600.;
    renderer.state.lock().unwrap().set_recipe(edited);
    assert_eq!(renderer.drawn_bundle_status(), Some((1, BundleStatus::UnsupportedYarn)));
    let _ = render_offscreen(&device, &queue, &mut renderer, 512);
    assert!(!renderer.bundle_attempted && renderer.groups.is_none());
    assert_eq!(renderer.drawn_bundle_status(), Some((2, BundleStatus::Off)));
    renderer.set_bundle_scattering(true);
    let _ = render_offscreen(&device, &queue, &mut renderer, 512);
    assert_eq!(renderer.drawn_bundle_status(), Some((2, BundleStatus::Ready)));
    assert_eq!(renderer.bundle_status(), BundleStatus::Ready);
    if let Some(path) = std::env::var_os("REACHIN_BUNDLE_PAIR") {
        let mut pixels = Vec::new();
        for (x, y) in a.as_chunks::<2048>().0.iter().zip(b.as_chunks::<2048>().0) {
            pixels.extend_from_slice(x);
            pixels.extend_from_slice(y);
        }
        super::tests::save_rgba_png(std::path::Path::new(&path), 1024, 512, &pixels);
    }
}

#[test]
fn bundle_integration() {
    let b = Bundle::from_spec(&spec()).unwrap();
    let geometry = Reference::new(&b, None, 1., 0.).unwrap();
    let record = geometry
        .query(DVec3::new(0., 0.6, 0.8), DVec3::Z, 1024)
        .unwrap();
    let (full, groups) = modes(&b, &record).unwrap();
    let f = coupon();
    let single = [Mode::from_packed([0., 1., 1., 1.])];
    for sweep_light in [false, true] {
        let mut delta = [0_f32; 2];
        for modes in [&full[..], &groups[..], &single[..]] {
            let mut curve = Vec::new();
            for i in 0..357 {
                let moving = ray(i as f32 * 0.5 - 89.);
                let (v, l) = if sweep_light {
                    (ray(30.), moving)
                } else {
                    (moving, ray(30.))
                };
                let r = sample(f, modes, v, l).unwrap();
                let q = sample(f, &groups, v, l).unwrap();
                let d = r.directional.unwrap();
                let a = r.view;
                assert!((a.hole + a.yarn + a.reflected + a.residual - 1.).abs() < 1e-6);
                if modes.len() == full.len() {
                    delta[0] = delta[0].max((d - q.directional.unwrap()).abs());
                    delta[1] = delta[1].max((a.yarn - q.view.yarn).abs());
                }
                curve.push((d, a.hole + a.yarn));
            }
            let peak = (0..357)
                .max_by(|&a, &b| curve[a].0.total_cmp(&curve[b].0))
                .unwrap();
            let half = curve[peak].0 * 0.5;
            let width = curve.iter().filter(|x| x.0 >= half).count() as f32 * 0.5;
            let peaks = curve
                .windows(3)
                .filter(|w| w[1].0 > w[0].0 && w[1].0 >= w[2].0 && w[1].0 >= half)
                .count();
            eprintln!(
                "light={sweep_light} modes={} peak={} height={} width={width} peaks={peaks} T0={}",
                modes.len(),
                peak as f32 * 0.5 - 89.,
                curve[peak].0,
                curve[178].1
            );
        }
        eprintln!("compression D,T {delta:?}");
        assert!(delta[0] < 0.01 && delta[1] < 0.005);
    }
    let incident: Vec<_> = full
        .iter()
        .map(|m| Mode {
            view_r: m.incident_r,
            view_t: 0.,
            ..*m
        })
        .collect();
    for light in [ray(0.), ray(60.)] {
        let mut sum = 0.;
        for i in 0..64 {
            let z = (i as f32 + 0.5) / 64.;
            let r = (1. - z * z).sqrt();
            for j in 0..128 {
                let (y, x) = (std::f32::consts::TAU * (j as f32 + 0.5) / 128.).sin_cos();
                sum += z * sample(f, &full, [x * r, y * r, z], light)
                    .unwrap()
                    .directional
                    .unwrap();
            }
        }
        let energy = sum * std::f32::consts::TAU / (64. * 128. * light[2]);
        // The integrated lobe originates in incident, not view support.
        let cap = sample(f, &incident, light, light).unwrap().view.reflected;
        eprintln!("integral={energy} R={cap}");
        assert!(energy > 0. && energy <= cap + 1e-5);
    }
}

#[test]
fn bundle_directional_visibility() {
    let b = Bundle::from_spec(&spec()).unwrap();
    let geometry = Reference::new(&b, None, 1., 0.).unwrap();
    let preview = crate::bundle::preview(&spec()).unwrap();
    let f = coupon();
    for phi in [0_f32, 45., 90.] {
        let (sy, cx) = phi.to_radians().sin_cos();
        let rotate = |[x, _, z]: [f32; 3]| [x * cx, x * sy, z];
        let mut err = [0_f32; 2];
        for light in [false, true] {
            for angle in [-75., -45., -35., -30., -25., -15., 0., 30., 60., 75.] {
                let (v, l) = if light {
                    (ray(30.), ray(angle))
                } else {
                    (ray(angle), ray(30.))
                };
                let (v, l) = (rotate(v), rotate(l));
                let r = geometry
                    .query(
                        DVec3::from_array(l.map(f64::from)),
                        DVec3::from_array(v.map(f64::from)),
                        1024,
                    )
                    .unwrap();
                let full = modes(&b, &r).unwrap().0;
                let live = sample(f, &full, v, l).unwrap();
                let approx = sample(f, &crate::bundle::lookup(&preview, v, l), v, l).unwrap();
                let d = live.directional.unwrap();
                err[0] = err[0].max((d - approx.directional.unwrap()).abs());
                err[1] = err[1].max((live.view.yarn - approx.view.yarn).abs());
                assert!(d.is_finite() && live.view.residual >= 0.);
                if angle == -30. {
                    eprintln!(
                        "live light={light} at -30 D={d} T={}",
                        live.view.hole + live.view.yarn
                    );
                }
            }
        }
        eprintln!("{phi} interpolated preview vs live D,T {err:?}");
        assert!(err[0] < 0.015 && err[1] < 0.02);
    }
}

#[test]
fn component_attribution_and_phase() {
    let b = Bundle::from_spec(&spec()).unwrap();
    let dirs = Directions::new(&b).unwrap();
    let light = DVec3::new(0., 0.6, 0.8);
    let view = DVec3::Z;
    for phase in [-0.137, 0.137] {
        let geometry = Reference::new(&b, None, 1.3, phase).unwrap();
        let r = geometry.query(light, view, 512).unwrap();
        let atoms = component_modes(&b, &r).unwrap();
        let full = modes(&b, &r).unwrap().0;
        assert_eq!(atoms.iter().map(|a| a.mode).collect::<Vec<_>>(), full);
        assert_eq!(atoms[0].component, 0);
        assert_eq!(atoms[0].mode.angle, 0.);
        for (a, s) in atoms[1..].iter().zip(dirs.at(r.stretch, phase).unwrap()) {
            assert_eq!(a.component, s.layer);
            assert_eq!(a.mode.angle, s.tilt as f32);
            assert_eq!(a.mode.angle.is_sign_positive(), s.tilt.is_sign_positive());
        }
        assert!(atoms[1..8].iter().all(|a| a.mode.angle.is_sign_negative()));
        assert!(atoms[8..].iter().all(|a| a.mode.angle.is_sign_positive()));
        assert!((atoms.iter().map(|a| a.nominal_mass).sum::<f64>() - 1.).abs() < 1e-12);
        assert!((atoms.iter().map(|a| a.view_mass).sum::<f64>() - 1.).abs() < 1e-12);
        for a in &atoms {
            assert!(f64::from(a.mode.view_r.max(a.mode.view_t)) <= a.view_mass + 1e-7);
        }
        validate(&full).unwrap();

        // L/V role exchange does not turn the nominal prior into a projected
        // first-hit measure. The directional density itself is not reciprocal.
        let swap = component_modes(&b, &geometry.query(view, light, 512).unwrap()).unwrap();
        for (a, c) in atoms.iter().zip(swap) {
            assert_eq!(a.nominal_mass, c.nominal_mass);
            assert!((a.mode.incident_r - c.mode.view_r).abs() < 1e-6);
            assert!((a.mode.view_r - c.mode.incident_r).abs() < 1e-6);
        }

        let mut no_aperture = r;
        no_aperture.observed.first = [0.; 3];
        no_aperture.incident.first = [0.; 3];
        assert_eq!(component_modes(&b, &no_aperture).unwrap(), atoms);

        let mut zero = r;
        for l in &mut zero.layers {
            l.incoming = 0.;
            l.outgoing = 0.;
            l.joint = 0.;
        }
        let blocked = component_modes(&b, &zero).unwrap();
        assert!(blocked.iter().all(|a| a.view_mass == 0.
            && a.mode.incident_r == 0.
            && a.mode.view_r == 0.
            && a.mode.view_t == 0.));
        assert!((blocked.iter().map(|a| a.nominal_mass).sum::<f64>() - 1.).abs() < 1e-12);
        let sample = sample(
            coupon(),
            &modes(&b, &zero).unwrap().0,
            [0., 0., 1.],
            [0., 0., 1.],
        )
        .unwrap();
        assert_eq!(sample.view.residual, coupon().coverage);
        assert_eq!(
            (sample.view.reflected, sample.view.yarn, sample.directional),
            (0., 0., Some(0.))
        );
    }
}
