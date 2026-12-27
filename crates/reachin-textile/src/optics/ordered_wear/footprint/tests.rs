use super::*;
use std::{
    cell::Cell,
    f64::consts::{FRAC_PI_2, PI},
};

const WHITE: Rgb = [1.; 3];
const BLACK: Rgb = [0.; 3];
const P: f64 = 0.001;

fn close(x: f64, y: f64, tolerance: f64) {
    assert!(
        (x - y).abs() <= tolerance,
        "{x:.12e} vs {y:.12e} (tol {tolerance:e})"
    );
}

fn close_rgb(x: Rgb, y: Rgb, tolerance: f64) {
    for (x, y) in x.into_iter().zip(y) {
        close(x, y, tolerance);
    }
}

fn material(hole: bool, t: Rgb, r: Rgb) -> RayMaterial {
    let face = YarnFace::new(t, r, Some(r)).unwrap();
    RayMaterial {
        hole,
        front: face,
        back: face,
    }
}

fn stripe(uv: [f64; 2]) -> Result<RayMaterial, &'static str> {
    Ok(material(uv[0] < 0.5, [0.4, 0.5, 0.6], [0.1, 0.2, 0.3]))
}

fn net(uv: [f64; 2]) -> Result<RayMaterial, &'static str> {
    Ok(material(
        uv[0] < 0.5 && uv[1] < 0.5,
        [0.3, 0.5, 0.7],
        [0.12, 0.23, 0.13],
    ))
}

fn chart() -> PeriodicChart {
    PeriodicChart {
        origin_m: [0.; 2],
        period_m: [P; 2],
        phase_cycles: [0.; 2],
        rotation_rad: 0.,
        strain: [[1., 0.], [0., 1.]],
        mirror: [false; 2],
    }
}

fn view() -> PlanarFootprint {
    PlanarFootprint {
        center_m: [P * 0.5; 2],
        axes_m: [[P, 0.], [0., P]],
        separation_m: 0.,
        ray_direction: [0., 0., 1.],
    }
}

fn layer<'a>(
    id: &'a str,
    sample: &'a dyn Fn([f64; 2]) -> Result<RayMaterial, &'static str>,
) -> Layer<'a> {
    Layer {
        id,
        chart: chart(),
        provenance: Provenance::Synthetic,
        minimum_feature_cycles: 0.5,
        sample,
    }
}

fn run(
    v: PlanarFootprint,
    o: &Layer<'_>,
    i: Option<&Layer<'_>>,
    n: usize,
) -> Result<RefinedFootprint, UnknownReason> {
    refine(
        v,
        o,
        i,
        n,
        if i.is_some() { 2 } else { 0 },
        WHITE,
        [0.4, 0.3, 0.2],
    )
}

fn closure(m: &FootprintMean) {
    for b in [m.response.inward, m.response.outward] {
        close_rgb(b.channel_sums(), WHITE, super::super::ENERGY_TOLERANCE);
        b.packed().unwrap();
    }
    let j = m.response.joint;
    close(
        j.both_holes + j.outer_hole_only + j.inner_hole_only + j.both_yarn,
        1.,
        1e-12,
    );
}

#[test]
fn stripes_exact_aligned_antiphase_and_rotated_controls() {
    let o = layer("outer", &stripe);
    let mut i = layer("inner", &stripe);
    for (label, angle, phase_cycles, expected) in [
        ("aligned", 0., [0., 0.], 0.5),
        ("anti", 0., [0.5, 0.], 0.),
        ("quarter", FRAC_PI_2, [0., 0.], 0.25),
        ("half", PI, [0., 0.], 0.),
    ] {
        i.chart.rotation_rad = angle;
        i.chart.phase_cycles = phase_cycles;
        let r = run(view(), &o, Some(&i), 16).unwrap();
        assert_eq!(
            (r.coarse_side, r.fine_side, r.rays_evaluated),
            (16, 32, 1280)
        );
        let m = r.mean;
        close(m.outer_hole, 0.5, 1e-6);
        close(m.inner_hole.unwrap(), 0.5, 1e-6);
        close(m.both_holes, expected, 1e-6);
        close(m.independent_intersection.unwrap(), 0.25, 1e-6);
        close(m.covariance.unwrap(), expected - 0.25, 1e-6);
        close(m.response.inward.hole, expected, 1e-6);
        close(m.response.outward.hole, expected, 1e-6);
        closure(&m);
        assert!(r.max_delta <= REFINEMENT_TOLERANCE);
        println!(
            "FOOTPRINT_STRIPES {label} H={:.9}/{:.9} joint={:.9} independent={:.9} covariance={:+.9} delta={:.3e}",
            m.outer_hole,
            m.inner_hole.unwrap(),
            m.both_holes,
            m.independent_intersection.unwrap(),
            m.covariance.unwrap(),
            r.max_delta
        );
    }
}

