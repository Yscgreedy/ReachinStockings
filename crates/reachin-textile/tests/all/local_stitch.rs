use reachin_core::{
    PatternType,
    fabric::{Fabric, Role},
    knit_structure::{Boundary, Chart, Extra, Pattern, local::*},
    leg_override::LegSide,
    pattern_layer::{
        CraftIntent, Dye, OverlapRule, PatternLayer, PatternLayers, PatternSource, Region,
        Transform2d,
    },
    product::{Asset, AssetRef, Material},
    sizing::{Dimensions, Region as BodyRegion, RestRegion},
    stitch_chart::{ChartIdentity, CourseEnd, StitchChart},
    wardrobe::Scope,
};
use reachin_textile::optics::local_stitch::diagnose;

fn key(id: &str) -> AssetRef {
    AssetRef {
        id: id.into(),
        revision: 1,
    }
}
fn chart(side: LegSide) -> StitchChart {
    StitchChart::try_new(
        ChartIdentity {
            piece_id: "sock".into(),
            side,
            chart_id: "ankle".into(),
            region: BodyRegion::Ankle,
            mapping_version: 3,
        },
        key("rest"),
        RestRegion {
            dimensions: Dimensions {
                region: BodyRegion::Ankle,
                start_mm: 50.,
                length_mm: 6.4,
                circumference_mm: 8.,
            },
            needles: 8.try_into().unwrap(),
            courses: 8.try_into().unwrap(),
        },
        CourseEnd::HalfOpen,
    )
    .unwrap()
}
fn window() -> Window {
    Window {
        start: [0, 0],
        count: [8, 8],
        boundary: Boundary::Periodic,
    }
}
fn cotton(tex: f64) -> Material {
    Material::SpunCotton { yarn_tex: tex }
}
fn program(rgb: [f64; 3]) -> Program {
    let yarn = |name, tex, linear_rgb| Asset {
        key: key(name),
        data: YarnSlot {
            yarn: cotton(tex).fabric_uses().unwrap().remove(0).yarn,
            linear_rgb,
        },
    };
    Program {
        base: Pattern::Jersey,
        ground: yarn("ground", 20., [0.04; 3]),
        decoration: Some(yarn("decoration", 12., rgb)),
        diameter_mm: 0.18,
    }
}
fn layer(craft: CraftIntent) -> PatternLayer {
    PatternLayer {
        id: "motif".into(),
        scope: Scope::Left,
        enabled: true,
        source: PatternSource::Builtin {
            pattern: PatternType::DiamondJacquard,
        },
        region: Region::Full {},
        transform: Transform2d::default(),
        mask_gain: 1.,
        dye: None,
        craft,
        craft_intensity: 1.,
        overlap: OverlapRule::Over,
    }
}
fn layers(l: Vec<PatternLayer>) -> PatternLayers {
    PatternLayers::try_new("sock".into(), Scope::Both, vec![], l).unwrap()
}
fn diamond([u, v]: [f64; 2]) -> f64 {
    if (u - 0.5).abs() + (v - 0.5).abs() < 0.4 {
        1.
    } else {
        0.
    }
}
fn motif(p: &Program, craft: CraftIntent) -> LocalSwatch {
    p.compile(
        &chart(LegSide::Left),
        window(),
        &layers(vec![layer(craft)]),
        |req| Ok(diamond(req.source_uv)),
    )
    .unwrap()
}

