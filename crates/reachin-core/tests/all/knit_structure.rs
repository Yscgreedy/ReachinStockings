use Boundary::*;
use Extra::*;
use Pattern::*;
use reachin_core::{
    fabric::{Construction, Fabric, FabricUse, Fiber, Role, Source, Strand, Yarn},
    industrial::Covering,
    knit_structure::*,
    yarn_count::{System, YarnCount},
};
use serde_json::Value;

fn chart(pattern: Pattern) -> Chart {
    Chart::repeat(pattern, 4, 4, Periodic).unwrap()
}

#[test]
fn repeats_and_held_loops() {
    for pattern in [Jersey, Rib1, Rib2, TuckMesh] {
        let c = chart(pattern);
        let graph = c.validate().unwrap();
        assert_eq!(graph.components, 1);
        assert_eq!(graph.next.len(), 16);
        assert_eq!(graph.links.len(), if pattern == TuckMesh { 14 } else { 16 });
        for (i, next) in graph.next.iter().enumerate() {
            assert_eq!(*next, Some(i / 4 * 4 + (i + 1) % 4))
        }
        if pattern == TuckMesh {
            for edge in [(0, 8), (4, 8), (1, 9), (14, 2)] {
                assert!(graph.links.contains(&edge))
            }
        }
    }
    assert_eq!(
        chart(Rib2).needles[..4]
            .iter()
            .map(|n| n.bed)
            .collect::<Vec<_>>(),
        [Bed::Front, Bed::Front, Bed::Back, Bed::Back]
    );
    let c = Chart::repeat(Jersey, 4, 4, Finite).unwrap();
    let g = c.validate().unwrap();
    assert_eq!(g.links.len(), 12);
    assert!(g.next[3].is_none());
    assert!(Chart::repeat(Rib2, 6, 4, Periodic).is_err());
}

#[test]
fn reject_unsupported_or_dangling() {
    let mut c = chart(Jersey);
    for op in [
        Operation::Transfer,
        Operation::Cable,
        Operation::Interlock,
        Operation::Purl,
    ] {
        c.needles[0].op = op;
        assert!(c.validate().is_err())
    }
    c.needles[0].bed = Bed::Back;
    assert!(c.validate().unwrap_err().contains("transfer"));
    let mut c = chart(Jersey);
    for i in (0..16).step_by(4) {
        c.needles[i].op = Operation::Tuck
    }
    assert!(c.validate().is_err());
    let mut c = Chart::repeat(Jersey, 4, 4, Finite).unwrap();
    c.needles[15].op = Operation::Tuck;
    assert!(c.validate().is_err());
    c.needles[15].op = Operation::Miss;
    for n in &mut c.needles[4..8] {
        n.op = Operation::Miss
    }
    assert!(c.validate().is_err());
}

fn samples() -> Value {
    serde_json::from_str::<Value>(include_str!("../../../../validation/hosiery-v1/samples.json"))
        .unwrap()["samples"]
        .clone()
}
fn feed(role: Role, spec: &Value) -> FabricUse {
    let system = match spec["unit"].as_str().unwrap() {
        "tex" => System::Tex,
        "dtex" => System::Dtex,
        _ => panic!(),
    };
    let material = spec["material"].as_str().unwrap();
    let construction = if material == "cotton_staple" {
        Construction::Spun {
            staple_length_mm: Option::None,
        }
    } else {
        Construction::Filament { filaments: 1 }
    };
    let strand = Strand {
        source: Source::Nominal,
        construction,
        count: YarnCount::new(spec["linear_density"].as_f64().unwrap(), system).unwrap(),
        fibers: vec![Fiber {
            material: material.into(),
            mass_fraction: 1.,
            density: Option::None,
        }],
    };
    FabricUse {
        role,
        yarn: Yarn {
            covering: Covering::Plain,
            strands: vec![strand],
        },
    }
}
fn fabric() -> Fabric {
    let s = samples();
    let rib = &s["white_rib"]["fabric"];
    Fabric::try_from(vec![
        feed(Role::Ground, &rib["ground"]),
        feed(Role::Plating, &rib["plating"]),
        feed(Role::Pile, &s["terry_sport"]["fabric"]["pile"]),
    ])
    .unwrap()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1e-12), "{a} vs {b}")
}