#[test]
fn parallax_single_identity_and_direction_rescaling() {
    let o = layer("outer", &stripe);
    let i = layer("inner", &stripe);
    let mut v = view();
    v.ray_direction = [1., 0., 1.];
    let zero = run(v, &o, Some(&i), 16).unwrap();
    close(zero.mean.both_holes, 0.5, 1e-6);
    v.separation_m = 0.5 * P;
    let half = run(v, &o, Some(&i), 16).unwrap();
    close(half.mean.both_holes, 0., 1e-6);
    v.ray_direction = [100., 0., 100.];
    assert_eq!(half, run(v, &o, Some(&i), 16).unwrap());
    // A valid oblique near-edge-on ray still intersects the same half pitch.
    v.ray_direction = [20., 0., 1.];
    v.separation_m = P / 40.;
    let oblique = run(v, &o, Some(&i), 16).unwrap();
    close(oblique.mean.both_holes, 0., 1e-6);
    // Moving along the orthogonal stripe direction must not change overlap.
    v.ray_direction = [0., 1., 1.];
    let along = run(v, &o, Some(&i), 16).unwrap();
    close(along.mean.both_holes, 0.5, 1e-6);
    closure(&half.mean);
    closure(&along.mean);

    let single = run(view(), &o, None, 16).unwrap().mean;
    let mat = stripe([0.75, 0.]).unwrap();
    let direct = sample_single(
        Piece::new(0.5, mat.front, mat.back, Provenance::Synthetic).unwrap(),
        WHITE,
        [0.4, 0.3, 0.2],
    )
    .unwrap();
    assert_eq!(single.layer_ids, [Some("outer".into()), None]);
    assert_eq!(single.response.sources[1], None);
    assert_eq!(
        (
            single.inner_hole,
            single.independent_intersection,
            single.covariance
        ),
        (None, None, None)
    );
    close(single.both_holes, single.outer_hole, 1e-12);
    close_rgb(
        single.response.inward.total_transmission(),
        direct.inward.total_transmission(),
        1e-12,
    );
    close_rgb(
        single.response.outward.total_reflection(),
        direct.outward.total_reflection(),
        1e-12,
    );
    closure(&single);
    println!(
        "FOOTPRINT_PARALLAX zero={} half_pitch={} orthogonal={} single={}",
        zero.mean.both_holes, half.mean.both_holes, along.mean.both_holes, single.both_holes
    );
}

#[test]
fn independent_affine_chart_oracle_mirror_seam_and_large_phase() {
    let mut c = chart();
    c.origin_m = [0.03, -0.017];
    c.period_m = [2. * P, 0.7 * P];
    c.phase_cycles = [0.25, 0.125];
    c.strain = [[1.6, 0.35], [-0.2, 1.1]];
    c.rotation_rad = 0.63;
    // Independent forward world mapping: relaxed material cycles then F, R,
    // and origin. The tested routine must invert and reduce it.
    let forward = |uv: [f64; 2]| {
        let [x, y] = [uv[0] * c.period_m[0], uv[1] * c.period_m[1]];
        let [a, b] = [
            c.strain[0][0] * x + c.strain[0][1] * y,
            c.strain[1][0] * x + c.strain[1][1] * y,
        ];
        let (sn, cs) = c.rotation_rad.sin_cos();
        [
            cs * a - sn * b + c.origin_m[0],
            sn * a + cs * b + c.origin_m[1],
        ]
    };
    let a = forward([0., 0.]);
    let b = forward([1., 0.]);
    let d = forward([0., 1.]);
    let v = PlanarFootprint {
        center_m: forward([0.5, 0.5]),
        axes_m: [[b[0] - a[0], b[1] - a[1]], [d[0] - a[0], d[1] - a[1]]],
        ..view()
    };
    let p = ProjectedChart::new(c, v, [Bounded::exact(0.); 2], 0).unwrap();
    for xy in [[-0.43, 0.35], [0.11, -0.37], [0.4999, -0.4999], [1.1, -2.3]] {
        let actual = p.coordinate(xy).unwrap();
        for k in 0..2 {
            let want = (xy[k] + 0.5 + c.phase_cycles[k]).rem_euclid(1.);
            close(actual[k], want, 1e-12);
        }
    }
    let mut mirrored = c;
    mirrored.mirror[0] = true;
    let pm = ProjectedChart::new(mirrored, v, [Bounded::exact(0.); 2], 1).unwrap();
    let actual = pm.coordinate([0.13, -0.1]).unwrap();
    close(
        actual[0],
        (-0.63_f64 + c.phase_cycles[0]).rem_euclid(1.),
        1e-12,
    );
    close(actual[1], 0.4 + c.phase_cycles[1], 1e-12);
    let mut large = c;
    large.phase_cycles[0] += 1_048_576.;
    large.phase_cycles[1] -= 2_097_152.;
    let pl = ProjectedChart::new(large, v, [Bounded::exact(0.); 2], 0).unwrap();
    assert_eq!(p.coordinate([0.13, -0.1]), pl.coordinate([0.13, -0.1]));

    let mut o = layer("outer", &stripe);
    o.chart = c;
    let mut i = layer("inner", &stripe);
    i.chart = large;
    let aligned = run(v, &o, Some(&i), 32).unwrap();
    close(aligned.mean.both_holes, 0.5, 1e-6);
    i.chart.phase_cycles[0] += 0.5;
    let anti = run(v, &o, Some(&i), 32).unwrap();
    close(anti.mean.both_holes, 0., 1e-6);
    println!(
        "FOOTPRINT_AFFINE F={:?} periods={:?} large_phase_aligned={} anti={}",
        c.strain, c.period_m, aligned.mean.both_holes, anti.mean.both_holes
    );
}

