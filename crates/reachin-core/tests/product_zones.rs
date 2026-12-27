use reachin_core::{
    fabric::{Fabric, Role},
    knit_structure::{Boundary, Chart, Extra, Face, Pattern},
    leg_override::LegSide,
    product::{Asset, AssetRef, Material},
    product_compiler::zones::*,
    sizing::{Size, SizeChart},
    stitch_chart::{ChartIdentity, CourseEnd, IndexFraction, StitchChart},
};

fn key(id: &str) -> AssetRef {
    AssetRef {
        id: id.into(),
        revision: 1,
    }
}
fn binding(zone: Zone, name: &str) -> Binding {
    Binding {
        zone,
        program: key(name),
        craft: key("standard"),
    }
}
fn programs() -> Vec<Asset<Program>> {
    let yarn = |tex| {
        Material::SpunCotton { yarn_tex: tex }
            .fabric_uses()
            .unwrap()
            .remove(0)
    };
    let make = |name, tex, pattern, extra| {
        let mut uses = vec![yarn(tex)];
        if matches!(extra, Extra::Pile { .. }) {
            let mut pile = yarn(30.);
            pile.role = Role::Pile;
            uses.push(pile);
        }
        Asset {
            key: key(name),
            data: Program {
                fabric: Fabric::try_from(uses).unwrap(),
                diameter_mm: 0.15,
                pattern,
                extra,
            },
        }
    };
    vec![
        make("sheer", 8., Pattern::Jersey, Extra::None),
        make("dense", 16., Pattern::Rib1, Extra::None),
        make(
            "terry",
            15.,
            Pattern::Jersey,
            Extra::Pile {
                face: Face::Back,
                height_mm: 3.,
                half: true,
            },
        ),
    ]
}
fn sizes() -> SizeChart {
    serde_json::from_str(include_str!("../../../validation/sizing-v1/chart.json")).unwrap()
}
fn foot(size: &Asset<Size>, side: LegSide) -> Panel {
    let rest = size.data.regions[0];
    let id = ChartIdentity {
        piece_id: "stocking".into(),
        side,
        chart_id: "foot".into(),
        region: rest.dimensions.region,
        mapping_version: 1,
    };
    let chart = StitchChart::try_new(id, size.key.clone(), rest, CourseEnd::HalfOpen).unwrap();
    let n = rest.needles.get();
    let h = rest.courses.get();
    Panel {
        domain: Domain::Leg(chart),
        base: binding(Zone::Foot, "sheer"),
        rules: vec![Rule {
            binding: binding(Zone::Sole, "terry"),
            mode: Mode::Replace,
            mask: Mask::Band {
                start: [n / 4, 0],
                count: [n / 2, h],
                feather: [2., 0.],
            },
        }],
        keep_courses: 12..h,
    }
}
fn shared(name: &str) -> Panel {
    Panel {
        domain: Domain::Shared {
            piece_id: "upper".into(),
            chart_id: "waist".into(),
            mapping_version: 1,
            rest_pattern: key("shared"),
            size_mm: [8., 4.],
            counts: [8, 4],
        },
        base: binding(Zone::Panty, name),
        rules: vec![],
        keep_courses: 0..4,
    }
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9 * b.abs().max(1.), "{a} vs {b}");
}
fn compile_only(panels: &[Panel]) -> Report {
    compile(&key("product"), panels, &programs(), |_, _| {
        panic!("no mapped craft requested")
    })
    .unwrap()
}
#[test]
fn shared_panty_is_single_owned_and_layers_are_separate() {
    let mut upper = shared("sheer");
    let band = Mask::Band {
        start: [6, 0],
        count: [4, 4],
        feather: [1., 0.],
    };
    upper.rules = vec![
        Rule {
            binding: binding(Zone::Panty, "dense"),
            mode: Mode::Replace,
            mask: band.clone(),
        },
        Rule {
            binding: binding(Zone::Waistband, "dense"),
            mode: Mode::Replace,
            mask: Mask::Band {
                start: [0, 2],
                count: [8, 2],
                feather: [0., 1.],
            },
        },
        Rule {
            binding: binding(Zone::Gusset, "sheer"),
            mode: Mode::Add,
            mask: band,
        },
    ];
    let report = compile_only(&[upper.clone(), upper.clone()]);
    assert_eq!(report.panels.len(), 1);
    assert_eq!(report.totals.len(), 3);
    near(
        report
            .totals
            .iter()
            .filter(|t| t.mode == Mode::Replace)
            .map(|t| t.kept.area_mm2)
            .sum(),
        32.,
    );
    near(
        report
            .totals
            .iter()
            .filter(|t| t.mode == Mode::Add)
            .map(|t| t.kept.area_mm2)
            .sum(),
        12.,
    );
    let p = &report.panels[0];
    for x in 0..8 {
        for y in 0..4 {
            let w = p.at_cell([x, y], None).unwrap().weights;
            near(w[..3].iter().sum(), 1.);
            if (x, y) == (1, 2) {
                assert_eq!(w, [0.25, 0.25, 0.5, 0.5])
            }
            if x == 7 || x == 0 {
                near(w[1] + w[2], 1.);
                near(w[3], 1.)
            }
        }
    }
    near(p.rows()[..3].iter().map(|r| r.kept.area_mm2).sum(), 32.);
    near(p.rows()[3].kept.area_mm2, 12.);
    let controls = ["sheer", "dense"]
        .map(|name| compile_only(&[shared(name)]).panels[0].rows()[0].kept.feeds[0].mass_g);
    assert!(controls[1] > controls[0]);
    assert!(
        compile(
            &key("product"),
            &[upper, shared("dense")],
            &programs(),
            |_, _| None
        )
        .is_err()
    );
}

