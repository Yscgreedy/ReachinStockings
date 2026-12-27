//! Emit a reproducible, equivalent-only zone sample audit as JSON.
use reachin_core::{
    fabric::{Construction, Fabric, FabricUse, Fiber, Role, Source, Strand, Yarn},
    industrial::Covering,
    knit_structure::{Extra, Face, Pattern},
    leg_override::LegSide,
    product::{Asset, AssetRef},
    product_compiler::zones::{Binding, Domain, Panel, Program, Zone},
    sizing::{Size, SizeChart},
    stitch_chart::{
        ChartIdentity, CourseEnd, IndexFraction, PatchKind, StitchChart, TriangleReference,
    },
    yarn_count::{System, YarnCount},
};
use reachin_export::zone_samples::{Process, Representation, Sample, compile_sample};
use serde_json::{Value, json};

fn key(id: &str) -> AssetRef {
    AssetRef {
        id: id.into(),
        revision: 1,
    }
}
fn slot(zone: Zone, id: &str) -> Binding {
    Binding {
        zone,
        program: key(id),
        craft: key("zone-sample-v1"),
    }
}
fn programs() -> Vec<Asset<Program>> {
    let fixtures: Value =
        serde_json::from_str(include_str!("../../../validation/hosiery-v1/samples.json")).unwrap();
    let samples = &fixtures["samples"];
    let feed = |role, s: &Value| {
        let material = s["material"].as_str().unwrap();
        let system = match s["unit"].as_str().unwrap() {
            "tex" => System::Tex,
            "dtex" => System::Dtex,
            _ => panic!("unknown count"),
        };
        let construction = if material == "cotton_staple" {
            Construction::Spun {
                staple_length_mm: None,
            }
        } else {
            Construction::Filament { filaments: 1 }
        };
        FabricUse {
            role,
            yarn: Yarn {
                covering: Covering::Plain,
                strands: vec![Strand {
                    source: Source::Nominal,
                    construction,
                    count: YarnCount::new(s["linear_density"].as_f64().unwrap(), system).unwrap(),
                    fibers: vec![Fiber {
                        material: material.into(),
                        mass_fraction: 1.,
                        density: None,
                    }],
                }],
            },
        }
    };
    let rib = &samples["white_rib"]["fabric"];
    let sport = &samples["terry_sport"]["fabric"];
    let ground = feed(Role::Ground, &sport["ground"]);
    let make = |id, pattern, extra, uses: Vec<FabricUse>| Asset {
        key: key(id),
        data: Program {
            pattern,
            extra,
            diameter_mm: 0.15,
            fabric: Fabric::try_from(uses).unwrap(),
        },
    };
    vec![
        make(
            "rib",
            Pattern::Rib2,
            Extra::Plate(Face::Back),
            vec![
                feed(Role::Ground, &rib["ground"]),
                feed(Role::Plating, &rib["plating"]),
            ],
        ),
        make("ground", Pattern::Jersey, Extra::None, vec![ground.clone()]),
        make(
            "half",
            Pattern::Jersey,
            Extra::Pile {
                face: Face::Back,
                height_mm: sport["pile_height_mm"].as_f64().unwrap(),
                half: true,
            },
            vec![ground, feed(Role::Pile, &sport["pile"])],
        ),
    ]
}

fn panel(size: &Asset<Size>, side: LegSide, cuff: bool) -> Panel {
    let r = size.data.regions[if cuff { 5 } else { 0 }];
    let id = ChartIdentity {
        piece_id: "sock".into(),
        chart_id: if cuff { "cuff" } else { "foot" }.into(),
        side,
        region: r.dimensions.region,
        mapping_version: 1,
    };
    let chart = StitchChart::try_new(id, size.key.clone(), r, CourseEnd::Closed).unwrap();
    Panel {
        domain: Domain::Leg(chart),
        base: if cuff {
            slot(Zone::Cuff, "rib")
        } else {
            slot(Zone::Foot, "ground")
        },
        rules: vec![],
        keep_courses: 0..r.courses.get(),
    }
}