/// Closed-form stripe intervals [start,end) in a fixed x-range. Independent of
/// the chart/ray code or any sample grid; pair overlap uses interval clipping.
fn stripe_intervals(period: f64, start: f64, end: f64) -> Vec<(f64, f64)> {
    let lo = (start / period).floor() as i32 - 1;
    let hi = (end / period).ceil() as i32 + 1;
    (lo..hi)
        .filter_map(|k| {
            let a = start.max(f64::from(k) * period);
            let b = end.min((f64::from(k) + 0.5) * period);
            (a < b).then_some((a, b))
        })
        .collect()
}

#[test]
fn near_frequency_exact_interval_oracle_and_rotated_net_reference() {
    // Ten and eleven periods in the same view width. 220 grid points resolve
    // every interval boundary (a separate analytical construction).
    let mut v = view();
    let width = 10. * P;
    v.center_m = [width / 2., P / 2.];
    v.axes_m = [[width, 0.], [0., P]];
    let o = layer("outer", &stripe);
    let mut i = layer("inner", &stripe);
    i.chart.period_m[0] = width / 11.;
    let lengths = |period| stripe_intervals(period, 0., width);
    let (a, b) = (lengths(P), lengths(i.chart.period_m[0]));
    let joint = a
        .iter()
        .flat_map(|&(a0, a1)| {
            b.iter()
                .map(move |&(b0, b1)| (a1.min(b1) - a0.max(b0)).max(0.))
        })
        .sum::<f64>()
        / width;
    let r = run(v, &o, Some(&i), 220).unwrap();
    close(r.mean.both_holes, joint, 1e-6);
    close(r.mean.outer_hole, 0.5, 1e-6);
    close(r.mean.inner_hole.unwrap(), 0.5, 1e-6);
    closure(&r.mean);
    println!(
        "FOOTPRINT_NEAR_FREQ periods=10/11 analytic={joint:.9} shared={:.9} delta={:.3e}",
        r.mean.both_holes, r.max_delta
    );

    // Independently count holes for square net supports and a non-right-angle
    // rotation. The dense oracle projects physical metres directly, not via
    // the implementation's prepared center or per-ray optical solver.
    let mut view2 = view();
    view2.center_m = [2. * P, 2. * P];
    view2.axes_m = [[4. * P, 0.], [0., 4. * P]];
    view2.ray_direction = [0.22, -0.11, 1.];
    view2.separation_m = 0.15 * P;
    let outer = layer("net-a", &net);
    let mut inner = layer("net-b", &net);
    inner.chart.rotation_rad = 0.071;
    inner.chart.period_m = [0.97 * P, 1.04 * P];
    inner.chart.phase_cycles = [0.17, 0.13];
    let n = 1024usize;
    let mut joint_count = 0usize;
    let (sn, cs) = inner.chart.rotation_rad.sin_cos();
    for y in 0..n {
        for x in 0..n {
            let w = [
                (x as f64 + 0.5) * 4. * P / n as f64,
                (y as f64 + 0.5) * 4. * P / n as f64,
            ];
            let oh = (w[0] / P).rem_euclid(1.) < 0.5 && (w[1] / P).rem_euclid(1.) < 0.5;
            let q = [
                w[0] + view2.separation_m * 0.22,
                w[1] - view2.separation_m * 0.11,
            ];
            let u = ((cs * q[0] + sn * q[1]) / inner.chart.period_m[0]
                + inner.chart.phase_cycles[0])
                .rem_euclid(1.);
            let v = ((-sn * q[0] + cs * q[1]) / inner.chart.period_m[1]
                + inner.chart.phase_cycles[1])
                .rem_euclid(1.);
            joint_count += usize::from(oh && u < 0.5 && v < 0.5);
        }
    }
    let oracle = joint_count as f64 / (n * n) as f64;
    let r = run(view2, &outer, Some(&inner), 256).expect("frozen rotated net converges");
    close(r.mean.both_holes, oracle, 1e-3);
    closure(&r.mean);
    assert!(r.max_delta <= REFINEMENT_TOLERANCE);
    println!(
        "FOOTPRINT_ROTATED_NET joint={:.9} independent={:.9} oracle={oracle:.9} max_delta={:.3e}",
        r.mean.both_holes,
        r.mean.independent_intersection.unwrap(),
        r.max_delta
    );
}