#[test]
fn three_sizes_separate_soles_open_toes_and_conserve_per_feed() {
    let chart = sizes();
    assert_eq!(chart.input().sizes.len(), 3);
    for size in &chart.input().sizes {
        let left = foot(size, LegSide::Left);
        let mut right = foot(size, LegSide::Right);
        right.rules.clear();
        let (mm, [n, h]) = left.domain.dimensions();
        let mut full = left.clone();
        full.keep_courses = 0..h;
        let uncut = compile_only(&[full]);
        let report = compile_only(&[left.clone(), right.clone()]);
        let p = &report.panels[0];
        let q = &report.panels[1];
        assert_eq!(report.totals.len(), 2);
        let sheer = report
            .totals
            .iter()
            .find(|t| t.program == key("sheer"))
            .unwrap();
        near(
            sheer.kept.feeds[0].mass_g,
            p.rows()[0].kept.feeds[0].mass_g + q.rows()[0].kept.feeds[0].mass_g,
        );
        assert_eq!(q.rows().len(), 1);
        let Domain::Leg(chart) = &left.domain else {
            panic!()
        };
        let address = chart
            .from_indices(
                i64::from(n / 2),
                0.5,
                IndexFraction {
                    index: 12,
                    fraction: 0.5,
                },
            )
            .unwrap();
        assert!(q.at_address(&address, None).is_err());
        assert_eq!(p.at_address(&address, None).unwrap().weights, [0., 1.]);
        assert!(p.at_cell([0, 11], None).unwrap().cut);
        assert!(!p.at_cell([0, 12], None).unwrap().cut);
        assert!(p.at_cell([n, 12], None).is_err());
        let cut_fraction = 12. / f64::from(h);
        near(
            p.rows().iter().map(|r| r.cut.area_mm2).sum(),
            mm[0] * mm[1] * cut_fraction,
        );
        near(
            p.rows().iter().map(|r| r.kept.area_mm2).sum(),
            mm[0] * mm[1] * (1. - cut_fraction),
        );
        for (row, whole) in p.rows().iter().zip(uncut.panels[0].rows()) {
            for ((a, b), expected) in row
                .kept
                .feeds
                .iter()
                .zip(&row.cut.feeds)
                .zip(&whole.kept.feeds)
            {
                near(a.length_mm + b.length_mm, expected.length_mm);
                near(a.mass_g + b.mass_g, expected.mass_g);
                let tex = match (row.binding.zone, a.role) {
                    (Zone::Foot, Role::Ground) => 8.,
                    (Zone::Sole, Role::Ground) => 15.,
                    (Zone::Sole, Role::Pile) => 30.,
                    _ => panic!(),
                };
                near(a.mass_g, a.length_mm * tex * 1e-6);
                assert!(b.mass_g > 0.);
            }
        }
        let sole = &p.rows()[1];
        near(
            sole.kept.weighted_stitches,
            f64::from(n / 2 - 2) * f64::from(h - 12),
        );
        let [kept, cut] =
            [&sole.kept, &sole.cut].map(|a| a.feeds.iter().map(|f| f.mass_g).sum::<f64>());
        let (counts, expected_kept, expected_cut) = match size.data.label.as_str() {
            "S" => ([220, 516], 8.826756077, 0.210160859),
            "M" => ([238, 552], 10.245592639, 0.227679836),
            "L" => ([257, 588], 11.771187148, 0.245233066),
            _ => panic!("unexpected size"),
        };
        assert_eq!(counts, [n, h]);
        near(kept, expected_kept);
        near(cut, expected_cut);
        println!(
            "{} {n}x{h} sole kept={kept:.9}g cut={cut:.9}g",
            size.data.label
        );
        assert!(serde_json::to_string(&report).is_ok());
    }
}

