//! Sparse, synthetic chart authoring on production thigh-high geometry (#193).
use glam::DVec3;
use reachin_body::{BodySource, pose::evaluate_pose};
use reachin_core::{
    BuiltinMannequin, PatternType, PosePreset, Recipe,
    leg_override::LegSide,
    pattern_layer::{
        preview::{AssetSampler, Preview, SIZE},
        *,
    },
    product::AssetRef,
    sizing::{Dimensions, Region as Band, RestRegion},
    stitch_chart::{
        ChartError, ChartIdentity, CourseEnd, IndexFraction, PatchKind, StitchChart,
        TriangleReference, UParity,
    },
    wardrobe::Scope,
};
use reachin_geometry::{
    generate_stocking_assets_for_body, generate_stocking_assets_with_provenance, stitch_tracking::*,
};
use reachin_textile::baker::builtin_design_mask;
use sha2::{Digest, Sha256};

// Frozen raw LOD0 triangle and ordered vertices. Rows are left then right.
// Columns are ankle, posterior calf, cuff and a deliberate decimation loss.
type Face = (u32, [u32; 3]);
fn witnesses(body: BuiltinMannequin) -> [[Face; 4]; 2] {
    match body {
        BuiltinMannequin::Cc0FemaleStandard => [
            [
                (2415, [1301, 1266, 1298]),
                (1957, [1193, 1200, 1201]),
                (1545, [905, 906, 907]),
                (1909, [1145, 1164, 1175]),
            ],
            [
                (2159, [429, 399, 430]),
                (443, [324, 332, 333]),
                (32, [37, 38, 39]),
                (395, [276, 307, 296]),
            ],
        ],
        BuiltinMannequin::Cc0FemaleGeneric => [
            [
                (619, [307, 309, 374]),
                (708, [357, 420, 422]),
                (1624, [870, 869, 899]),
                (922, [524, 479, 478]),
            ],
            [
                (2678, [1497, 1476, 1475]),
                (2497, [1374, 1399, 1402]),
                (1748, [990, 991, 992]),
                (2289, [1262, 1292, 1293]),
            ],
        ],
        BuiltinMannequin::Cc0FemaleAthletic => [
            [
                (1773, [1012, 968, 1014]),
                (1343, [740, 782, 784]),
                (34, [38, 39, 40]),
                (1177, [651, 694, 693]),
            ],
            [
                (1642, [903, 943, 944]),
                (1354, [744, 788, 790]),
                (104, [100, 101, 102]),
                (1104, [615, 656, 654]),
            ],
        ],
    }
}

const PIECE: &str = "thigh-high";
const OFFSETS: [i64; 7] = [-11, -5, -1, 0, 1, 5, 11];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motif {
    Ankle,
    Diamond,
    Back,
    Cuff,
}
use Motif::*;

fn chart(side: LegSide, region: Band) -> StitchChart {
    StitchChart::try_new(
        ChartIdentity {
            piece_id: PIECE.into(),
            side,
            chart_id: format!("{region:?}"),
            region,
            mapping_version: 1,
        },
        AssetRef {
            id: "sparse-rest".into(),
            revision: 1,
        },
        RestRegion {
            dimensions: Dimensions {
                region,
                start_mm: match region {
                    Band::Ankle => 140.,
                    Band::Calf => 300.,
                    Band::Cuff => 600.,
                    _ => unreachable!(),
                },
                length_mm: 64.,
                circumference_mm: 256.,
            },
            needles: 128.try_into().unwrap(),
            courses: 128.try_into().unwrap(),
        },
        CourseEnd::HalfOpen,
    )
    .unwrap()
}

// A 64x1 linear data plane for the seam, exercising the external asset cache.
struct Seam([u8; SIZE]);
impl AssetSampler for Seam {
    fn version(&self) -> &'static str {
        "seam-v1"
    }
    fn sample(&self, asset: &MaskAsset, [u, _]: [f64; 2]) -> Result<f32, String> {
        assert_eq!(asset.key.id, "stripe");
        Ok(self.0[(u * SIZE as f64) as usize] as f32 / 255.)
    }
}