// Probe both sides of the material edge on independently tessellated,
// flexed local patches. Geometry is a carrier for the reference coordinates.
fn probe(s: &Sample, edge: [f64; 2], xy: [f64; 2], span: f64, bend: f64, inside: bool) -> Value {
    let p = s.ledger().panels[0].panel();
    let Domain::Leg(chart) = &p.domain else {
        unreachable!()
    };
    let (size, [n, h]) = p.domain.dimensions();
    let [x, y] = edge.map(|v| v - span * 0.25);
    let uv = [[x, y], [x + span, y], [x, y + span]];
    let corners = uv.map(|[u, v]| {
        chart
            .from_indices(
                u.floor() as i64,
                u.rem_euclid(1.),
                IndexFraction {
                    index: v.floor() as u32,
                    fraction: v.fract(),
                },
            )
            .unwrap()
    });
    let face = TriangleReference {
        patch: PatchKind::SingleLegRegion,
        corners,
    };
    let points = uv.map(|[u, v]| {
        let radius = size[0] / std::f64::consts::TAU;
        let a = u / f64::from(n) * std::f64::consts::TAU;
        let z = radius * a.cos();
        let t = v / f64::from(h);
        let (axial, depth) = if bend == 0. {
            (size[1] * t, z)
        } else {
            let r = size[1] / bend;
            ((r - z) * (bend * t).sin(), r - (r - z) * (bend * t).cos())
        };
        [radius * a.sin(), axial, depth]
    });
    let (a, b) = ((xy[0] - x) / span, (xy[1] - y) / span);
    let point =
        std::array::from_fn(|k| (1. - a - b) * points[0][k] + a * points[1][k] + b * points[2][k]);
    let hit = s.lookup(&face, points, point, true).unwrap();
    let addr = &hit.mapped.reference.address;
    assert_eq!(&addr.chart, chart.identity());
    let u = f64::from(addr.needle.index) + addr.needle.fraction;
    let v = f64::from(addr.course.index) + addr.course.fraction;
    let drift = (u - xy[0]).abs().max((v - xy[1]).abs());
    assert!(drift <= 0.1 && hit.valid);
    assert_eq!(hit.weight_u16, if inside { 65535 } else { 0 });
    let masked = s.lookup(&face, points, point, false).unwrap();
    assert!(!masked.valid && masked.weight_u16 <= 1);
    assert!(s.lookup(&face, [point; 3], point, true).is_none());
    let mut other = face;
    for c in &mut other.corners {
        c.address.chart.side = match c.address.chart.side {
            LegSide::Left => LegSide::Right,
            LegSide::Right => LegSide::Left,
        };
    }
    assert!(s.lookup(&other, points, point, true).is_none());
    json!({"span_stitches":span,"bend_rad":bend,"target":xy,"drift":drift,"masked_u16":masked.weight_u16,"hit":hit})
}

