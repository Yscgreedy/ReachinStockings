//! Authored chart witnesses on exactly retained raw triangles, before tangent splits.
use super::*;
use glam::Vec3;
use reachin_body::{BodySource, pose::evaluate_pose, skeleton::bones};
use reachin_core::{
    BuiltinMannequin, CutType, PosePreset, Recipe,
    knit_structure::{Boundary, Chart},
    product_compiler::zones::{self, Mask, Mode, Report, Rule},
    sizing::Region,
    stitch_chart::UParity,
};
use reachin_geometry::{
    generate_stocking_assets_with_provenance,
    stitch_tracking::{
        Binding as FaceBinding, Level, MaterialPoint, Outcome, PosedFace, Reference,
    },
};

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.), "{a} vs {b}");
}

// Independent oracle for two four-course bands, one course apart.
fn weights(course: u32, mid: u32) -> [f64; 3] {
    let ramp = |start: u32| match course.checked_sub(start) {
        Some(0 | 3) => 0.25,
        Some(1 | 2) => 0.75,
        _ => 0.,
    };
    let high = ramp(mid);
    let low = ramp(mid - 1) * (1. - high);
    [1. - high - low, low, high]
}

fn region_panel(size: &Asset<Size>, side: LegSide, region: Region) -> Panel {
    let r = *size
        .data
        .regions
        .iter()
        .find(|r| r.dimensions.region == region)
        .unwrap();
    let zone = match region {
        Region::Ankle => Zone::Ankle,
        Region::Knee => Zone::Knee,
        _ => unreachable!(),
    };
    let chart = StitchChart::try_new(
        ChartIdentity {
            piece_id: "pantyhose".into(),
            side,
            chart_id: format!("{region:?}").to_ascii_lowercase(),
            region,
            mapping_version: 1,
        },
        size.key.clone(),
        r,
        CourseEnd::HalfOpen,
    )
    .unwrap();
    let h = r.courses.get();
    let band = |program, craft, start| Rule {
        binding: Binding {
            craft: key(craft),
            ..slot(zone, program)
        },
        mode: Mode::Replace,
        mask: Mask::Band {
            start: [0, start],
            count: [r.needles.get(), 4],
            feather: [0., 2.],
        },
    };
    Panel {
        domain: Domain::Leg(chart),
        base: slot(zone, "ground"),
        rules: vec![
            band("rib", "rib-band", h / 2 - 1),
            band("ground", "plain-return", h / 2),
        ],
        keep_courses: 0..h,
    }
}