fn document(motif: Motif, seam: &Seam) -> PatternLayers {
    let mut assets = vec![];
    let mut layer = PatternLayer {
        id: format!("{motif:?}"),
        scope: Scope::Both,
        enabled: true,
        source: PatternSource::Builtin {
            pattern: PatternType::Argyle,
        },
        region: Region::Full {},
        transform: Transform2d {
            address: [AddressMode::Repeat; 2],
            ..Default::default()
        },
        mask_gain: 1.,
        dye: None,
        craft: CraftIntent::Jacquard,
        craft_intensity: 1.,
        overlap: OverlapRule::Over,
    };
    match motif {
        Ankle => {
            layer.scope = Scope::Left;
            layer.region = Region::Rect {
                min: [0., 0.5],
                max: [0.125, 7. / 12.],
            };
            layer.source = PatternSource::Builtin {
                pattern: PatternType::HeartMotif,
            };
        }
        Diamond => layer.transform.offset[0] = -1. / 12.,
        Back => {
            let key = AssetRef {
                id: "stripe".into(),
                revision: 1,
            };
            assets.push(MaskAsset {
                key: key.clone(),
                kind: AssetKind::SyntheticMask,
                encoding: MaskEncoding::LinearCoverage,
                content_sha256: Sha256::digest(seam.0)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect(),
            });
            layer.source = PatternSource::Asset { key };
        }
        Cuff => {
            layer.source = PatternSource::Builtin {
                pattern: PatternType::EyeletLace,
            };
            layer.transform.offset[1] = -1. / 384.;
        }
    }
    PatternLayers::try_new(PIECE.into(), Scope::Both, assets, vec![layer]).unwrap()
}

fn mask(doc: &PatternLayers, side: Scope, design_uv: [f64; 2], seam: &Seam) -> PatternSample {
    let point = SamplePoint {
        piece_id: PIECE,
        side,
        design_uv,
    };
    let values = doc
        .mask_requests(&point)
        .unwrap()
        .into_iter()
        .map(|request| {
            let coverage = match request.source {
                PatternSource::Builtin { pattern } => {
                    builtin_design_mask(pattern, request.source_uv)
                }
                PatternSource::Asset { .. } => seam
                    .sample(request.asset.as_ref().unwrap(), request.source_uv)
                    .unwrap(),
            };
            MaskValue {
                request,
                coverage: coverage.into(),
            }
        })
        .collect::<Vec<_>>();
    doc.evaluate(&point, &values).unwrap()
}

fn cached(doc: &PatternLayers, side: Scope, seam: &Seam) -> Preview {
    let mut view = Preview::new(side, builtin_design_mask).unwrap();
    let cold = view.update_with_assets(doc, Some(seam)).unwrap();
    let warm = view.update_with_assets(doc, Some(seam)).unwrap();
    assert_eq!(cold.rebuilt, warm.reused);
    assert!(!warm.recomposed && warm.sampler_calls == 0);
    view
}

fn mapped(outcome: Outcome) -> ([f64; 3], reachin_core::stitch_chart::MappedSample) {
    match outcome {
        Outcome::Mapped {
            position,
            material: MaterialPoint::Leg(sample),
            ..
        } => (position, sample),
        other => panic!("expected live leg witness: {other:?}"),
    }
}

