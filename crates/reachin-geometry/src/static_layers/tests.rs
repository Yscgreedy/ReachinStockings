use super::*;
use reachin_core::{
    leg_override::{EditCommand, FieldEdit, SideState},
    thickness::{Control, ThicknessProfile},
    wardrobe::Scope,
};
const AIR: f64 = 0.00005;

fn setup() -> (Wardrobe, [Domain; 2]) {
    let mut w = Wardrobe::migrate_json(
        "black",
        include_str!("../../../../validation/asset-v1/black.rsk.json"),
    )
    .unwrap();
    let template = w.context().clone();
    w = Wardrobe::new(template, "inner", Scope::Left).unwrap();
    w.copy("inner", "outer").unwrap();
    let domains = [0, 1].map(|order| {
        let mut p = ThicknessProfile::coupons(false)[0].clone();
        if order == 1 {
            p.caliper_mm = 0.25;
            p.provenance = "quarter-mm".into();
            p.constituents[0].retained_kg *= 0.25 / 0.15;
        }
        Domain {
            piece_id: ["inner", "outer"][order].into(),
            side: LegSide::Left,
            order,
            rows: 0..10,
            support: Support::Solid,
            uv_scale: [1. + order as f64, 1.],
            session: Session::new(p, [1.; 2]).unwrap(),
            compression: None,
            inner_fraction: 0.5,
            prior_body_offset_m: 0.,
        }
    });
    (w, domains)
}

#[test]
fn sections_and_hard_gaps() {
    let (w, d) = setup();
    for chart in [Chart::Plate, Chart::Cylinder] {
        let stack = solve(&w, &[], chart, &d, AIR, AIR).unwrap();
        assert_ne!(stack.layers[0].uv, stack.layers[1].uv);
        let pair = &stack.pairs[0];
        assert_eq!(pair.overlap_cells, chart.columns() * ROWS);
        assert!((pair.required_middle_m - 0.00025).abs() < 1e-12);
        assert!((AIR..=AIR + 1e-5).contains(&pair.minimum_air_m));
        for (layer, expected) in stack.layers.iter().zip([0.000125, 0.000375]) {
            assert_eq!(
                layer.boundary.len(),
                if chart == Chart::Plate { 40 } else { 320 }
            );
            for &face in &layer.faces {
                let [a, b, c] = face.map(|i| layer.middle[i as usize]);
                let n = (b - a).cross(c - a);
                assert!(
                    n.dot(if chart == Chart::Plate {
                        DVec3::Z
                    } else {
                        DVec3::new(a.x, 0., a.z)
                    }) > 0.
                );
                for point in [
                    a,
                    b,
                    c,
                    (a + b) * 0.5,
                    (b + c) * 0.5,
                    (c + a) * 0.5,
                    (a + b + c) / 3.,
                ] {
                    let height = if chart == Chart::Plate {
                        point.z
                    } else {
                        point.x.hypot(point.z) - R
                    };
                    assert!((expected..=expected + 1e-5).contains(&height), "{height}");
                }
            }
        }
    }
}
#[test]
fn physical_holes_cut_support_and_cuff_does_not_extend() {
    let (w, mut d) = setup();
    d[0].rows = 0..7;
    d[0].support = Support::AlphaProxy;
    let alpha = solve(&w, &[], Chart::Plate, &d, AIR, AIR).unwrap();
    assert_eq!(alpha.pairs[0].overlap_cells, 70);
    d[0].support = Support::Holes(BTreeSet::from([[3, 3], [3, 4], [4, 3], [4, 4]]));
    let cut = solve(&w, &[], Chart::Plate, &d, AIR, AIR).unwrap();
    assert_eq!(cut.pairs[0].overlap_cells, 66);
    assert_eq!(cut.layers[0].faces.len(), 132);
    assert_eq!(cut.layers[0].boundary.len(), 42);
    let over = &cut.layers[1];
    assert_eq!(over.cells[&[3, 3]], None);
    assert_eq!(over.cells[&[0, 7]], None);
    assert_eq!(over.cells[&[0, 6]].as_deref(), Some("inner"));
    assert!(over.middle.iter().any(|p| p.y > 0.09 && p.z < 0.00018));
    assert!(cut.pairs[0].minimum_air_m >= AIR);
    d[0].rows = 0..3;
    d[0].support = Support::Solid;
    d[1].rows = 5..10;
    assert!(
        solve(&w, &[], Chart::Plate, &d, AIR, AIR)
            .unwrap()
            .pairs
            .is_empty()
    );
}

#[test]
fn side_overrides_and_exact_removal() {
    let (mut w, mut d) = setup();
    let original = solve(&w, &[], Chart::Plate, &d, AIR, AIR).unwrap();
    w.remove("outer").unwrap();
    let single = solve(&w, &[], Chart::Plate, &d[..1], AIR, AIR).unwrap();
    assert_eq!(single.layers[0].middle, original.layers[0].middle);
    assert_eq!(single.layers[0].faces, original.layers[0].faces);
    w.add(w.context().clone(), "outer", Scope::Both).unwrap();
    let e = LegOverrides::new(&w, "outer")
        .unwrap()
        .apply(
            &w,
            &EditCommand::Set {
                side: LegSide::Left,
                edit: FieldEdit::State {
                    value: SideState::Disabled,
                },
            },
        )
        .unwrap();
    d[1].side = LegSide::Right;
    let opposite = solve(&w, &[e], Chart::Cylinder, &d, AIR, AIR).unwrap();
    assert_eq!(opposite.layers.len(), 2);
    assert!(opposite.pairs.is_empty());
}
#[test]
fn invalid_inputs_are_localised_and_atomic() {
    let (w, d) = setup();
    let reject = |input: &[Domain], reason: &str| {
        let e = solve(&w, &[], Chart::Plate, input, AIR, AIR).unwrap_err();
        assert!(e.contains("outer") && e.contains(reason), "{e}");
    };
    reject(&d[..1], "missing");
    reject(&[d[0].clone(), d[1].clone(), d[1].clone()], "duplicate");
    let mut bad = d.clone();
    bad[1].side = LegSide::Right;
    reject(&bad, "Left");
    bad = d.clone();
    bad[1].order = 0;
    reject(&bad, "order");
    bad = d.clone();
    bad[1].prior_body_offset_m = 0.0014;
    reject(&bad, "body offset");
    bad = d.clone();
    bad[1].compression = Some(Control::ClosureM(0.001));
    reject(&bad, "compression");
    bad[1].compression = Some(Control::PressurePa(1000.));
    bad[1].inner_fraction = 0.3;
    let accepted = solve(&w, &[], Chart::Plate, &bad, AIR, AIR).unwrap();
    assert!((accepted.pairs[0].required_middle_m - 0.000185).abs() < 1e-12);
    assert_eq!(bad[1].session.accepted().pressure_pa, 0.);
}

#[test]
fn refuse_pinched_holes_and_unsafe_adjacent_rims() {
    let (w, mut d) = setup();
    d[0].support = Support::Holes(BTreeSet::from([[1, 1], [2, 2]]));
    let error = solve(&w, &[], Chart::Plate, &d, AIR, AIR).unwrap_err();
    assert!(error.contains("inner Left: non-manifold"));
    d[0].support = Support::Solid;
    d[0].rows = 0..5;
    d[1].rows = 5..10;
    // No shared cells, but the open edges are closer than the hard limit.
    let error = solve(&w, &[], Chart::Plate, &d, AIR, AIR).unwrap_err();
    assert!(error.contains("outer Left over inner: unsafe geometry"));
}