fn audit(s: &LocalSwatch) {
    let g = s.geometry();
    let mut total = 0.;
    for (slot, receipt) in s.slots().iter().zip(&g.ledger.feeds) {
        let mut length = 0.;
        for r in g.routes.iter().filter(|r| r.role == receipt.role) {
            let arc: f64 = r
                .points_mm
                .windows(2)
                .map(|p| {
                    (p[1][0] - p[0][0])
                        .hypot(p[1][1] - p[0][1])
                        .hypot(p[1][2] - p[0][2])
                })
                .sum();
            assert!((arc - r.length_mm).abs() < 1e-10);
            length += arc;
            assert_eq!(r.points_mm.last().unwrap()[1..], r.points_mm[0][1..]);
            assert_eq!(r.points_mm.last().unwrap()[0], 8.);
            let lengths: Vec<_> = r.needle_lengths_mm().collect();
            assert_eq!(lengths.len(), 8);
            for (x, span) in lengths.into_iter().enumerate() {
                let cell = &s.cells()[r.course * 8 + x];
                let selection = cell.selection;
                let float = match r.role {
                    Role::Ground => selection == Selection::Jacquard,
                    Role::Plating => selection == Selection::Ground,
                    _ => panic!(),
                };
                assert_eq!(
                    cell.actions[usize::from(r.role == Role::Plating)],
                    if float { Action::Float } else { Action::Form }
                );
                if float {
                    assert!((1.0..1.5).contains(&span))
                } else {
                    assert!(span > 2.)
                }
            }
        }
        let grams = length * slot.data.yarn.strands[0].count.tex() * 1e-6;
        assert!((receipt.mass.retained_g.unwrap() - grams).abs() < 1e-12);
        let channel = usize::from(receipt.role == Role::Plating);
        for mip in &g.mips {
            assert!((mip.lengths_mm.iter().map(|p| p[channel]).sum::<f64>() - length).abs() < 1e-9)
        }
        total += grams;
    }
    assert!((g.ledger.retained_gsm.unwrap() - total / 51.2e-6).abs() < 1e-8);
}
#[test]
fn fixed_motifs_and_light_sweeps() {
    let black = program([0.04; 3]);
    let red = program([0.8, 0.1, 0.08]);
    let base = black
        .compile(
            &chart(LegSide::Left),
            window(),
            &layers(vec![]),
            |_| unreachable!(),
        )
        .unwrap();
    let jac = motif(&black, CraftIntent::Jacquard);
    let plate = motif(&red, CraftIntent::Plating);
    let holes = motif(&black, CraftIntent::Eyelet);
    assert_eq!(
        jac.cells()
            .iter()
            .filter(|c| c.selection == Selection::Jacquard)
            .count(),
        24
    );
    assert_eq!(
        plate
            .cells()
            .iter()
            .filter(|c| c.selection == Selection::Plating)
            .count(),
        24
    );
    assert_eq!(jac.geometry().routes.len(), 14);
    assert_eq!(plate.geometry().routes.len(), 14);
    assert_eq!(
        plate.geometry().ledger.feeds[0],
        base.geometry().ledger.feeds[0]
    );
    assert!(
        jac.geometry().ledger.feeds[0].mass.retained_g
            < base.geometry().ledger.feeds[0].mass.retained_g
    );
    assert_eq!(holes.geometry().routes, base.geometry().routes);
    assert_eq!(holes.geometry().ledger, base.geometry().ledger);
    assert!(
        plate
            .footprints()
            .flatten()
            .any(|p| p.role == Role::Plating && p.linear_rgb[0] == 0.8)
    );
    for (name, s) in [
        ("base", &base),
        ("jacquard", &jac),
        ("plating", &plate),
        ("eyelet", &holes),
    ] {
        audit(s);
        let d = diagnose(s).unwrap();
        assert_eq!(d.sweep.len(), 7);
        for probe in &d.sweep {
            for k in 0..3 {
                assert!(
                    (probe.transmission[k] + probe.reflection[k] + probe.residual[k] - 1.).abs()
                        < 2e-6
                );
                assert!(probe.directional[k].is_finite() && probe.directional[k] >= 0.);
            }
        }
        let mid = &d.sweep[3];
        let g = s.geometry();
        for (slot, feed) in s.slots().iter().zip(&g.ledger.feeds) {
            println!(
                "{name} {} length_mm={:.6} mass_mg={:.6}",
                slot.key.id,
                feed.strands[0].effective_length_m.unwrap() * 1000.,
                feed.mass.retained_g.unwrap() * 1000.
            );
        }
        let (open, thickness, gsm, peak) = match name {
            "base" => (0.5078125, 0.548334, 66.392746, 0.035690),
            "jacquard" => (0.42578125, 0.857655, 71.987452, 0.040742),
            "plating" => (0.466796875, 0.857655, 87.332455, 0.047476),
            "eyelet" => (0.6923828125, 0.548334, 66.392746, 0.022306),
            _ => unreachable!(),
        };
        assert_eq!(d.effective_porosity, open);
        assert!((d.thickness_mm - thickness).abs() < 1e-6);
        assert!((g.ledger.retained_gsm.unwrap() - gsm).abs() < 1e-6);
        assert!((d.sweep[2].directional[0] - peak).abs() < 1e-5);
        assert_eq!(d.sweep[2].view_deg, -25);
        assert!(
            d.sweep
                .iter()
                .all(|v| v.directional[0] <= d.sweep[2].directional[0])
        );
        println!(
            "{name} geometry={:.6} effective={:.6} thickness={:.6} mm axis={:?} gsm={:.6} T={:?} light={:?}",
            d.geometric_porosity,
            d.effective_porosity,
            d.thickness_mm,
            d.orientation,
            g.ledger.retained_gsm.unwrap(),
            mid.transmission,
            d.sweep.iter().map(|p| p.directional[0]).collect::<Vec<_>>()
        );
        if name == "eyelet" {
            assert!(d.effective_porosity > d.geometric_porosity)
        } else {
            assert_eq!(d.geometric_porosity, d.effective_porosity)
        }
        if name == "plating" {
            assert!(mid.transmission[0] > mid.transmission[2])
        }
    }
}