#[derive(Default)]
struct InverseStats {
    certified: usize,
    invalid: usize,
    index_changes: usize,
    worst: [f64; 2],
    worst_mask: f64,
}
impl InverseStats {
    fn observe(
        &mut self,
        face: PosedFace<'_>,
        xyz: [f64; 3],
        expected: &reachin_core::stitch_chart::MappedSample,
        coverage: f64,
        (doc, scope, seam): (&PatternLayers, Scope, &Seam),
        label: std::fmt::Arguments<'_>,
    ) {
        // Independent inverse from the skinned point. Only U is periodic.
        let inverse = face
            .lookup_certified_leg(xyz)
            .unwrap_or_else(|e| panic!("{label}: {e:?}"));
        assert_eq!(&inverse, expected, "{label}");
        self.certified += 1;
        // Observe the old floating inverse separately. Its boundary outcomes
        // are diagnostic only and are never used as cell identity.
        match face.lookup(xyz, UParity::Native) {
            Ok(outcome) => {
                let (_, old) = mapped(outcome);
                let old = old.reference.address;
                let new = &expected.reference.address;
                if (old.needle.index, old.course.index) != (new.needle.index, new.course.index) {
                    self.index_changes += 1;
                }
            }
            Err(Failure::Chart(ChartError::Unrepresentable)) => {
                println!("legacy inverse {label} Unrepresentable");
                self.invalid += 1;
            }
            Err(reason) => panic!("{label}: {reason:?}"),
        }
        let a = &inverse.reference.address;
        let b = &expected.reference.address;
        // Difference the cell integers separately so that adding a small
        // fraction to a large index cannot hide a change at the cell edge.
        let delta = |x: &IndexFraction, y: &IndexFraction| {
            ((f64::from(x.index) - f64::from(y.index)) + (x.fraction - y.fraction)).abs()
        };
        let du = delta(&a.needle, &b.needle);
        self.worst[0] = self.worst[0].max(du.min(128. - du));
        self.worst[1] = self.worst[1].max(delta(&a.course, &b.course));
        let observed = mask(doc, scope, inverse.canonical_uv, seam);
        self.worst_mask = self
            .worst_mask
            .max((coverage - observed.mask_coverage).abs() * 255.);
    }
}

// Change only the chart origin on the very same posed calf point. The first
// pair straddles the seam, the second an interior needle. Both straddle an
// interior course. Smaller shifts disappear when added to a whole local
// displacement in binary64, and must never be reported as integer hits.
fn boundary_controls(
    assets: &reachin_geometry::StockingAssetSet,
    prov: &reachin_geometry::AssetProvenance,
    palette: &reachin_body::pose::SkinPalette,
    chart: &StitchChart,
    (source_triangle, vertices): Face,
) {
    let origin = |n, c, f| {
        chart
            .from_indices(
                n,
                f,
                IndexFraction {
                    index: c,
                    fraction: f,
                },
            )
            .unwrap()
    };
    let triangle = |n: i64, c: u32, f: f64| TriangleReference {
        patch: PatchKind::SingleLegRegion,
        corners: [
            origin(n - 32, c - 4, f),
            origin(n + 32, c - 4, f),
            origin(n - 32, c + 12, f),
        ],
    };
    let reference = triangle(0, 65, 0.);
    let binding = Binding {
        source_triangle,
        vertices,
        reference: Reference::Leg(chart, &reference),
    };
    let bind = |b| PosedFace::bind(assets, prov, b, Level::Lod0, palette).unwrap();
    let (xyz, prior) = mapped(track(
        Ok(bind(&binding)),
        [0.25, 0.5, 0.25],
        UParity::Native,
        None,
    ));
    assert_eq!(bind(&binding).lookup_certified_leg(xyz).unwrap(), prior);
    // Move the actual point across both axes with the chart held fixed.
    for step in [-1., 1.] {
        let d = step * 2_f64.powi(-20);
        let weights = [0.25 - 2. * d, 0.5 + d, 0.25 + d];
        let (point, forward) = mapped(track(Ok(bind(&binding)), weights, UParity::Native, None));
        let address = bind(&binding).lookup_certified_leg(point).unwrap();
        assert_eq!(address, forward);
        let a = address.reference.address;
        assert_eq!(
            (a.needle.index, a.course.index),
            if d < 0. { (127, 64) } else { (0, 65) }
        );
        assert!(a.needle.fraction > 0. && a.course.fraction > 0.);
    }
    for center in [0, 7] {
        for (d, exact) in [(0.25, true), (2_f64.powi(-44), true), (f64::EPSILON, false)] {
            for (n, c, f) in [(center - 1, 64, 1. - d), (center, 65, d)] {
                let shifted = triangle(n, c, f);
                let control = Binding {
                    source_triangle,
                    vertices,
                    reference: Reference::Leg(chart, &shifted),
                };
                let result = PosedFace::bind(assets, prov, &control, Level::Lod0, palette)
                    .unwrap()
                    .lookup_certified_leg(xyz);
                if exact {
                    assert_eq!(result.unwrap().reference, origin(n, c, f));
                } else {
                    assert_eq!(result, Err(InverseError::Ambiguous));
                }
            }
        }
    }
    // Within the old plane tolerance but one ULP off the exact plane.
    let [a, b, c] = bind(&binding).positions().map(DVec3::from_array);
    let normal = (b - a).cross(c - a).abs();
    let axis = (0..3)
        .max_by(|&i, &j| normal[i].total_cmp(&normal[j]))
        .unwrap();
    let mut off = xyz;
    off[axis] = off[axis].next_up();
    assert_eq!(
        bind(&binding).lookup_certified_leg(off),
        Err(InverseError::Ambiguous)
    );
    assert_eq!(bind(&binding).lookup_certified_leg(xyz).unwrap(), prior);
}

