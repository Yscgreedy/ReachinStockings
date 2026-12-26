use super::*;
use crate::bundle::{
    Preview,
    footprint::{deviations, signal, split},
    preview,
};

const N: usize = 357;
const ROWS: usize = 15;
#[derive(Clone, Copy)]
struct Point {
    p: [f32; 2],
    dx: [f32; 2],
    dy: [f32; 2],
    v: [f32; 3],
    l: [f32; 3],
}

fn trajectory(row: usize, i: usize) -> Point {
    let t = i as f32;
    let theta = [0_f32, 55., 80.][row % 3];
    let mu = theta.to_radians().cos();
    let mut v = ray(8. - theta);
    let mut p = [0.173, 0.062];
    let width = match row / 3 {
        0 | 1 => {
            v = ray(t * 0.5 - 89.);
            if row < 3 { 0.02 } else { 0.52 }
        }
        2 => 0.008 * 2_f32.powf(t / 51.),
        3 => {
            p[0] += t * 0.19 / (32. * mu);
            p[1] += t * 0.125 * 0.19 / 32.;
            0.19
        }
        _ => {
            p[0] += t * 0.49 / mu;
            p[1] += t * 0.125 * 0.49;
            0.49
        }
    };
    Point {
        p,
        dx: [width / mu, 0.125 * width],
        dy: [-0.17 * width, width],
        v,
        l: ray(if row < 6 { 30. } else { theta }),
    }
}

// Tensor midpoint integration on [-6 sigma,6 sigma]^2. Separate the
// cosine using symmetry of the Gaussian weights, no analytic attenuation.
fn quadrature(a: Point) -> f32 {
    let integrate = |d: f32| {
        let (mut sum, mut norm) = (0., 0.);
        for i in 0..192 {
            let x = (i as f64 + 0.5) / 16. - 6.;
            let w = (-0.5 * x * x).exp();
            sum += w * (x * 0.6 * f64::from(d) * std::f64::consts::TAU * 2.).cos();
            norm += w;
        }
        sum / norm
    };
    let wave = |k: usize| {
        (2. * std::f64::consts::TAU * f64::from(a.p[k])).cos()
            * integrate(a.dx[k])
            * integrate(a.dy[k])
    };
    (0.5 * (wave(1) - wave(0))) as f32
}
fn evaluate(table: &Preview, sd: [f32; 2], q: Point, w: f32, f: Filament) -> [f32; 5] {
    let [x, y, z] = q.v;
    let r = sample(f, &split(table, sd, w, q.v, q.l), q.v, q.l).unwrap();
    let b = sample(f, &split(table, sd, w, q.v, [-x, -y, z]), q.v, q.l)
        .unwrap()
        .view;
    [
        b.hole,
        b.yarn,
        b.reflected,
        b.residual,
        r.directional.unwrap(),
    ]
}

fn peak(curve: &[f32]) -> (usize, usize) {
    let i = (0..N)
        .max_by(|&a, &b| curve[a].total_cmp(&curve[b]))
        .unwrap();
    (i, curve.iter().filter(|&&x| x >= 0.5 * curve[i]).count())
}