// Reintegrate the nominal swatch routes using the expected transition,
// independent of compiled cell weights and any surface sampling frequency.
fn check_ledger(report: &Report, library: &[Asset<Program>]) {
    assert_eq!(report.totals.len(), 2);
    for panel in &report.panels {
        let ([w, l], [n, h]) = panel.panel().domain.dimensions();
        let cell_area_mm2 = w * l / (f64::from(n) * f64::from(h));
        assert_eq!(panel.rows().len(), 3);
        for (i, row) in panel.rows().iter().enumerate() {
            assert!(row.unsupported.is_none());
            assert_eq!(row.mode, Mode::Replace);
            assert_eq!(row.cut.weighted_stitches, 0.);
            assert_eq!(row.cut.area_mm2, 0.);
            let p = &library
                .iter()
                .find(|a| a.key == row.binding.program)
                .unwrap()
                .data;
            let swatch = Chart::repeat(p.pattern, 4, 4, Boundary::Periodic)
                .unwrap()
                .swatch(
                    &p.fabric,
                    [w / f64::from(n), l / f64::from(h)],
                    p.diameter_mm,
                    &[p.extra; 4],
                )
                .unwrap();
            let count: f64 = (0..h).map(|y| weights(y, h / 2)[i] * f64::from(n)).sum();
            near(row.kept.weighted_stitches, count);
            near(row.kept.area_mm2, count * cell_area_mm2);
            assert_eq!(row.kept.feeds.len(), swatch.ledger.feeds.len());
            for (usage, feed) in row.kept.feeds.iter().zip(&swatch.ledger.feeds) {
                assert_eq!(usage.role, feed.role);
                near(usage.tex, feed.strands[0].authored_count.tex());
                let mut length = 0.;
                for route in swatch.routes.iter().filter(|r| r.role == feed.role) {
                    let row_mm: f64 = route
                        .needle_lengths_mm()
                        .collect::<Vec<_>>()
                        .into_iter()
                        .cycle()
                        .take(n as usize)
                        .sum();
                    for y in (route.course as u32..h).step_by(4) {
                        length += row_mm * weights(y, h / 2)[i];
                    }
                }
                near(usage.length_mm, length);
                near(
                    usage.mass_g,
                    length * feed.strands[0].authored_count.tex() * 1e-6,
                );
            }
        }
        near(panel.rows().iter().map(|r| r.kept.area_mm2).sum(), w * l);
    }
    for total in &report.totals {
        assert_eq!(
            total.kept.feeds.len(),
            if total.program == key("rib") { 2 } else { 1 }
        );
        let rows = report
            .panels
            .iter()
            .flat_map(|p| p.rows())
            .filter(|r| r.binding.program == total.program && r.mode == total.mode);
        near(
            total.kept.weighted_stitches,
            rows.clone().map(|r| r.kept.weighted_stitches).sum(),
        );
        near(
            total.kept.area_mm2,
            rows.clone().map(|r| r.kept.area_mm2).sum(),
        );
        assert_eq!(total.cut.area_mm2, 0.);
        for feed in &total.kept.feeds {
            let uses = rows
                .clone()
                .flat_map(|r| &r.kept.feeds)
                .filter(|f| f.role == feed.role);
            near(feed.length_mm, uses.clone().map(|f| f.length_mm).sum());
            near(feed.mass_g, uses.map(|f| f.mass_g).sum());
        }
    }
    near(
        report.totals.iter().map(|t| t.kept.area_mm2).sum(),
        report
            .panels
            .iter()
            .map(|p| {
                let ([w, l], _) = p.panel().domain.dimensions();
                w * l
            })
            .sum(),
    );
}