#[test]
fn per_ray_material_correlation_absorption_order_and_reflection_attribution() {
    // Always yarn but spatially different transmission on left and right.
    // If the implementation averages coefficients first, it gets .25 rather
    // than the correct matched .34 or opposite .16.
    let make = |uv: [f64; 2]| {
        Ok(material(
            false,
            if uv[0] < 0.5 { [0.2; 3] } else { [0.8; 3] },
            BLACK,
        ))
    };
    let o = layer("outer", &make);
    let mut i = layer("inner", &make);
    let same = run(view(), &o, Some(&i), 32).unwrap().mean;
    close_rgb(same.response.inward.total_transmission(), [0.34; 3], 1e-12);
    close_rgb(same.response.inward.total_loss(), [0.66; 3], 1e-12);
    i.chart.phase_cycles[0] = 0.5;
    let opposite = run(view(), &o, Some(&i), 32).unwrap().mean;
    close_rgb(
        opposite.response.inward.total_transmission(),
        [0.16; 3],
        1e-12,
    );
    let swapped = run(view(), &i, Some(&o), 32).unwrap().mean;
    close_rgb(
        opposite.response.inward.total_transmission(),
        swapped.response.inward.total_transmission(),
        1e-12,
    );
    closure(&same);
    closure(&opposite);
    closure(&swapped);

    let r: fn([f64; 2]) -> Result<RayMaterial, &'static str> =
        |_| Ok(material(false, [0.35, 0.55, 0.45], [0.45, 0.1, 0.15]));
    let b: fn([f64; 2]) -> Result<RayMaterial, &'static str> =
        |_| Ok(material(false, [0.5, 0.4, 0.25], [0.1, 0.2, 0.65]));
    let red = layer("red", &r);
    let blue = layer("blue", &b);
    let rb = run(view(), &red, Some(&blue), 16).unwrap().mean;
    let br = run(view(), &blue, Some(&red), 16).unwrap().mean;
    assert_ne!(
        rb.response.inward.total_reflection(),
        br.response.inward.total_reflection()
    );
    for (m, a, b) in [(&rb, &r, &b), (&br, &b, &r)] {
        let a = a([0.; 2]).unwrap();
        let b = b([0.; 2]).unwrap();
        let direct = sample_two(
            Piece::new(0., a.front, a.back, Provenance::Synthetic).unwrap(),
            Piece::new(0., b.front, b.back, Provenance::Synthetic).unwrap(),
            0.,
            2,
            WHITE,
            [0.4, 0.3, 0.2],
        )
        .unwrap();
        for (actual, expected) in m.response.inward.layers.iter().zip(direct.inward.layers) {
            close_rgb(actual.first_reflection, expected.first_reflection, 1e-12);
            close_rgb(
                actual.repeated_reflection,
                expected.repeated_reflection,
                1e-12,
            );
            close_rgb(actual.loss, expected.loss, 1e-12);
        }
        closure(m);
    }
    println!(
        "FOOTPRINT_OPTICS same_T={} opposite_T={} rgb_rb={:?} rgb_br={:?}",
        same.response.inward.total_transmission()[0],
        opposite.response.inward.total_transmission()[0],
        rb.response.inward.total_reflection(),
        br.response.inward.total_reflection()
    );
}

#[test]
fn fail_closed_geometry_sampling_and_unconverged() {
    let o = layer("outer", &stripe);
    let i = layer("inner", &stripe);
    let duplicate = layer("outer", &stripe);
    assert_eq!(
        run(view(), &o, Some(&duplicate), 16),
        Err(UnknownReason::InvalidLayerIdentity)
    );
    let mut v = view();
    v.ray_direction = [1., 0., 1e-4];
    assert!(matches!(
        run(v, &o, Some(&i), 16),
        Err(UnknownReason::NearGrazing { .. })
    ));
    v.ray_direction = [0., 0., -1.];
    assert_eq!(
        run(v, &o, Some(&i), 16),
        Err(UnknownReason::InvalidFootprint)
    );
    v = view();
    v.axes_m = [[P, 0.], [P, 0.]];
    assert_eq!(
        run(v, &o, Some(&i), 16),
        Err(UnknownReason::InvalidFootprint)
    );
    v = view();
    v.separation_m = -P;
    assert_eq!(
        run(v, &o, Some(&i), 16),
        Err(UnknownReason::InvalidFootprint)
    );
    let mut invalid = layer("inner", &stripe);
    invalid.chart.strain = [[1., 2.], [2., 4.]];
    assert_eq!(
        run(view(), &o, Some(&invalid), 16),
        Err(UnknownReason::InvalidChart { layer: 1 })
    );
    invalid.chart = chart();
    invalid.chart.strain[0][0] = -1.;
    assert_eq!(
        run(view(), &o, Some(&invalid), 16),
        Err(UnknownReason::InvalidChart { layer: 1 })
    );
    invalid.chart = chart();
    invalid.chart.phase_cycles[0] = MAX_CYCLES + 1.;
    assert_eq!(
        run(view(), &o, Some(&invalid), 16),
        Err(UnknownReason::UnresolvablePhase { layer: 1 })
    );
    invalid.chart = chart();
    invalid.chart.period_m[0] = f64::NAN;
    assert_eq!(
        run(view(), &o, Some(&invalid), 16),
        Err(UnknownReason::InvalidChart { layer: 1 })
    );
    assert_eq!(
        run(view(), &o, Some(&i), usize::MAX),
        Err(UnknownReason::SamplingBudget)
    );
    assert!(matches!(
        run(view(), &o, Some(&i), 2),
        Err(UnknownReason::Underresolved { .. })
    ));
    assert!(matches!(
        refine(view(), &o, Some(&i), 16, 0, [-1., 0., 0.], BLACK),
        Err(UnknownReason::Optical(_))
    ));

    let calls = Cell::new(0);
    let broken = |p: [f64; 2]| {
        calls.set(calls.get() + 1);
        if p[0] > 0.5 {
            Err("missing coverage")
        } else {
            stripe(p)
        }
    };
    let broken = layer("broken", &broken);
    assert_eq!(
        run(view(), &o, Some(&broken), 16),
        Err(UnknownReason::Sample {
            layer: 1,
            reason: "missing coverage"
        })
    );
    assert!(calls.get() > 1 && calls.get() < 16 * 16);
    let threshold = |p: [f64; 2]| Ok(material(p[0] < 0.28, [0.4; 3], BLACK));
    let mut unstable = layer("unstable", &threshold);
    unstable.minimum_feature_cycles = 0.28;
    let e = run(view(), &o, Some(&unstable), 16).unwrap_err();
    match e {
        UnknownReason::Unconverged {
            coarse_side,
            fine_side,
            max_delta,
        } => {
            assert_eq!((coarse_side, fine_side), (16, 32));
            close(max_delta, 0.03125, 1e-12);
            println!(
                "FOOTPRINT_REFUSAL unresolved threshold coarse={coarse_side} fine={fine_side} delta={max_delta:.9}"
            );
        }
        _ => panic!("wanted explicit convergence refusal, got {e:?}"),
    }
}