#[test]
fn footprint_reference() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let s = spec();
    let table = preview(&s).unwrap();
    let sd = deviations(&s).unwrap();
    let f = coupon();
    let mut input = table.to_vec();
    input.push([sd[0], sd[1], 0., 0.]);
    let points: Vec<_> = (0..ROWS * N).map(|i| trajectory(i / N, i % N)).collect();
    for q in &points {
        input.extend([
            [q.p[0], q.p[1], q.dx[0], q.dx[1]],
            [q.dy[0], q.dy[1], 0., 0.],
            [q.v[0], q.v[1], q.v[2], 0.],
            [q.l[0], q.l[1], q.l[2], 0.],
        ]);
    }
    let rows = dispatch_sweep(
        &device,
        &queue,
        "footprint_sweep",
        bytemuck::cast_slice(&input),
        ROWS,
    );
    let mut max_err = [0_f32; 3];
    let mut drift = 0_f32;
    let mut steps = [0_f32; 3];
    let mut raw = [0_f32; 3];
    for row in 0..ROWS {
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        let mut residuals = Vec::new();
        let mut unfiltered = Vec::new();
        for i in row * N..(row + 1) * N {
            let q = points[i];
            let w = signal(q.p, q.dx, q.dy);
            let t = 0.5 + 0.5 * quadrature(q);
            let a = evaluate(&table, sd, q, -1., f);
            let b = evaluate(&table, sd, q, 1., f);
            let cpu = evaluate(&table, sd, q, w, f);
            let reference: [f32; 5] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
            let gpu = rows[i];
            assert!(gpu.iter().all(|x| x.is_finite()));
            for k in 0..5 {
                max_err[0] = max_err[0].max((cpu[k] - reference[k]).abs());
                max_err[1] = max_err[1].max((cpu[k] - gpu[k]).abs());
            }
            max_err[2] = max_err[2].max((gpu[5] - w).abs());
            assert!((gpu[..4].iter().sum::<f32>() - 1.).abs() < 2e-6);
            let y = |r: &[f32]| r[4] + 0.18 * (r[0] + r[1]);
            residuals.push(y(&gpu) - y(&reference));
            unfiltered.push(
                y(&evaluate(&table, sd, q, signal(q.p, [0.; 2], [0.; 2]), f)) - y(&reference),
            );
            actual.push(gpu[4]);
            expected.push(reference[4]);
        }
        drift = drift.max((residuals.iter().sum::<f32>() / N as f32).abs());
        if row < 6 {
            let (i, w) = peak(&actual);
            let (j, z) = peak(&expected);
            assert!((actual[i] - expected[j]).abs() < 5e-6);
            assert!(i.abs_diff(j) <= 1 && w.abs_diff(z) <= 1);
            eprintln!("row {row} peak {i}/{j}, bins {w}/{z}");
        } else {
            let k = row / 3 - 2;
            let metric = |r: &[f32]| {
                if k == 2 {
                    let mean = r.iter().sum::<f32>() / N as f32;
                    (r.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / N as f32).sqrt()
                } else {
                    r.windows(2)
                        .map(|p| (p[1] - p[0]).abs())
                        .fold(0_f32, f32::max)
                }
            };
            steps[k] = steps[k].max(metric(&residuals));
            raw[k] = raw[k].max(metric(&unfiltered));
        }
    }
    eprintln!(
        "sd {sd:?} quadrature/GPU/wave {max_err:?} mean drift {drift} zoom/motion/moire {steps:?} point {raw:?}"
    );
    assert!(max_err[0] < 2e-6 && max_err[1] < 5e-6 && max_err[2] < 2e-5 && drift < 1e-6);
    assert!(steps.iter().all(|&x| x < 5e-6));
    assert!(raw[1] > 1e-5 && raw[2] > 1e-5);
}

#[test]
fn footprint_periodic_large_cells() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let s = spec();
    let table = preview(&s).unwrap();
    let sd = deviations(&s).unwrap();
    let zero = [0.; 2];
    let mut cases = Vec::new();
    let mut add = |p, represented_phase, dx, dy| {
        cases.push((Point { p, dx, dy, v: ray(40.), l: ray(-20.) }, represented_phase));
    };
    for (p, dx, dy) in [
        ([0.125, 0.], zero, zero),
        ([0.125, -0.25], [0.03125, 0.25], [-0.125, 0.0625]),
    ] {
        for origin in [-1e6, -2160., -400., 0., 400., 2160., 1e6] {
            add([p[0] + origin, p[1] - origin], p, dx, dy);
        }
    }
    for p in [[-1. / 2048., 0.25], [1. / 2048., -0.25], [0.5, -0.5]] {
        for origin in [-2160., 2160.] {
            add([p[0] + origin, p[1] - origin], p, [0.03125, 0.25], [-0.125, 0.0625]);
        }
    }
    add([2160.25, -400.], [0.25, 0.], [1., 0.], zero);
    for extreme in [-f32::MAX, -1e38, 1e38, f32::MAX] {
        add([0.125, extreme], [0.125, 0.], zero, zero);
        add([extreme, 0.125], [0., 0.125], zero, zero);
    }
    // Both lifts of the same unoriented director must retain identical
    // support and optical outputs, including both signed endpoint branches.
    let count = cases.len();
    let flip = |[x, y, z]: [f32; 3]| [-x, -y, z];
    let lifts: Vec<_> = cases.iter().map(|(q, phase)| {
        (Point { v: flip(q.v), l: flip(q.l), ..*q }, *phase)
    }).collect();
    cases.extend(lifts);
    assert!(cases.len() <= N);
    // Reuse the fixed-width production shader sweep; a single row is enough.
    let mut input = table.to_vec();
    input.push([sd[0], sd[1], 0., 0.]);
    for i in 0..N {
        let (q, _) = cases[i % cases.len()];
        input.extend([
            [q.p[0], q.p[1], q.dx[0], q.dx[1]],
            [q.dy[0], q.dy[1], 0., 0.],
            [q.v[0], q.v[1], q.v[2], 0.],
            [q.l[0], q.l[1], q.l[2], 0.],
        ]);
    }
    let rows = dispatch_sweep(&device, &queue, "footprint_sweep", bytemuck::cast_slice(&input), 1);
    assert_eq!(rows.len(), N);
    let f = coupon();
    for (i, gpu) in rows.iter().enumerate() {
        let (q, phase) = cases[i % cases.len()];
        let w = signal(phase, q.dx, q.dy);
        assert!((signal(q.p, q.dx, q.dy) - w).abs() < 1e-6, "CPU case {i}");
        assert!(gpu.iter().all(|x| x.is_finite()), "nonfinite GPU case {i}");
        assert!((gpu[5] - w).abs() < 2e-5, "GPU phase case {i}: {} != {w}", gpu[5]);
        let expected = evaluate(&table, sd, q, w, f);
        for k in 0..5 {
            assert!((gpu[k] - expected[k]).abs() < 5e-6, "GPU optical case {i}, channel {k}");
        }
        assert!((gpu[..4].iter().sum::<f32>() - 1.).abs() < 2e-6);
    }
    for i in 0..count {
        for k in 0..6 {
            assert!((rows[i][k] - rows[i + count][k]).abs() < 5e-6,
                    "director lift GPU case {i}, channel {k}");
        }
    }
}