#[test]
fn continuous_back_floats_cross_seam_and_unused_carriers_are_absent() {
    let p = program([0.04; 3]);
    let source = layers(vec![layer(CraftIntent::Jacquard)]);
    let c = chart(LegSide::Left);
    let sample = p
        .compile(&c, window(), &source, |r| {
            let [u, v] = r.source_uv;
            Ok(if v < 0.125 || (v < 0.25 && (0.375..0.625).contains(&u)) {
                1.
            } else {
                0.
            })
        })
        .unwrap();
    audit(&sample);
    assert_eq!(sample.cells()[0].actions, [Action::Absent, Action::Form]);
    assert_eq!(sample.cells()[8].actions, [Action::Form, Action::Float]);
    assert_eq!(sample.cells()[16].actions, [Action::Form, Action::Absent]);
    let routes = &sample.geometry().routes;
    assert!(
        !routes
            .iter()
            .any(|r| r.course == 0 && r.role == Role::Ground)
    );
    assert!(
        !routes
            .iter()
            .any(|r| r.course > 1 && r.role == Role::Plating)
    );
    let aux = routes
        .iter()
        .find(|r| r.role == Role::Plating && r.course == 1)
        .unwrap();
    assert!(
        aux.points_mm
            .iter()
            .filter(|p| p[0] <= 2. || p[0] >= 6.)
            .all(|p| p[2] == -0.18)
    );
    let all = p.compile(&c, window(), &source, |_| Ok(1.)).unwrap();
    audit(&all);
    assert_eq!(all.geometry().ledger.feeds[0].mass.retained_g, Some(0.));
    assert_eq!(all.geometry().routes.len(), 8);
}

#[test]
fn no_silent_yarn_and_exact_disabled_baseline() {
    let mut p = program([0.04; 3]);
    let plain = Chart::repeat(Pattern::Jersey, 8, 8, Boundary::Periodic)
        .unwrap()
        .swatch(
            &Fabric::try_from(cotton(20.).fabric_uses().unwrap()).unwrap(),
            [1., 0.8],
            0.18,
            &[Extra::None; 8],
        )
        .unwrap();
    let mut off = layer(CraftIntent::Jacquard);
    off.enabled = false;
    p.decoration = None;
    for (side, l) in [
        (LegSide::Right, layer(CraftIntent::Plating)),
        (LegSide::Left, off),
    ] {
        let s = p
            .compile(&chart(side), window(), &layers(vec![l]), |_| {
                panic!("inactive mask")
            })
            .unwrap();
        assert_eq!(s.slots().len(), 1);
        assert_eq!(s.geometry().routes, plain.routes);
        assert_eq!(s.geometry().ledger, plain.ledger);
        assert_eq!(s.geometry().mips[0].coverage, plain.mips[0].coverage);
    }
    let requests = layers(vec![layer(CraftIntent::Plating)]);
    let c = chart(LegSide::Left);
    let zero = p.compile(&c, window(), &requests, |_| Ok(0.)).unwrap();
    assert_eq!(zero.geometry().ledger, plain.ledger);
    assert!(p.compile(&c, window(), &requests, |_| Ok(1.)).is_err());
    assert!(
        p.compile(&c, window(), &requests, |_| Ok(f64::NAN))
            .is_err()
    );
    p.base = Pattern::TuckMesh;
    assert!(
        p.compile(&c, window(), &requests, |_| Ok(0.))
            .unwrap_err()
            .contains("unsupported")
    );
}