#[test]
fn unknown_radiance_and_singular_cavity_are_not_erased_by_mean() {
    let unknown = |_| {
        let face = YarnFace::new([0.4; 3], [0.2; 3], None).unwrap();
        Ok(RayMaterial {
            hole: false,
            front: face,
            back: face,
        })
    };
    let o = layer("outer", &stripe);
    let i = layer("inner", &unknown);
    let m = run(view(), &o, Some(&i), 16).unwrap().mean;
    assert_eq!(m.response.radiance.inner_reflection, None);
    assert_eq!(m.response.radiance.combined_first_order, None);
    assert!(m.response.radiance.outer_reflection.is_some());
    closure(&m);

    // A caller that understates a small directional unknown cannot make the
    // accepted refinement silently change availability. Fine sees it only.
    let spot = |p: [f64; 2]| {
        let face = YarnFace::new([0.4; 3], [0.2; 3], (p[0] >= 0.02).then_some([0.2; 3])).unwrap();
        Ok(RayMaterial {
            hole: false,
            front: face,
            back: face,
        })
    };
    let spot = layer("spot", &spot);
    assert_eq!(
        run(view(), &o, Some(&spot), 16),
        Err(UnknownReason::RefinementSupportChanged)
    );

    let perfect = YarnFace::new(BLACK, WHITE, Some(BLACK)).unwrap();
    let clear = YarnFace::new(WHITE, BLACK, Some(BLACK)).unwrap();
    let outer = |p: [f64; 2]| {
        Ok(RayMaterial {
            hole: p[0] < 0.5,
            front: clear,
            back: perfect,
        })
    };
    let inner = |_| {
        Ok(RayMaterial {
            hole: false,
            front: perfect,
            back: clear,
        })
    };
    let a = layer("a", &outer);
    let b = layer("b", &inner);
    let m = run(view(), &a, Some(&b), 16).unwrap().mean;
    assert_eq!(m.response.inward.singular, [true; 3]);
    close_rgb(m.response.inward.trapped, [0.5; 3], 1e-12);
    close_rgb(m.response.inward.total_loss(), BLACK, 1e-12);
    closure(&m);
}

#[test]
fn radiance_average_keeps_representable_extremes_and_refuses_positive_underflow() {
    let tiny = f64::from_bits(1);
    let all = |_| {
        let face = YarnFace::new([0.4; 3], [0.2; 3], Some([tiny, 1e300, 0.])).unwrap();
        Ok(RayMaterial {
            hole: false,
            front: face,
            back: face,
        })
    };
    let outer = layer("all", &all);
    let m = refine(view(), &outer, None, 16, 0, WHITE, BLACK)
        .unwrap()
        .mean;
    assert_eq!(
        m.response.radiance.outer_reflection,
        Some([tiny, 1e300, 0.])
    );
    assert_eq!(
        m.response.radiance.combined_first_order,
        Some([tiny, 1e300, 0.])
    );
    closure(&m);
    let half = |p: [f64; 2]| {
        let face = YarnFace::new([0.4; 3], [0.2; 3], Some([tiny, 0., 0.])).unwrap();
        Ok(RayMaterial {
            hole: p[0] < 0.5,
            front: face,
            back: face,
        })
    };
    let layer = layer("half", &half);
    assert_eq!(
        refine(view(), &layer, None, 16, 0, WHITE, BLACK),
        Err(UnknownReason::UnrepresentableRadianceMean)
    );
    println!(
        "FOOTPRINT_RADIANCE positive_min={} large={:e} half_min=refused",
        tiny, 1e300
    );
}