fn main() {
    let mut seam = Seam([0; SIZE]);
    seam.0[0] = 255;
    seam.0[SIZE - 1] = 255;
    let mut total = 0;
    let mut stats = InverseStats::default();
    let mut pixel_checks = 0;
    let mut loss = 0;
    for mannequin in BuiltinMannequin::ALL {
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let mut recipe = Recipe::default();
        recipe.pose.mannequin = mannequin;
        let (assets, prov) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
        let legacy = generate_stocking_assets_for_body(&recipe, body.as_ref());
        for (a, b) in [
            (&assets.lod0, &legacy.lod0),
            (&assets.lod1, &legacy.lod1),
            (&assets.lod2, &legacy.lod2),
        ] {
            assert!(
                a.indices == b.indices
                    && a.quads == b.quads
                    && a.squish_morph_deltas == b.squish_morph_deltas
            );
            assert!(
                bytemuck::cast_slice::<_, u8>(&a.vertices)
                    == bytemuck::cast_slice::<_, u8>(&b.vertices)
            );
        }
        let palettes = [
            PosePreset::Relaxed,
            PosePreset::Squat,
            PosePreset::SeatedCrossed,
        ]
        .map(|preset| {
            recipe.pose.preset = preset;
            evaluate_pose(body.skeleton(), &recipe.pose, 0.)
        });
        for ((side, scope), faces) in [(LegSide::Left, Scope::Left), (LegSide::Right, Scope::Right)]
            .into_iter()
            .zip(witnesses(mannequin))
        {
            for motif in [Ankle, Diamond, Back, Cuff] {
                let (region, (source_triangle, vertices), u, v) = match motif {
                    Ankle => (Band::Ankle, faces[0], 9_i64, 69_u32),
                    Diamond | Back => (Band::Calf, faces[1], 0, 65),
                    Cuff => (Band::Cuff, faces[2], 0, 65),
                };
                let chart = chart(side, region);
                let corner = |n, c| {
                    chart
                        .from_indices(
                            n,
                            0.,
                            IndexFraction {
                                index: c,
                                fraction: 0.,
                            },
                        )
                        .unwrap()
                };
                let tri = |lift| TriangleReference {
                    patch: PatchKind::SingleLegRegion,
                    corners: [
                        corner(u - 32 + lift, v - 4),
                        corner(u + 32 + lift, v - 4),
                        corner(u - 32 + lift, v + 12),
                    ],
                };
                let reference = tri(0);
                let binding = Binding {
                    source_triangle,
                    vertices,
                    reference: Reference::Leg(&chart, &reference),
                };
                let doc = document(motif, &seam);
                let view = cached(&doc, scope, &seam);
                let mut disabled = doc.clone();
                let mut layers = doc.layers().to_vec();
                layers[0].enabled = false;
                disabled
                    .replace_content(doc.assets().to_vec(), layers)
                    .unwrap();
                let mut phase = [0_f64; 7];
                let mut travel = 0_f64;
                for (j, offset) in OFFSETS.into_iter().enumerate() {
                    let t = offset as f64 / 64.;
                    let weights = [0.25 - t, 0.5 + t, 0.25];
                    let expected = chart.project(&corner(u + offset, v)).unwrap();
                    let baseline = mask(&doc, scope, expected.canonical_uv, &seam);
                    phase[j] = baseline.mask_coverage;
                    assert_eq!(
                        mask(&disabled, scope, expected.canonical_uv, &seam),
                        PatternSample::default()
                    );
                    let mut rest = None;
                    for (pose, palette) in palettes.iter().enumerate() {
                        for level in [Level::Lod0, Level::Lod1, Level::Lod2] {
                            let bind = || PosedFace::bind(&assets, &prov, &binding, level, palette);
                            let (xyz, sample) =
                                mapped(track(bind(), weights, UParity::Native, None));
                            assert_eq!(sample, expected);
                            let xyz_vec = DVec3::from_array(xyz);
                            let origin = *rest.get_or_insert(xyz_vec);
                            if pose > 0 && level == Level::Lod0 {
                                travel = travel.max(xyz_vec.distance(origin));
                            }
                            let live = mask(&doc, scope, sample.canonical_uv, &seam);
                            assert_eq!(live, baseline);
                            // Compare the same face with its chart lifted one complete turn.
                            let lifted = tri(128);
                            let alias = Binding {
                                reference: Reference::Leg(&chart, &lifted),
                                ..binding
                            };
                            let (again, wrapped) = mapped(track(
                                PosedFace::bind(&assets, &prov, &alias, level, palette),
                                weights,
                                UParity::Native,
                                None,
                            ));
                            assert_eq!(again, xyz);
                            assert_eq!(wrapped.reference.address, sample.reference.address);
                            assert_eq!(wrapped.reference.u_winding, sample.reference.u_winding + 1);
                            assert_eq!(live, mask(&doc, scope, wrapped.canonical_uv, &seam));
                            // Only compare exact cache centres, never a nearby texel.
                            let pixel = sample.canonical_uv.map(|x| x * SIZE as f64 - 0.5);
                            if pixel.iter().all(|x| x.fract() == 0.) {
                                assert_eq!(
                                    view.pixels()[pixel[1] as usize * SIZE + pixel[0] as usize],
                                    live
                                );
                                pixel_checks += 1;
                            }
                            total += 1;
                            let label = format!(
                                "{mannequin:?} {side:?} {motif:?} pose={pose} {level:?} offset={offset}"
                            );
                            stats.observe(
                                bind().unwrap(),
                                xyz,
                                &expected,
                                live.mask_coverage,
                                (&doc, scope, &seam),
                                format_args!("{label}"),
                            );
                        }
                    }
                }
                println!(
                    "{mannequin:?} {side:?} {motif:?} face={source_triangle} motion_m={travel:.6} coverage={phase:?}"
                );
                let mut reset = view;
                let work = reset.update_with_assets(&disabled, None).unwrap();
                assert_eq!(work.sampler_calls, 0);
                assert!(
                    reset
                        .pixels()
                        .iter()
                        .all(|p| *p == PatternSample::default())
                );

                assert!(travel > 1e-4);
                if motif != Ankle {
                    let v = v as f64 / 128.;
                    let a = mask(&doc, scope, [1e-8, v], &seam);
                    let b = mask(&doc, scope, [1. - 1e-8, v], &seam);
                    assert!((a.mask_coverage - b.mask_coverage).abs() * 255. <= 1.);
                }
                match motif {
                    Ankle if side == LegSide::Right => assert_eq!(phase, [0.; 7]),
                    Back => assert_eq!(phase, [0., 0., 1., 1., 1., 0., 0.]),
                    _ => assert!(phase[3] > 0. && phase.iter().any(|x| *x != phase[3])),
                }
                if motif == Back {
                    boundary_controls(&assets, &prov, &palettes[0], &chart, faces[1]);
                    let bad = TriangleReference {
                        corners: std::array::from_fn(|_| corner(0, v)),
                        ..reference
                    };
                    let degenerate = Binding {
                        reference: Reference::Leg(&chart, &bad),
                        ..binding
                    };
                    let bind = |b, level| PosedFace::bind(&assets, &prov, b, level, &palettes[0]);
                    let check = |face| track(face, [0.25, 0.5, 0.25], UParity::Native, None);
                    assert!(matches!(
                        check(bind(&degenerate, Level::Lod0)),
                        Outcome::Unmapped {
                            reason: Failure::Chart(ChartError::DegenerateReference)
                        }
                    ));
                    assert!(matches!(
                        check(Err(Failure::MissingReference)),
                        Outcome::Unmapped {
                            reason: Failure::MissingReference
                        }
                    ));
                    let legacy_uv = [0.375, 0.25];
                    let fallback = track(
                        Err(Failure::MissingReference),
                        [0.25, 0.5, 0.25],
                        UParity::Native,
                        Some(legacy_uv),
                    );
                    assert!(
                        matches!(fallback, Outcome::LegacyUvOnly { legacy_uv: uv, .. } if uv == legacy_uv)
                    );
                    let opposite = witnesses(mannequin)[usize::from(side == LegSide::Left)][1];
                    let wrong = Binding {
                        source_triangle: opposite.0,
                        vertices: opposite.1,
                        reference: Reference::Leg(&chart, &reference),
                    };
                    assert!(matches!(
                        check(bind(&wrong, Level::Lod0)),
                        Outcome::Unmapped {
                            reason: Failure::WrongOwner
                        }
                    ));
                    let lost = Binding {
                        source_triangle: faces[3].0,
                        vertices: faces[3].1,
                        ..binding
                    };
                    assert!(bind(&lost, Level::Lod0).is_ok());
                    let mut failed = false;
                    for level in [Level::Lod1, Level::Lod2] {
                        match check(bind(&lost, level)) {
                            Outcome::Unmapped {
                                reason: reason @ (Failure::Collapsed | Failure::Replaced),
                            } => {
                                println!(
                                    "invalid face={} {level:?} {reason:?}",
                                    lost.source_triangle
                                );
                                failed = true;
                                loss += 1;
                            }
                            Outcome::Mapped { .. } => {}
                            other => panic!("{other:?}"),
                        }
                    }
                    assert!(failed);
                }
            }
        }
    }
    let InverseStats {
        certified,
        invalid: invalid_inverse,
        index_changes,
        worst,
        worst_mask,
    } = stats;
    println!(
        "samples={total} certified={certified} exact_cache_centres={pixel_checks} lost={loss} legacy_invalid={invalid_inverse} legacy_cell_changes={index_changes} max_inverse_needle_course={worst:?} max_inverse_mask_lsb={worst_mask}"
    );
    assert_eq!(total, 1512);
    assert_eq!(certified, total);
    assert_eq!(pixel_checks, 1026);
    assert_eq!(loss, 8);
    assert!(worst[0] <= 0.1 && worst[1] <= 0.1 && worst_mask <= 1.);
}
