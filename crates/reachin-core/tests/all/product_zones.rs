use reachin_core::{
    fabric::{Fabric, Role},
    knit_structure::{Boundary, Chart, Extra, Face, Pattern},
    leg_override::LegSide,
    product::{Asset, AssetRef, Material},
    product_compiler::zones::*,
    sizing::{Region, Size, SizeChart},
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
    serde_json::from_str(include_str!("../../../../validation/sizing-v1/chart.json")).unwrap()
}
fn leg_domain(size: &Asset<Size>, side: LegSide, region: Region) -> Domain {
    let rest = size
        .data
        .regions
        .iter()
        .copied()
        .find(|r| r.dimensions.region == region)
        .unwrap();
    let id = ChartIdentity {
        piece_id: "stocking".into(),
        side,
        chart_id: format!("{region:?}").to_ascii_lowercase(),
        region,
        mapping_version: 1,
    };
    Domain::Leg(StitchChart::try_new(id, size.key.clone(), rest, CourseEnd::HalfOpen).unwrap())
}

fn foot(size: &Asset<Size>, side: LegSide) -> Panel {
    let domain = leg_domain(size, side, Region::Foot);
    let (_, [n, h]) = domain.dimensions();
    Panel {
        domain,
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
    let mut library = programs();
    library.push(Asset {
        key: key("mesh"),
        data: Program {
            fabric: library[0].data.fabric.clone(),
            pattern: Pattern::TuckMesh,
            extra: Extra::None,
            diameter_mm: 0.15,
        },
    });
    for asset in &library[2..] {
        let mut p = shared(&asset.key.id);
        p.keep_courses = 1..4;
        let report = compile(&key("product"), &[p], &library, |_, _| None).unwrap();
        let row = &report.panels[0].rows()[0];
        let program = &asset.data;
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

#[test]
fn anatomical_base_is_bound_to_its_chart_but_explicit_rules_cross_regions() {
    let chart = sizes();
    for size in &chart.input().sizes {
        let mut p = foot(size, LegSide::Left);
        p.rules.clear();
        for zone in [Zone::Foot, Zone::Heel, Zone::Sole, Zone::Toe] {
            p.base.zone = zone;
            let report = compile_only(std::slice::from_ref(&p));
            let row = &report.panels[0].rows()[0];
            assert_eq!(row.binding.zone, zone);
            assert!(row.kept.feeds[0].mass_g > 0. && row.cut.feeds[0].mass_g > 0.);
        }
    }

    let size = &chart.input().sizes[0];
    for (region, zone) in [
        (Region::Ankle, Zone::Ankle),
        (Region::Calf, Zone::Calf),
        (Region::Knee, Zone::Knee),
        (Region::Shaft, Zone::Shaft),
        (Region::Cuff, Zone::Cuff),
    ] {
        let domain = leg_domain(size, LegSide::Left, region);
        let (_, [_, h]) = domain.dimensions();
        let mut p = Panel {
            domain,
            base: binding(Zone::Toe, "sheer"),
            rules: vec![],
            keep_courses: 0..h,
        };
        let source = std::slice::from_ref(&p);
        assert_eq!(
            compile(&key("product"), source, &programs(), |_, _| None).unwrap_err(),
            format!("base zone Toe does not match chart region {region:?}")
        );
        p.base.zone = zone;
        if region != Region::Knee {
            assert_eq!(compile_only(&[p]).panels[0].rows()[0].binding.zone, zone);
            continue;
        }

        p.rules = vec![
            Rule {
                binding: binding(Zone::Toe, "dense"),
                mode: Mode::Replace,
                mask: Mask::Band {
                    start: [0, 0],
                    count: [2, 2],
                    feather: [0.; 2],
                },
            },
            Rule {
                binding: binding(Zone::Heel, "dense"),
                mode: Mode::Replace,
                mask: Mask::Reinforcement,
            },
        ];
        let sample = CraftSample {
            toe_heel: [0., 0.25],
            gusset: 0.,
            directions: [[1., 0., 0.], [0., 1., 0.]],
        };
        let report = compile(&key("product"), &[p], &programs(), |domain, _| {
            let Domain::Leg(chart) = domain else {
                panic!("unexpected shared domain")
            };
            assert_eq!(chart.identity().region, Region::Knee);
            Some(sample)
        })
        .unwrap();
        let panel = &report.panels[0];
        assert_eq!(panel.rows()[0].binding.zone, Zone::Knee);
        assert_eq!(
            panel.at_cell([0, 0], Some(sample)).unwrap().weights,
            [0., 0.75, 0.25]
        );
        assert_eq!(
            panel.at_cell([2, 0], Some(sample)).unwrap().weights,
            [0.75, 0., 0.25]
        );
        let ([width, height], _) = panel.panel().domain.dimensions();
        near(
            panel.rows().iter().map(|r| r.kept.area_mm2).sum(),
            width * height,
        );
    }

    for zone in [Zone::Waistband, Zone::Panty, Zone::Gusset] {
        let mut p = shared("sheer");
        p.base.zone = zone;
        assert_eq!(compile_only(&[p]).panels[0].rows()[0].binding.zone, zone);
    }
}

#[test]
fn versioned_ids_follow_product_and_stitch_chart_contracts() {
    let invalid_ids = [
        "",
        "with space",
        "with\nnewline",
        "with\ttab",
        "with\u{0007}bell",
        "with\u{00a0}nbsp",
    ];
    let invalid_refs = invalid_ids.into_iter().map(key).chain([AssetRef {
        revision: 0,
        ..key("zero")
    }]);
    for invalid in invalid_refs {
        let p = shared("sheer");
        let mut library = programs();
        assert!(compile(&invalid, std::slice::from_ref(&p), &library, |_, _| None).is_err());
        let mut bad = p.clone();
        bad.base.program = invalid.clone();
        assert_eq!(
            compile(&key("product"), &[bad], &library, |_, _| None).unwrap_err(),
            "invalid binding"
        );
        let mut bad = p.clone();
        bad.base.craft = invalid.clone();
        assert_eq!(
            compile(&key("product"), &[bad], &library, |_, _| None).unwrap_err(),
            "invalid binding"
        );
        let mut bad = p.clone();
        bad.rules.push(Rule {
            binding: Binding {
                craft: invalid.clone(),
                ..binding(Zone::Gusset, "dense")
            },
            mode: Mode::Add,
            mask: Mask::Reinforcement,
        });
        assert_eq!(
            compile(&key("product"), &[bad], &library, |_, _| panic!(
                "invalid rule must not sample"
            ))
            .unwrap_err(),
            "invalid binding"
        );
        let mut bad = p.clone();
        let Domain::Shared { rest_pattern, .. } = &mut bad.domain else {
            unreachable!()
        };
        *rest_pattern = invalid.clone();
        assert_eq!(
            compile(&key("product"), &[bad], &library, |_, _| None).unwrap_err(),
            "invalid shared panel identity"
        );
        library[1].key = invalid;
        assert_eq!(
            compile(&key("product"), &[p], &library, |_, _| None).unwrap_err(),
            "invalid or duplicate program key"
        );
    }

    let long_chart_id = "界".repeat(43);
    assert_eq!(long_chart_id.len(), 129);
    for id in invalid_ids.into_iter().chain([long_chart_id.as_str()]) {
        let mut p = shared("sheer");
        let Domain::Shared { piece_id, .. } = &mut p.domain else {
            unreachable!()
        };
        *piece_id = id.into();
        assert_eq!(
            compile(&key("product"), &[p], &programs(), |_, _| None).unwrap_err(),
            "invalid shared panel identity"
        );
        let mut p = shared("sheer");
        let Domain::Shared { chart_id, .. } = &mut p.domain else {
            unreachable!()
        };
        *chart_id = id.into();
        assert_eq!(
            compile(&key("product"), &[p], &programs(), |_, _| None).unwrap_err(),
            "invalid shared panel identity"
        );
    }
    let mut p = shared("sheer");
    let Domain::Shared {
        piece_id,
        chart_id,
        rest_pattern,
        ..
    } = &mut p.domain
    else {
        unreachable!()
    };
    let max_chart_id = format!("{}ab", "界".repeat(42));
    assert_eq!(max_chart_id.len(), 128);
    *piece_id = max_chart_id.clone();
    *chart_id = max_chart_id.clone();
    *rest_pattern = key(&long_chart_id);
    assert_eq!(
        compile(&key("product"), &[p.clone()], &programs(), |_, _| None).unwrap_err(),
        "invalid shared panel identity"
    );
    let Domain::Shared { rest_pattern, .. } = &mut p.domain else {
        unreachable!()
    };
    *rest_pattern = key(&max_chart_id);
    p.base.craft = key(&long_chart_id);
    // Product-side identities are not subject to the chart's byte limit.
    assert!(compile(&key(&long_chart_id), &[p], &programs(), |_, _| None).is_ok());
}

#[test]
fn retained_foot_and_terry_use_distinct_material_domains() {
    use reachin_core::fabric::{Density, Source};
    use reachin_core::thickness::{Control, Session, ThicknessProfile};
    let panel = foot(&sizes().input().sizes[0], LegSide::Left);
    let mut assets = programs();
    let profile = ThicknessProfile::coupons(true)[2].clone();
    let compile_panel = |assets: &[Asset<Program>]| {
        compile(
            &key("sock"),
            std::slice::from_ref(&panel),
            assets,
            |_, _| None,
        )
        .unwrap()
    };
    let missing = compile_panel(&assets);
    assert!(
        profile
            .clone()
            .with_zone(&missing.panels[0], 1, &assets[2])
            .is_err()
    );
    for asset in &mut assets {
        let mut feeds = asset.data.fabric.uses().to_vec();
        for feed in &mut feeds {
            feed.yarn.strands[0].fibers[0].density = Some(Density {
                source: Source::Nominal,
                kg_m3: if feed.role == Role::Pile {
                    1100.
                } else {
                    1500.
                },
            });
        }
        asset.data.fabric = Fabric::try_from(feeds).unwrap();
    }
    let report = compile_panel(&assets);
    let p = &report.panels[0];
    assert!(profile.clone().with_zone(p, 1, &assets[0]).is_err());
    assert!(profile.clone().with_zone(p, 2, &assets[2]).is_err());
    for (index, asset) in [(0, &assets[0]), (1, &assets[2])] {
        let row = &p.rows()[index];
        assert!(row.cut.area_mm2 > 0.);
        let bound = profile.clone().with_zone(p, index, asset).unwrap();
        assert_eq!(bound.constituents.len(), index + 1);
        let mut s = Session::new(bound, [1.2, 1.]).unwrap();
        let r = s.apply(Control::PressurePa(2500.)).unwrap();
        let mass: f64 = row.kept.feeds.iter().map(|f| f.mass_g).sum();
        let volume: f64 = row
            .kept
            .feeds
            .iter()
            .map(|f| f.mass_g / if f.role == Role::Pile { 1100. } else { 1500. })
            .sum();
        near(r.area_m2 * 1e6, row.kept.area_mm2 * 1.2);
        near(r.mass_kg * 1e3, mass);
        near(r.solid_volume_m3 * 1e9, volume * 1e6);
        near(r.filling, volume * 0.001 / (r.area_m2 * r.thickness_m));
    }
}