fn audit() -> Value {
    let sizes: SizeChart =
        serde_json::from_str(include_str!("../../../validation/sizing-v1/chart.json")).unwrap();
    let library = programs();
    let mut cases = vec![];
    for size in &sizes.input().sizes {
        for side in [LegSide::Left, LegSide::Right] {
            let foot = panel(size, side, false);
            let cuff = panel(size, side, true);
            let [n, h] = foot.domain.dimensions().1;
            let [cn, ch] = cuff.domain.dimensions().1;
            let heel_x = n / 4;
            let heel_y = h - 24;
            let sole_start = 16;
            let sole_end = h - 40;
            let cases_for_side = [
                (
                    &cuff,
                    Process::Fold { courses: 24 },
                    slot(Zone::Cuff, "rib"),
                    vec![(1, [0.5, f64::from(ch - 24)], true)],
                ),
                (
                    &foot,
                    Process::ShortRows {
                        start: [heel_x, heel_y],
                        width: n / 2,
                        turns: 4,
                        step: 3,
                    },
                    slot(Zone::Heel, "ground"),
                    (0u32..9)
                        .flat_map(|i| {
                            let inset = 3 * i.min(8 - i);
                            let row = f64::from(heel_y + i) + 0.5;
                            [
                                (0, [f64::from(heel_x + inset), row], true),
                                (0, [f64::from(heel_x + n / 2 - inset), row], false),
                            ]
                        })
                        .collect(),
                ),
                (
                    &foot,
                    Process::HalfTerry {
                        start: [n / 4, sole_start],
                        count: [n / 2, sole_end - sole_start],
                    },
                    slot(Zone::Sole, "half"),
                    vec![
                        (1, [f64::from(n) / 2., f64::from(sole_start)], true),
                        (1, [f64::from(n) / 2., f64::from(sole_end)], false),
                    ],
                ),
            ];
            for (base, process, binding, edges) in cases_for_side {
                let sample =
                    compile_sample(&key("sock"), base, &library, Some((process, binding)), true)
                        .unwrap();
                assert_eq!(sample.representation(), &Representation::Equivalent);
                let rows = sample.ledger().panels[0].rows();
                let count: f64 = rows[1..].iter().map(|r| r.kept.weighted_stitches).sum();
                let expected = match process {
                    Process::Fold { .. } => {
                        assert_eq!(sample.directions(), [[0, -1]]);
                        cn * 24
                    }
                    Process::ShortRows { .. } => {
                        for (i, d) in sample.directions().iter().enumerate() {
                            assert_eq!(*d, [if i % 2 == 0 { 1 } else { -1 }, 0]);
                        }
                        9 * (n / 2) - 96
                    }
                    Process::HalfTerry { .. } => {
                        let plain =
                            compile_sample(&key("sock"), base, &library, None, true).unwrap();
                        let ground_length = |s: &Sample| {
                            s.ledger().panels[0]
                                .rows()
                                .iter()
                                .flat_map(|r| &r.kept.feeds)
                                .filter(|f| f.role == Role::Ground)
                                .map(|f| f.length_mm)
                                .sum::<f64>()
                        };
                        assert!((ground_length(&sample) / ground_length(&plain) - 1.).abs() < 1e-9);
                        assert!(
                            rows[1]
                                .kept
                                .feeds
                                .iter()
                                .any(|f| f.role == Role::Pile && f.mass_g > 0.)
                        );
                        (n / 2) * (sole_end - sole_start)
                    }
                };
                assert_eq!(count, f64::from(expected));
                let mut probes = vec![];
                for (axis, edge, enter) in edges {
                    for span in [1., 4.] {
                        for bend in [0., 0.6] {
                            for positive in [false, true] {
                                let mut xy = edge;
                                xy[axis] += if positive { 0.05 } else { -0.05 };
                                probes.push(probe(
                                    &sample,
                                    edge,
                                    xy,
                                    span,
                                    bend,
                                    positive == enter,
                                ));
                            }
                        }
                    }
                }
                cases.push(json!({"size":size.data.label,"sample":sample,"probes":probes}));
            }
        }
    }
    json!({"schema":"reachin.zone-samples.v1","cases":cases,"added_geometry":false,"host":"not_run","physical":"uncalibrated"})
}
#[path = "zone_samples/retained.rs"]
mod retained;
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--retained") {
        println!("{}", retained::audit());
        return;
    }
    println!("{}", audit());
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes_sides_bend_lod() {
        let report = audit();
        assert_eq!(report["cases"].as_array().unwrap().len(), 18);
    }
    #[test]
    fn unsupported_and_off_recover_base() {
        let sizes: SizeChart =
            serde_json::from_str(include_str!("../../../validation/sizing-v1/chart.json")).unwrap();
        let foot = panel(&sizes.input().sizes[0], LegSide::Left, false);
        let library = programs();
        let compile = |request, host| compile_sample(&key("sock"), &foot, &library, request, host);
        let off = compile(None, true).unwrap();
        assert_eq!(off.representation(), &Representation::Disabled);
        let process = Process::HalfTerry {
            start: [20, 10],
            count: [80, 30],
        };
        for (id, host) in [("half", false), ("rib", true), ("unknown", true)] {
            let fallback = compile(Some((process, slot(Zone::Sole, id))), host).unwrap();
            assert!(matches!(
                fallback.representation(),
                Representation::Unsupported(_)
            ));
            assert_eq!(json!(off.ledger()), json!(fallback.ledger()));
        }
        let bad = Process::ShortRows {
            start: [0, 10],
            width: 10,
            turns: 3,
            step: 2,
        };
        assert!(compile(Some((bad, slot(Zone::Heel, "ground"))), true).is_err());
    }
}