#[test]
fn multi_course_links_reach_the_unwrapped_consumer() {
    let f = fabric();
    let check = |c: &Chart, (held, consuming): (usize, usize), courses: usize| {
        assert!(c.validate().unwrap().links.contains(&(held, consuming)));
        let modes = vec![None; c.needles.len() / c.wales];
        let sample = c.swatch(&f, [1., 0.8], 0.18, &modes).unwrap();
        let y = held / c.wales;
        let x = held % c.wales;
        let head = sample.routes[y].points_mm[x * 64 + 32];
        near(head[0], x as f64 + 0.5);
        near(head[1], (y as f64 + courses as f64 + 0.25) * 0.8);
        let lengths: Vec<_> = sample.routes[y].needle_lengths_mm().collect();
        assert!(lengths[x] >= 2. * (courses as f64 + 0.25) * 0.8);
        audit(&sample, [20., 2.2, 30.]);
    };
    for boundary in [Finite, Periodic] {
        let mesh = Chart::repeat(TuckMesh, 4, 4, boundary).unwrap();
        check(&mesh, (0, 8), 2);
        check(&mesh, (4, 8), 1);
        check(&mesh, (1, 9), 2);
    }

    let mut finite = Chart::repeat(Jersey, 2, 3, Finite).unwrap();
    finite.needles[2].op = Operation::Miss;
    check(&finite, (0, 4), 2);

    let mut periodic = Chart::repeat(Jersey, 2, 3, Periodic).unwrap();
    periodic.needles[4].op = Operation::Miss;
    check(&periodic, (2, 0), 2);

    let mut full_period = Chart::repeat(Jersey, 2, 2, Periodic).unwrap();
    full_period.needles[2].op = Operation::Miss;
    check(&full_period, (0, 0), 2);

    // The same needle index in a one-course repeat is an adjacent-course link.
    let one_course = Chart::repeat(Jersey, 2, 1, Periodic).unwrap();
    assert!(one_course.validate().unwrap().links.contains(&(0, 0)));
    let swatch = one_course.swatch(&f, [1., 0.8], 0.18, &[None]).unwrap();
    audit(&swatch, [20., 2.2, 30.]);
}

#[test]
fn tuck_stack_survives_periodic_rephasing_and_plating() {
    let mut chart = chart(Rib1);
    // Back bed: two tucks and a miss, all held until the next repeat.
    chart.needles[5].op = Operation::Tuck;
    chart.needles[9].op = Operation::Miss;
    chart.needles[13].op = Operation::Tuck;
    let f = fabric();
    let run = |c: &Chart| {
        c.swatch(&f, [1., 0.8], 0.18, &[Plate(Face::Front); 4])
            .unwrap()
    };
    let original = run(&chart);
    audit(&original, [20., 2.2, 30.]);
    for (row, rank) in [(0, 0), (1, 1), (3, 2)] {
        for channel in 0..2 {
            let head = original.routes[2 * row + channel].points_mm[96];
            near(head[1], 4.25 * 0.8);
            assert!((head[2] - (channel as f64 - 1. - 2. * rank as f64) * 0.18).abs() < 1e-12);
        }
    }
    chart.needles.rotate_left(4);
    let shifted = run(&chart);
    audit(&shifted, [20., 2.2, 30.]);
    near(
        original.ledger.retained_gsm.unwrap(),
        shifted.ledger.retained_gsm.unwrap(),
    );
    for (i, route) in shifted.routes.iter().enumerate() {
        let prior = &original.routes[(i + 2) % 8];
        let dy = if route.course == 3 { 2.4 } else { -0.8 };
        for (a, b) in route.points_mm.iter().zip(&prior.points_mm) {
            assert_eq!(a[0], b[0]);
            assert!((a[1] - b[1] - dy).abs() < 1e-12);
            assert_eq!(a[2], b[2]);
        }
    }
    let base = &original.mips[0];
    let shift = base.side * base.side / 4;
    for (i, v) in shifted.mips[0].coverage.iter().enumerate() {
        assert_eq!(*v, base.coverage[(i + shift) % base.coverage.len()]);
    }
    assert!(
        chart
            .swatch(&f, [1., 0.8], 0.18, &[pile(1., false); 4])
            .unwrap_err()
            .contains("pile on missed needle")
    );
}