#[test]
fn thirty_three_positions_preserve_analytic_beat_not_independence() {
    // Two near frequencies: move one outer pitch per frame. The inner phase
    // moves 31/32 of a cycle, so an actual correlation beat repeats after 32
    // steps. The 62-cell coarse grid exactly resolves all half-stripe
    // interval boundaries here. This is a CPU analytical trajectory only.
    let o = layer("outer", &stripe);
    let mut i = layer("inner", &stripe);
    i.chart.period_m[0] = P * 32. / 31.;
    let mut expected = Vec::new();
    let mut actual = Vec::new();
    let mut independent = Vec::new();
    let mut worst_refinement = 0_f64;
    for k in 0..=32 {
        let (start, end) = (k as f64 * P, (k + 1) as f64 * P);
        let a = stripe_intervals(P, start, end);
        let b = stripe_intervals(i.chart.period_m[0], start, end);
        let oracle = a
            .iter()
            .flat_map(|&(a0, a1)| {
                b.iter()
                    .map(move |&(b0, b1)| (a1.min(b1) - a0.max(b0)).max(0.))
            })
            .sum::<f64>()
            / P;
        let mut v = view();
        v.center_m = [start + P * 0.5, P * 0.5];
        let r = run(v, &o, Some(&i), 62).unwrap();
        close(r.mean.both_holes, oracle, 1e-6);
        worst_refinement = worst_refinement.max(r.max_delta);
        expected.push(oracle);
        actual.push(r.mean.both_holes);
        independent.push(r.mean.independent_intersection.unwrap());
    }
    close(actual[0], actual[32], 1e-6);
    assert!(actual[0] - actual[16] > 0.45);
    let spectrum = |x: &[f64]| {
        // Discard the repeated endpoint; amplitude of each non-DC DFT bin.
        (1..=16)
            .map(|k| {
                let (s, c) = x[..32].iter().enumerate().fold((0., 0.), |(s, c), (j, v)| {
                    let a = std::f64::consts::TAU * (j * k) as f64 / 32.;
                    (s + v * a.sin(), c + v * a.cos())
                });
                2. * s.hypot(c) / 32.
            })
            .collect::<Vec<_>>()
    };
    let (found, oracle, ind) = (
        spectrum(&actual),
        spectrum(&expected),
        spectrum(&independent),
    );
    for (&a, &b) in found.iter().zip(&oracle) {
        close(a, b, 1e-6);
    }
    assert!(found[0] > 0.15 && found[0] > found[1..].iter().copied().fold(0., f64::max));
    assert!(ind[0] < found[0] * 0.1);
    println!(
        "FOOTPRINT_BEAT positions=33 period=32 dominant_bin=1 joint_amp={:.9} oracle_amp={:.9} independent_amp={:.9} start={:.9} midpoint={:.9} end={:.9} max_delta={:.3e}",
        found[0], oracle[0], ind[0], actual[0], actual[16], actual[32], worst_refinement
    );
}

#[test]
fn positive_energy_mean_preserves_minimum_bits_and_refuses_half_min() {
    let tiny = f64::from_bits(1);
    let minimum = YarnFace::new([tiny; 3], BLACK, Some(BLACK)).unwrap();
    let r = RayMaterial {
        hole: false,
        front: minimum,
        back: minimum,
    };
    let source_ray = sample_single(
        Piece::new(0., minimum, minimum, Provenance::Synthetic).unwrap(),
        BLACK,
        WHITE,
    )
    .unwrap();
    assert_eq!(source_ray.inward.yarn_direct.map(f64::to_bits), [1; 3]);
    assert_eq!(source_ray.outward.yarn_direct.map(f64::to_bits), [1; 3]);
    assert_eq!(
        source_ray.radiance.background_direct.map(f64::to_bits),
        [1; 3]
    );

    let all = |_| Ok(r);
    let mut o = layer("constant-min", &all);
    o.chart.period_m = [1.; 2];
    let v = PlanarFootprint {
        center_m: [0.5; 2],
        axes_m: [[1., 0.], [0., 1.]],
        ..view()
    };
    let accepted = refine(v, &o, None, 16, 0, BLACK, WHITE).unwrap();
    assert_eq!(
        accepted.mean.response.inward.yarn_direct.map(f64::to_bits),
        [1; 3]
    );
    assert_eq!(
        accepted.mean.response.outward.yarn_direct.map(f64::to_bits),
        [1; 3]
    );
    assert_eq!(
        accepted
            .mean
            .response
            .radiance
            .background_direct
            .map(f64::to_bits),
        [1; 3]
    );
    closure(&accepted.mean);

    let zero = YarnFace::new(BLACK, BLACK, Some(BLACK)).unwrap();
    let half = |p: [f64; 2]| {
        let face = if p[0] < 0.5 { minimum } else { zero };
        Ok(RayMaterial {
            hole: false,
            front: face,
            back: face,
        })
    };
    let mut half = layer("half-min-energy", &half);
    half.chart.period_m = [1.; 2];
    // All rays are yarn; half carry one ULP of direct energy, half zero.
    // Isolate energy with black illumination/background: no radiance underflow.
    assert_eq!(
        refine(v, &half, None, 16, 0, BLACK, BLACK),
        Err(UnknownReason::UnrepresentableEnergyMean)
    );
    println!(
        "FOOTPRINT_ENERGY_MIN per_ray_bits={:?}/{:?} mean_bits={:?}/{:?} background_bits={:?} half_min=refused",
        source_ray.inward.yarn_direct.map(f64::to_bits),
        source_ray.outward.yarn_direct.map(f64::to_bits),
        accepted.mean.response.inward.yarn_direct.map(f64::to_bits),
        accepted.mean.response.outward.yarn_direct.map(f64::to_bits),
        accepted
            .mean
            .response
            .radiance
            .background_direct
            .map(f64::to_bits)
    );
}