#[test]
fn footprint_layer_mass() {
    let s = spec();
    let table = preview(&s).unwrap();
    let sd = deviations(&s).unwrap();
    let v = ray(40.);
    let l = ray(-20.);
    let f = coupon();
    let positive = split(&table, sd, 1., v, l);
    let negative = split(&table, sd, -1., v, l);
    for w in [-1., -0.2, 0., 0.6, 1.] {
        let groups = split(&table, sd, w, v, l);
        validate(&groups).unwrap();
        let flip = |[x, y, z]: [f32; 3]| [-x, -y, z];
        let other_lift = split(&table, sd, w, flip(v), flip(l));
        for (a, b) in groups.iter().zip(&other_lift) {
            for (x, y) in a.packed().iter().zip(b.packed()) {
                assert!((*x - y).abs() < 1e-6);
            }
        }
        let plus = 0.5 * (1. + w);
        for (i, m) in groups.iter().enumerate() {
            let (endpoint, weight) = if i < 3 {
                (positive[i], plus)
            } else {
                (negative[i], 1. - plus)
            };
            assert_eq!(m.angle, endpoint.angle);
            for (actual, full) in m.packed()[1..].iter().zip(&endpoint.packed()[1..]) {
                assert!((*actual - weight * full).abs() < 1e-6);
            }
        }
        let a = sample(f, &groups, v, l).unwrap();
        let b = sample(Filament { axis_rad: Some(std::f32::consts::PI), ..f }, &groups, v, l).unwrap();
        assert!((a.directional.unwrap() - b.directional.unwrap()).abs() < 1e-6);
        assert!((a.view.hole + a.view.yarn + a.view.reflected + a.view.residual - 1.).abs() < 2e-6);
    }
    // A zero but active support table is not the legacy fallback, and
    // retains the covered residual without inventing transmission/reflection.
    let zero = split(&Preview::default(), sd, 0.6, v, l);
    let z = sample(f, &zero, v, l).unwrap();
    assert_eq!(z.view.residual, f.coverage);
    assert_eq!((z.view.yarn, z.view.reflected, z.directional), (0., 0., Some(0.)));
    let direct = sample(f, &crate::bundle::lookup(&table, v, l), v, l).unwrap();
    let off = sample(f, &split(&table, [0.; 2], 0., v, l), v, l).unwrap();
    assert!((direct.view.yarn - off.view.yarn).abs() < 1e-6);
    assert!((direct.view.reflected - off.view.reflected).abs() < 1e-6);
    assert!((direct.directional.unwrap() - off.directional.unwrap()).abs() < 1e-6);
}

#[test]
fn footprint_frames() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let s = spec();
    let start = Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(deviations(std::hint::black_box(&s)).unwrap());
    }
    eprintln!("deviation build {:?}", start.elapsed() / 1000);
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial = s;
    recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
    let state = Arc::new(Mutex::new(ViewportState::new(recipe)));
    let mut renderer = StockingRenderer::new(state.clone());
    renderer.prepare(&device, &queue);
    renderer.set_bundle_scattering(true);
    let mut render = |enabled: bool| {
        renderer.set_bundle_filter(enabled);
        let pose = |i: usize| {
            let mut shared = state.lock().unwrap();
            shared.camera.set_yarn_closeup(0., 0.78);
            shared.camera.distance = 0.065 * 2_f32.powf(i as f32 / 8.);
            shared.camera.yaw += 0.0002 * (i as f32 * 0.7).sin();
        };
        let mut frames = Vec::new();
        for i in 0..33 {
            pose(i);
            frames.push(render_offscreen(&device, &queue, &mut renderer, 512));
        }
        for i in [0, 16, 32] {
            pose(i);
            let now = Instant::now();
            for _ in 0..16 {
                assert!(frames[i] == render_offscreen(&device, &queue, &mut renderer, 512));
            }
            eprintln!("filter={enabled} frame {i} warm {:?}", now.elapsed() / 16);
        }
        frames
    };
    let baseline = render(false);
    let filtered = render(true);
    let mut changes = 0;
    for (a, b) in baseline.iter().zip(&filtered) {
        changes += a.iter().zip(b).filter(|(x, y)| x != y).count();
    }
    eprintln!("changed bytes {changes}");
    assert!(changes > 100 && baseline == render(false));
}