pub(super) fn audit() -> Value {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = 1.;
    let (assets, prov) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());

    let sizes: SizeChart =
        serde_json::from_str(include_str!("../../../../validation/sizing-v1/chart.json")).unwrap();
    let library = programs();
    // Frozen ordered source IDs near the rest skeleton joints. Adjacent entries pair opposite sides.
    let witnesses = [
        (
            LegSide::Left,
            Region::Knee,
            bones::CALF_L,
            3156,
            [1803, 1773, 1780],
        ),
        (
            LegSide::Right,
            Region::Knee,
            bones::CALF_R,
            844,
            [590, 567, 560],
        ),
        (
            LegSide::Left,
            Region::Ankle,
            bones::FOOT_L,
            4302,
            [2277, 2313, 2314],
        ),
        (
            LegSide::Right,
            Region::Ankle,
            bones::FOOT_R,
            1923,
            [1061, 1044, 1099],
        ),
    ];
    let mut cases = vec![];
    for size in &sizes.input().sizes {
        let panels = witnesses.map(|(side, region, _, _, _)| region_panel(size, side, region));
        let compile =
            |p: &[Panel]| zones::compile(&key("pantyhose"), p, &library, |_, _| None).unwrap();
        let ledger = compile(&panels);
        check_ledger(&ledger, &library);
        let off = compile(&panels.map(|mut panel| {
            panel.rules.clear();
            panel
        }));
        let mut probes = vec![];
        for (index, (side, region, joint, source_triangle, vertices)) in
            witnesses.into_iter().enumerate()
        {
            let center = vertices
                .map(|v| Vec3::from_array(assets.lod0.vertices[v as usize].position))
                .into_iter()
                .sum::<Vec3>()
                / 3.;
            let distance = center.distance(body.skeleton().joints[joint].world_position);
            assert!(distance < 0.06);
            let panel = &ledger.panels[index];
            let Domain::Leg(chart) = &panel.panel().domain else {
                unreachable!()
            };
            assert_eq!(chart.identity().side, side);
            assert_eq!(chart.identity().region, region);
            let mid = chart.rest().courses.get() / 2;
            let triangle = TriangleReference {
                patch: PatchKind::SingleLegRegion,
                corners: [(10, mid - 2), (18, mid - 2), (10, mid + 6)].map(|(needle, course)| {
                    chart
                        .from_indices(
                            needle,
                            0.,
                            IndexFraction {
                                index: course,
                                fraction: 0.,
                            },
                        )
                        .unwrap()
                }),
            };
            let binding = FaceBinding {
                source_triangle,
                vertices,
                reference: Reference::Leg(chart, &triangle),
            };
            let mut neutral = None;
            for preset in [
                PosePreset::Relaxed,
                PosePreset::Squat,
                PosePreset::SeatedCrossed,
            ] {
                recipe.pose.preset = preset;
                let palette = evaluate_pose(body.skeleton(), &recipe.pose, 0.);
                for level in [Level::Lod0, Level::Lod1, Level::Lod2] {
                    let face = PosedFace::bind(&assets, &prov, &binding, level, &palette).unwrap();
                    let positions = face.positions();
                    let first = Vec3::from_array(positions[0].map(|x| x as f32));
                    if level == Level::Lod0 {
                        if let Some(rest) = neutral {
                            assert!(first.distance(rest) > 1e-5)
                        } else {
                            neutral = Some(first)
                        }
                    }
                    let mut hits = vec![];
                    for y in mid - 2..=mid + 4 {
                        let b = (f64::from(y - (mid - 2)) + 0.5) / 8.;
                        let bary = [1. - 0.0625 - b, 0.0625, b];
                        let point = std::array::from_fn(|k| {
                            (0..3).map(|j| positions[j][k] * bary[j]).sum()
                        });
                        let outcome = face.lookup(point, UParity::Native).unwrap();
                        let Outcome::Mapped {
                            material: MaterialPoint::Leg(mapped),
                            ..
                        } = &outcome
                        else {
                            panic!("lost material reference")
                        };
                        let addr = &mapped.reference.address;
                        near(f64::from(addr.needle.index) + addr.needle.fraction, 10.5);
                        near(
                            f64::from(addr.course.index) + addr.course.fraction,
                            f64::from(y) + 0.5,
                        );
                        let mix = panel.at_address(&mapped.reference, None).unwrap();
                        assert!(!mix.cut);
                        assert_eq!(mix.weights, weights(y, mid));
                        assert!(
                            ledger.panels[index ^ 1]
                                .at_address(&mapped.reference, None)
                                .is_err()
                        );
                        assert_eq!(
                            off.panels[index]
                                .at_address(&mapped.reference, None)
                                .unwrap()
                                .weights,
                            [1.]
                        );
                        hits.push(json!({"outcome":outcome,"mix":mix}));
                    }
                    probes.push(json!({"panel":index,"pose":preset,"vertices":vertices,"triangle":triangle,"joint_distance_m":distance,"hits":hits}));
                }
            }
        }
        cases.push(json!({"size":size.data.label,"ledger":ledger,"probes":probes}));
    }
    json!({"schema":"reachin.zone-retained.v1","cases":cases,"body":recipe.pose.mannequin,"sizing":"nominal_charts_one_mesh","representation":"material_only","added_geometry":false,"host":"not_run"})
}
#[test]
fn retained_zone_export() {
    let bytes = serde_json::to_vec(&audit()).unwrap();
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for case in cases {
        assert_eq!(case["ledger"]["panels"].as_array().unwrap().len(), 4);
        let probes = case["probes"].as_array().unwrap();
        assert_eq!(probes.len(), 36);
        for probe in probes {
            assert_eq!(probe["hits"].as_array().unwrap().len(), 7);
            let panel = &case["ledger"]["panels"][probe["panel"].as_u64().unwrap() as usize];
            let chart = &panel["panel"]["domain"]["Leg"];
            let rows = panel["rows"].as_array().unwrap();
            assert_eq!(rows[0]["binding"], panel["panel"]["base"]);
            for i in 0..2 {
                assert_eq!(
                    rows[i + 1]["binding"],
                    panel["panel"]["rules"][i]["binding"]
                );
            }
            let mid = chart["rest"]["courses"].as_u64().unwrap() as u32 / 2;
            for (i, hit) in probe["hits"].as_array().unwrap().iter().enumerate() {
                let address = &hit["outcome"]["material"]["reference"]["address"];
                assert_eq!(address["chart"], chart["identity"]);
                assert_eq!(address["rest_pattern"], chart["rest_pattern"]);
                assert_eq!(
                    hit["mix"]["weights"],
                    json!(weights(mid - 2 + i as u32, mid))
                );
            }
        }
    }
}