#[test]
fn phase_precision_refuses_collapsed_center_seam_and_inner_row_before_sampling() {
    let calls = Cell::new(0);
    let sample = |p: [f64; 2]| {
        calls.set(calls.get() + 1);
        Ok(material(p[0] < 0.5, [0.4; 3], [0.1; 3]))
    };
    let mut o = layer("stripe", &sample);
    o.chart.period_m = [1.; 2];
    let fixture = |cx, width| PlanarFootprint {
        center_m: [cx, 0.25],
        axes_m: [[width, 0.], [0., width]],
        ..view()
    };
    // At both the half-cell stripe boundary and the seam, the analytic hole
    // fraction is .5 for these symmetric pixels. An old midpoint pair gave
    // 0/1 respectively and false numerical convergence. No callback may run
    // on either unresolvable address grid in the repaired reference.
    for cx in [0.5, 0.] {
        calls.set(0);
        assert_eq!(
            refine(fixture(cx, 1e-20), &o, None, 16, 0, WHITE, BLACK),
            Err(UnknownReason::UnresolvablePhase { layer: 0 })
        );
        assert_eq!(calls.get(), 0);
        let valid = refine(fixture(cx, 1e-6), &o, None, 16, 0, WHITE, BLACK).unwrap();
        close(valid.mean.outer_hole, 0.5, 1e-12);
        assert_eq!(calls.get(), valid.rays_evaluated);
        println!(
            "FOOTPRINT_PHASE_PRECISION center={cx} tiny_width=1e-20 refused_zero_callbacks normal_width=1e-6 H={:.9}",
            valid.mean.outer_hole
        );
    }
    assert_eq!(phase(-1e-20), None);
    assert_eq!(phase(0.), Some(0.));
    assert_eq!(phase(-1.), Some(0.));
    calls.set(0);
    let mut i = layer("tiny-inner", &sample);
    i.chart.period_m = [1e20; 2];
    assert_eq!(
        refine(fixture(0.5, 1.), &o, Some(&i), 16, 0, WHITE, BLACK),
        Err(UnknownReason::UnresolvablePhase { layer: 1 })
    );
    assert_eq!(calls.get(), 0);
    // A valid physical footprint and valid orientation-preserving strain
    // can compose to an unresolvable projected matrix. Reject that receipt.
    let mut collapsed = fixture(0.5, 1.);
    collapsed.axes_m[0][0] = 2e-7;
    i.chart = chart();
    i.chart.period_m = [1.; 2];
    i.chart.strain = [[1., 0.], [0., 1e-7]];
    assert_eq!(
        refine(collapsed, &o, Some(&i), 16, 0, WHITE, BLACK),
        Err(UnknownReason::UnresolvablePhase { layer: 1 })
    );
    assert_eq!(calls.get(), 0);
    // Explicit authored seam too close on the negative side has no valid
    // wrapped f64 address; do not pretend it is the opposite side.
    o.chart.phase_cycles[0] = -1e-20;
    assert_eq!(
        refine(fixture(0.5, 1.), &o, None, 16, 0, WHITE, BLACK),
        Err(UnknownReason::UnresolvablePhase { layer: 0 })
    );
    assert_eq!(calls.get(), 0);
}