#[test]
fn exhaustive_small_custom_charts_check_every_held_span() {
    use Operation::{Knit, Miss, Tuck};

    let f = fabric();
    for (boundary, expected_counts) in [(Finite, [907, 185]), (Periodic, [126, 966])] {
        let mut counts = [0; 2]; // invalid, measured
        for courses in 1..=6 {
            for mut code in 0..3usize.pow(courses as u32) {
                let mut c = Chart::repeat(Rib1, 2, courses, boundary).unwrap();
                let ops: Vec<_> = (0..courses)
                    .map(|y| {
                        let op = [Knit, Tuck, Miss][code % 3];
                        code /= 3;
                        c.needles[2 * y].op = op;
                        op
                    })
                    .collect();

                // The other wale is always purl. A finite sequence needs a
                // cast-on and must resolve its tucks; trailing misses keep a
                // single live loop. A periodic sequence needs a consuming stitch.
                let last_knit = ops.iter().rposition(|&op| op == Knit);
                let valid = last_knit.is_some_and(|last| match boundary {
                    Finite => ops[0] == Knit && !ops[last + 1..].contains(&Tuck),
                    Periodic => true,
                });
                let graph = c.validate();
                assert_eq!(graph.is_ok(), valid, "{boundary:?} {ops:?}");
                let swatch = c.swatch(&f, [1., 0.8], 0.18, &vec![None; courses]);
                if !valid {
                    assert_eq!(
                        swatch.unwrap_err(),
                        graph.unwrap_err(),
                        "{boundary:?} {ops:?}"
                    );
                    counts[0] += 1;
                    continue;
                }
                let sample = swatch.unwrap_or_else(|err| panic!("{boundary:?} {ops:?}: {err}"));
                assert_eq!(sample.graph, graph.unwrap());
                // Scan operations directly, independently of Graph.links. Misses
                // never rise; open ends hold the last loop up to the boundary.
                for (y, &op) in ops.iter().enumerate() {
                    let head = sample.routes[y].points_mm[32];
                    if op == Miss {
                        near(head[1], y as f64 * 0.8);
                        near(head[2], -0.18);
                        continue;
                    }
                    let end = match boundary {
                        Finite => courses,
                        Periodic => y + courses + 1,
                    };
                    let target = (y + 1..end)
                        .find(|&i| ops[i % courses] == Knit)
                        .unwrap_or(end);
                    near(head[1], (target as f64 + 0.25) * 0.8);
                    let rank = (0..courses)
                        .map(|k| ops[(y + courses - k) % courses])
                        .take_while(|&v| v != Knit)
                        .filter(|&v| v == Tuck)
                        .count();
                    near(head[2], (1. + 2. * rank as f64) * 0.18);
                }
                audit(&sample, [20., 2.2, 30.]);
                counts[1] += 1;
            }
        }
        assert_eq!(counts, expected_counts, "{boundary:?}");
    }
}

fn audit(s: &Swatch, tex: [f64; 3]) {
    let area = s.size_mm[0] * s.size_mm[1];
    near(s.ledger.area_m2.unwrap(), area * 1e-6);
    let mut gsm = 0.;
    for (i, feed) in s.ledger.feeds.iter().enumerate() {
        let mut length = 0.;
        for r in s.routes.iter().filter(|r| r.role == feed.role) {
            let measured: f64 = r
                .points_mm
                .windows(2)
                .map(|p| {
                    (p[0][0] - p[1][0])
                        .hypot(p[0][1] - p[1][1])
                        .hypot(p[0][2] - p[1][2])
                })
                .sum();
            near(measured, r.length_mm);
            length += measured;
            let mut end = r.points_mm[0];
            end[0] += s.size_mm[0];
            assert_eq!(end, *r.points_mm.last().unwrap());
        }
        near(feed.mass.retained_g.unwrap(), length * tex[i] * 1e-6);
        gsm += length * tex[i] / area;
        let channel = match feed.role {
            Role::Ground => 0,
            Role::Plating => 1,
            Role::Pile => 2,
            _ => panic!(),
        };
        for m in &s.mips {
            near(m.lengths_mm.iter().map(|v| v[channel]).sum(), length);
            near(
                m.coverage.iter().sum::<f64>() / (m.side * m.side) as f64,
                s.mips.last().unwrap().coverage[0],
            );
        }
    }
    near(s.ledger.retained_gsm.unwrap(), gsm);
}
fn pile(height_mm: f64, half: bool) -> Extra {
    Pile {
        face: Face::Back,
        height_mm,
        half,
    }
}