#[test]
fn complete_repeat_matches_swatch_and_cut_tracks_phase() {
    let mut p = shared("terry");
    p.keep_courses = 1..4;
    let report = compile_only(&[p]);
    let row = &report.panels[0].rows()[0];
    let library = programs();
    let program = &library[2].data;
    let sample = Chart::repeat(program.pattern, 8, 4, Boundary::Periodic)
        .unwrap()
        .swatch(
            &program.fabric,
            [1., 1.],
            program.diameter_mm,
            &[program.extra; 4],
        )
        .unwrap();
    for (i, feed) in sample.ledger.feeds.iter().enumerate() {
        let cut: f64 = sample
            .routes
            .iter()
            .filter(|r| r.course == 0 && r.role == feed.role)
            .map(|r| r.length_mm)
            .sum();
        near(row.cut.feeds[i].length_mm, cut);
        near(
            row.kept.feeds[i].mass_g + row.cut.feeds[i].mass_g,
            feed.mass.retained_g.unwrap(),
        );
    }
}

#[test]
fn mapped_heel_toe_and_invalid_directions() {
    let mut p = foot(&sizes().input().sizes[0], LegSide::Left);
    p.rules = [Zone::Toe, Zone::Heel]
        .map(|zone| Rule {
            binding: binding(zone, "dense"),
            mode: Mode::Replace,
            mask: Mask::Reinforcement,
        })
        .to_vec();
    let sample = CraftSample {
        toe_heel: [0.5, 0.25],
        gusset: 0.,
        directions: [[-1., 0., 0.], [0., 1., 0.]],
    };
    let bad = CraftSample {
        directions: [[1., 0., 0.]; 2],
        ..sample
    };
    let h = p.domain.dimensions().1[1];
    let report = compile(&key("product"), &[p], &programs(), |_, [x, _]| match x {
        0 => None,
        1 => Some(bad),
        _ => Some(sample),
    })
    .unwrap();
    let p = &report.panels[0];
    assert_eq!(p.missing_craft_cells, 2 * u64::from(h));
    let mix = p.at_cell([2, 20], Some(sample)).unwrap();
    assert_eq!(mix.craft, Some(sample));
    assert_eq!(mix.weights, [0.375, 0.375, 0.25]);
    assert_eq!(p.at_cell([1, 20], Some(bad)).unwrap().weights, [1., 0., 0.]);
    near(
        p.rows()[2].kept.weighted_stitches,
        f64::from((p.panel().domain.dimensions().1[0] - 2) * (h - 12)) * 0.25,
    );
}

#[test]
fn invalid_inputs_do_not_consume_material() {
    let mut p = shared("sheer");
    p.rules.push(Rule {
        binding: binding(Zone::Gusset, "missing"),
        mode: Mode::Replace,
        mask: Mask::Band {
            start: [0, 0],
            count: [8, 4],
            feather: [0.; 2],
        },
    });
    let report = compile_only(&[p.clone()]);
    let rows = report.panels[0].rows();
    assert!(rows[1].unsupported.is_some() && rows[1].kept.feeds.is_empty());
    near(rows[0].kept.area_mm2, 32.);
    let invalid = |p| compile(&key("product"), &[p], &programs(), |_, _| None).is_err();
    let mut wrong = p.clone();
    wrong.rules[0].binding.zone = Zone::Heel;
    assert!(invalid(wrong));
    let mut over = p.clone();
    over.keep_courses = 0..5;
    assert!(invalid(over));
    let mut bad = p.clone();
    bad.rules[0].mask = Mask::Band {
        start: [0, 3],
        count: [8, 2],
        feather: [0.; 2],
    };
    assert!(invalid(bad));
    p.base.program.revision += 1;
    assert!(invalid(p));
}
