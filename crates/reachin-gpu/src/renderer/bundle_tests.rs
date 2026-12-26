use super::{
    StockingRenderer,
    filament_tests::dispatch_sweep,
    tests::{render_offscreen, request_test_device},
};
mod footprint;
mod layers;
use crate::{ViewportState, bundle::modes};
use glam::DVec3;
use reachin_core::{
    covered::{Bundle, DcyProcess, Hand},
    find_preset,
    industrial::{Covering, IndustrialSpec},
};
use reachin_geometry::yarn::visibility::Reference;
use reachin_textile::optics::{Filament, bundle::sample};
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
    let mut state = ViewportState::new(recipe);
    state.camera.set_yarn_closeup(0., 0.78);
    state.camera.distance = 0.35;
    let mut renderer = StockingRenderer::new(Arc::new(Mutex::new(state)));
    renderer.prepare(&device, &queue);
    let mut run = |enabled| {
        renderer.set_bundle_scattering(enabled);
        let t = Instant::now();
        let a = render_offscreen(&device, &queue, &mut renderer, 512);
        let cold = t.elapsed();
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
    let changed = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    eprintln!("changed bytes {changed}");
    assert!(a == c && changed > 100);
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
    for sweep_light in [false, true] {
        let mut delta = [0_f32; 2];
        for modes in [&full[..], &groups[..], &[[0., 1., 1., 1.]][..]] {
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
        let cap = sample(f, &full, light, light).unwrap().view.reflected;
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