#[test]
fn conflicting_carriers_and_overlap_ties_fail_explicitly() {
    let c = chart(LegSide::Left);
    let mut p = program([0.04; 3]);
    let mut top = layer(CraftIntent::Plating);
    top.id = "top".into();
    top.craft_intensity = 0.5;
    let both = layers(vec![layer(CraftIntent::Jacquard), top]);
    assert!(
        p.compile(&c, window(), &both, |_| Ok(1.))
            .unwrap_err()
            .contains("ambiguous")
    );
    p.decoration.as_mut().unwrap().key = p.ground.key.clone();
    let single = layers(vec![layer(CraftIntent::Jacquard)]);
    assert!(
        p.compile(&c, window(), &single, |_| Ok(1.))
            .unwrap_err()
            .contains("duplicate")
    );
    assert!(
        p.compile(&c, window(), &single, |_| Err("missing mask".into()))
            .unwrap_err()
            .contains("missing mask")
    );
}

#[test]
fn eyelet_is_applied_once_and_print_only_tints() {
    let p = program([0.04; 3]);
    let c = chart(LegSide::Left);
    let holes = layers(vec![layer(CraftIntent::Eyelet)]);
    let run = |mask| diagnose(&p.compile(&c, window(), &holes, |_| Ok(mask)).unwrap()).unwrap();
    let base = run(0.);
    let half = run(0.5);
    let open = run(1.);
    assert_eq!(open.effective_porosity, 1.);
    assert_eq!(open.orientation, None);
    assert_eq!(half.effective_porosity, (1. + base.geometric_porosity) / 2.);
    for ((b, h), o) in base.sweep.iter().zip(&half.sweep).zip(&open.sweep) {
        assert_eq!(o.transmission, [1.; 3]);
        assert_eq!(o.directional, [0.; 3]);
        assert_eq!(o.reflection, [0.; 3]);
        assert_eq!(h.reflection[0], b.reflection[0] / 2.);
        assert_eq!(h.directional[0], b.directional[0] / 2.);
    }
    let mut print = layer(CraftIntent::Print);
    print.dye = Some(Dye {
        color_linear_rgb: [1., 0., 0.],
        weight: 1.,
    });
    let printed = p
        .compile(&c, window(), &layers(vec![print]), |_| Ok(1.))
        .unwrap();
    let dyed = diagnose(&printed).unwrap();
    assert_eq!(base.orientation, dyed.orientation);
    assert_eq!(base.geometric_porosity, dyed.geometric_porosity);
    assert_eq!(base.thickness_mm, dyed.thickness_mm);
    assert!(dyed.sweep[3].transmission[0] > base.sweep[3].transmission[0]);
}

#[test]
fn cropped_seam_lifts_and_checked_overlap() {
    let c = chart(LegSide::Left);
    let mut p = program([0.04; 3]);
    p.base = Pattern::Rib2;
    let mut top = layer(CraftIntent::Plating);
    top.id = "top".into();
    top.transform.mirror_u = true;
    let w = Window {
        start: [7, 3],
        count: [4, 2],
        boundary: Boundary::Finite,
    };
    let s = p
        .compile(
            &c,
            w,
            &layers(vec![layer(CraftIntent::Jacquard), top]),
            |r| {
                Ok(if r.layer_id == "motif" || r.source_uv[0] > 0.9 {
                    1.
                } else {
                    0.
                })
            },
        )
        .unwrap();
    assert_eq!(s.cells()[0].selection, Selection::Jacquard);
    assert_eq!(s.cells()[1].selection, Selection::Plating);
    assert_eq!(s.cells()[1].reference.u_winding, 1);
    assert_eq!(s.cells()[1].reference.address.needle.index, 0);
    assert_eq!(s.cells()[1].reference.address.course.index, 3);
    assert_eq!(
        s.chart().needles[0].op,
        reachin_core::knit_structure::Operation::Purl
    );
    assert_eq!(
        s.chart().needles[1].op,
        reachin_core::knit_structure::Operation::Knit
    );
    let bad = Window { start: [7, 7], ..w };
    assert!(p.compile(&c, bad, &layers(vec![]), |_| Ok(0.)).is_err());
}