#[test]
fn same_yarn_controls_and_region_switches() {
    let f = fabric();
    let run = |mode| chart(Rib1).swatch(&f, [1., 0.8], 0.18, &[mode; 4]).unwrap();
    let base = run(None);
    for pattern in [Jersey, Rib1, Rib2, TuckMesh] {
        for boundary in [Finite, Periodic] {
            let c = Chart::repeat(pattern, 4, 4, boundary).unwrap();
            let swatch = c.swatch(&f, [1., 0.8], 0.18, &[None; 4]).unwrap();
            audit(&swatch, [20., 2.2, 30.]);
            if boundary == Periodic {
                if pattern == TuckMesh {
                    assert!((swatch.ledger.retained_gsm.unwrap() - 70.100236).abs() < 1e-6);
                }
                println!(
                    "{pattern:?} ground length={:.6} mm GSM={:.6}",
                    swatch.routes.iter().map(|r| r.length_mm).sum::<f64>(),
                    swatch.ledger.retained_gsm.unwrap()
                );
            }
        }
    }
    let zero = run(pile(0., false));
    assert_eq!(base.routes, zero.routes);
    assert_eq!(base.ledger, zero.ledger);
    let plated = run(Plate(Face::Back));
    let half = run(pile(3., true));
    let full = run(pile(3., false));
    for s in [&base, &plated, &half, &full] {
        audit(s, [20., 2.2, 30.]);
        assert_eq!(s.ledger.feeds[0], base.ledger.feeds[0]);
    }
    assert!(half.ledger.retained_gsm < full.ledger.retained_gsm);
    let front = run(Pile {
        face: Face::Front,
        height_mm: 3.,
        half: false,
    });
    near(
        front.routes[1].points_mm[56][2] - full.routes[1].points_mm[56][2],
        6.36,
    );
    let mut c = chart(Rib1);
    c.needles[8..].copy_from_slice(&chart(Jersey).needles[8..]);
    assert!(c.validate().is_err()); // Would require a transfer.
    let mixed = chart(Jersey)
        .swatch(
            &f,
            [1., 0.8],
            0.18,
            &[None, Plate(Face::Front), pile(3., true), pile(3., false)],
        )
        .unwrap();
    assert_eq!(mixed.routes.len(), 7);
    audit(&mixed, [20., 2.2, 30.]);
    assert!(
        chart(Jersey)
            .swatch(&f, [1., 1.], 0.18, &[pile(f64::NAN, false); 4])
            .is_err()
    );
}

#[test]
fn fixed_hosiery_profiles() {
    let s = samples();
    let rib = &s["white_rib"]["fabric"];
    let sport = &s["terry_sport"]["fabric"];
    assert_eq!(rib["structure"], "rib_2x2");
    assert_eq!(sport["structure"], "sole_terry");
    for (name, spec, pattern, role, key, mode, tex) in [
        (
            "white_rib",
            rib,
            Rib2,
            Role::Plating,
            "plating",
            Plate(Face::Back),
            [20., 2.2, 0.],
        ),
        (
            "terry_sport",
            sport,
            Jersey,
            Role::Pile,
            "pile",
            pile(sport["pile_height_mm"].as_f64().unwrap(), false),
            [15., 30., 0.],
        ),
    ] {
        let ground = feed(Role::Ground, &spec["ground"]);
        let c = chart(pattern);
        assert!(
            c.swatch(
                &Fabric::try_from(vec![ground.clone()]).unwrap(),
                [1., 0.8],
                0.18,
                &[mode; 4]
            )
            .is_err()
        );
        let f = Fabric::try_from(vec![ground, feed(role, &spec[key])]).unwrap();
        let sample = c.swatch(&f, [1., 0.8], 0.18, &[mode; 4]).unwrap();
        audit(&sample, tex);
        let [width, _, thickness] = sample.size_mm;
        let void = 1. - sample.mips.last().unwrap().coverage[0];
        assert!(void > 0. && void < 1.);
        let (expected_thickness, expected_open, expected_gsm) = match name {
            "white_rib" => (0.995310, 0.494141, 75.553901),
            "terry_sport" => (3.679254, 0.429688, 351.373757),
            _ => unreachable!(),
        };
        assert!((thickness - expected_thickness).abs() < 1e-6);
        assert!((void - expected_open).abs() < 1e-6);
        assert!((sample.ledger.retained_gsm.unwrap() - expected_gsm).abs() < 1e-6);
        println!(
            "{name} thickness={thickness:.6} mm width/thickness={:.6} open={void:.6} GSM={:.6}",
            width / thickness,
            sample.ledger.retained_gsm.unwrap()
        );
    }
}