#[test]
fn phase_precision_encloses_world_parallax_before_cancellation() {
    let calls = Cell::new(0);
    let sample = |p: [f64; 2]| {
        calls.set(calls.get() + 1);
        Ok(material(p[0] < 0.5, [0.4; 3], [0.1; 3]))
    };
    let fixture = |center, period| {
        let mut o = layer("outer", &sample);
        o.chart.origin_m = [center, 0.];
        o.chart.period_m = [period; 2];
        let mut i = layer("inner", &sample);
        i.chart.origin_m = [-0.5 * period, 0.];
        i.chart.period_m = [period; 2];
        let v = PlanarFootprint {
            center_m: [center, 0.25 * period],
            axes_m: [[0.25 * period, 0.], [0., 0.25 * period]],
            separation_m: center,
            ray_direction: [-1., 0., 1.],
        };
        (v, o, i)
    };
    // Independent oracle: exact represented world operands give outer
    // relative x=0, inner (center+period/2)-center=period/2. Both marginal
    // holes .5 but joint is zero (antiphase). The previous nominal arithmetic
    // rounded the first sum to center and falsely accepted aligned joint .5.
    for (center, period) in [(1., 1e-16), (1e16, 1.)] {
        calls.set(0);
        let (v, o, i) = fixture(center, period);
        assert_eq!(
            refine(v, &o, Some(&i), 16, 0, WHITE, BLACK),
            Err(UnknownReason::UnresolvablePhase { layer: 1 })
        );
        assert_eq!(calls.get(), 0);
        println!(
            "FOOTPRINT_WORLD_PRECISION center={center:e} period={period:e} analytic_joint=0 refused_zero_callbacks"
        );
    }
    // A non-exact ray ratio/product can lose phase before subtracting even
    // with an exact center. 10^16/3 = 3333333333333333 + 1/3; the represented
    // center minus that translation has exact inner offset -1/3, not zero.
    let (mut v, mut o, mut i) = fixture(3_333_333_333_333_333., 1.);
    v.separation_m = 1e16;
    v.ray_direction = [-1., 0., 3.];
    o.chart.origin_m = [v.center_m[0], 0.];
    i.chart.origin_m = [0.; 2];
    calls.set(0);
    assert_eq!(
        refine(v, &o, Some(&i), 16, 0, WHITE, BLACK),
        Err(UnknownReason::UnresolvablePhase { layer: 1 })
    );
    assert_eq!(calls.get(), 0);
    println!("FOOTPRINT_WORLD_PRECISION ratio=1/3 exact_inner_offset=-1/3 refused_zero_callbacks");

    // The inverse rotation itself can cancel two large contributions. Its
    // reduced nominal addresses and footprint are representable, yet the
    // projected uncertainty exceeds fine spacing. Disallow the nominal
    // result solely on the propagated precision, before sampler callbacks.
    let mut rotated = layer("rotated-cancellation", &sample);
    rotated.chart.period_m = [1e10, 1.];
    rotated.chart.rotation_rad = std::f64::consts::FRAC_PI_4;
    let (sn, cs) = rotated.chart.rotation_rad.sin_cos();
    let v = PlanarFootprint {
        center_m: [1e16, 1e16],
        axes_m: [[cs * 2.5e9, sn * 2.5e9], [-sn * 0.25, cs * 0.25]],
        ..view()
    };
    let projected = ProjectedChart::new(rotated.chart, v, [Bounded::exact(0.); 2], 0).unwrap();
    let spacing = (projected.axes[0][1].abs() + projected.axes[1][1].abs()) / 32.;
    assert!(spacing > 4. * projected.address_ulp[1]);
    assert!(2. * projected.projection_error[1] > spacing);
    calls.set(0);
    assert_eq!(
        refine(v, &rotated, None, 16, 0, WHITE, BLACK),
        Err(UnknownReason::UnresolvablePhase { layer: 0 })
    );
    assert_eq!(calls.get(), 0);
    println!(
        "FOOTPRINT_WORLD_PRECISION rotated_cancellation spacing={spacing:e} projected_error={:e} refused_zero_callbacks",
        projected.projection_error[1]
    );

    calls.set(0);
    let (v, o, i) = fixture(1., 1.);
    let r = refine(v, &o, Some(&i), 16, 0, WHITE, BLACK).unwrap();
    close(r.mean.outer_hole, 0.5, 1e-12);
    close(r.mean.inner_hole.unwrap(), 0.5, 1e-12);
    close(r.mean.both_holes, 0., 1e-12);
    assert_eq!(calls.get(), 2 * r.rays_evaluated);
    closure(&r.mean);

    // A large shared translation is not itself uncertainty: these exact
    // equal represented origins subtract without error. Half-pitch parallax
    // on a normal cell remains valid, even when absolute coordinates are large.
    let (mut v, mut o, mut i) = fixture(1e16, 1.);
    o.chart.origin_m = [1e16, 0.];
    i.chart.origin_m = o.chart.origin_m;
    v.ray_direction = [1., 0., 1.];
    v.separation_m = 0.5;
    calls.set(0);
    let translated = refine(v, &o, Some(&i), 16, 0, WHITE, BLACK).unwrap();
    close(translated.mean.outer_hole, 0.5, 1e-12);
    close(translated.mean.inner_hole.unwrap(), 0.5, 1e-12);
    close(translated.mean.both_holes, 0., 1e-12);
    assert_eq!(calls.get(), 2 * translated.rays_evaluated);
    println!(
        "FOOTPRINT_WORLD_CONTROL ordinary_joint={} translated_half_pitch_joint={}",
        r.mean.both_holes, translated.mean.both_holes
    );
}
