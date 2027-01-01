use reachin_body::{BodySource, pose::evaluate_pose};
use reachin_core::{
    BuiltinMannequin, CutType, PosePreset, Recipe,
    leg_override::LegSide::{Left, Right},
    product::AssetRef,
    sizing::{Dimensions, Region, RestRegion},
    stitch_chart::{
        ChartError, ChartIdentity, CourseEnd, IndexFraction, PatchKind, StitchChart,
        TriangleReference, UParity,
        patch::{Identity, Owner, PatchChart},
    },
};
use reachin_geometry::{generate_stocking_assets_with_provenance, stitch_tracking::*};

fn rest() -> AssetRef {
    AssetRef {
        id: "standard-rest".into(),
        revision: 1,
    }
}
fn patch(owner: Owner) -> PatchChart {
    PatchChart::new(
        Identity {
            piece_id: "pantyhose".into(),
            owner,
            chart_id: "local".into(),
            mapping_version: 3,
            rest_pattern: rest(),
        },
        [8, 16],
        [32., 48.],
    )
    .unwrap()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} vs {b}")
}
fn leg() -> (StitchChart, TriangleReference) {
    let chart = StitchChart::try_new(
        ChartIdentity {
            piece_id: "pantyhose".into(),
            side: Right,
            chart_id: "knee".into(),
            region: Region::Knee,
            mapping_version: 3,
        },
        rest(),
        RestRegion {
            dimensions: Dimensions {
                region: Region::Knee,
                start_mm: 500.,
                length_mm: 80.,
                circumference_mm: 300.,
            },
            needles: 300.try_into().unwrap(),
            courses: 160.try_into().unwrap(),
        },
        CourseEnd::HalfOpen,
    )
    .unwrap();
    let corners = [(299, 10), (301, 10), (299, 12)].map(|(n, c)| {
        chart
            .from_indices(
                n,
                0.5,
                IndexFraction {
                    index: c,
                    fraction: 0.,
                },
            )
            .unwrap()
    });
    (
        chart,
        TriangleReference {
            patch: PatchKind::SingleLegRegion,
            corners,
        },
    )
}

#[test]
fn bounded_edges_mirror_and_bad_references() {
    for owner in [Owner::SharedCrotch, Owner::Toe(Left), Owner::Toe(Right)] {
        let c = patch(owner);
        let tri = [[0., 0.], [8., 0.], [0., 16.]].map(|x| c.from_indices(x).unwrap());
        let a = c
            .lookup(&tri, [0.125, 0.625, 0.25], UParity::Native)
            .unwrap();
        assert_eq!(a.canonical_uv, [0.625, 0.25]);
        assert_eq!(a.declared_rest_mm, [20., 12.]);
        assert_eq!(c.from_declared_rest_mm(a.declared_rest_mm).unwrap(), a);
        let mirror = |a| {
            c.lookup(
                &[a, tri[1].clone(), tri[2].clone()],
                [1., 0., 0.],
                UParity::ReflectU,
            )
            .unwrap()
        };
        assert_eq!(mirror(mirror(a.clone())), a);
        assert_eq!(
            c.lookup(&tri, [1., 0., 0.], UParity::ReflectU).unwrap(),
            tri[1]
        );
        assert!(c.from_indices([8.01, 0.]).is_err());
        assert!(c.from_declared_rest_mm([0., 48.01]).is_err());
        let mut wrong = tri.clone();
        wrong[2].chart = patch(if owner == Owner::SharedCrotch {
            Owner::Toe(Left)
        } else {
            Owner::SharedCrotch
        });
        assert_eq!(
            c.lookup(&wrong, [1., 0., 0.], UParity::Native),
            Err(ChartError::IdentityMismatch)
        );
        wrong[2] = tri[0].clone();
        assert_eq!(
            c.lookup(&wrong, [1., 0., 0.], UParity::Native),
            Err(ChartError::DegenerateReference)
        );
    }
}

#[test]
fn real_posed_pantyhose_preserve_owned_points_on_exact_lods() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = 1.;
    let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
    let (chart, tri) = leg();
    let patches = [Owner::Toe(Left), Owner::Toe(Right), Owner::SharedCrotch].map(patch);
    let corners = patches
        .each_ref()
        .map(|c| [[1., 2.], [5., 2.], [1., 10.]].map(|x| c.from_indices(x).unwrap()));
    // Ordered LOD0 witnesses frozen on the bundled standard body. No UV search.
    let bindings = [
        Binding {
            source_triangle: 4608,
            vertices: [2208, 2487, 2488],
            reference: Reference::Patch(&patches[0], &corners[0]),
        },
        Binding {
            source_triangle: 6063,
            vertices: [3122, 3123, 3193],
            reference: Reference::Patch(&patches[1], &corners[1]),
        },
        Binding {
            source_triangle: 339,
            vertices: [232, 242, 233],
            reference: Reference::Patch(&patches[2], &corners[2]),
        },
        Binding {
            source_triangle: 724,
            vertices: [501, 502, 503],
            reference: Reference::Leg(&chart, &tri),
        },
    ];
    let mut positions = [[0.; 3]; 4];
    let mut worst = 0f64;
    let b = [0.125, 0.625, 0.25];
    for preset in [
        PosePreset::Relaxed,
        PosePreset::Squat,
        PosePreset::SeatedCrossed,
    ] {
        recipe.pose.preset = preset;
        let palette = evaluate_pose(body.skeleton(), &recipe.pose, 0.);
        for level in [Level::Lod0, Level::Lod1, Level::Lod2] {
            for (i, binding) in bindings.iter().enumerate() {
                let face = PosedFace::bind(&assets, &provenance, binding, level, &palette).unwrap();
                let points = face.positions();
                let outside = std::array::from_fn(|k| points[0][k] * 2. - points[1][k]);
                assert!(face.lookup(outside, UParity::Native).is_err());
                let point = std::array::from_fn(|k| (0..3).map(|j| points[j][k] * b[j]).sum());
                if i == 2 {
                    // Original ordered saddle corners and b give (3.5, 4)
                    // independently of the posed XYZ and the inverse.
                    let expected = patches[2].from_indices([3.5, 4.]).unwrap();
                    assert_eq!(face.verify_patch_point(point, &expected), Ok(()));
                    let other = patches[1].from_indices([3.5, 4.]).unwrap();
                    assert_eq!(
                        face.verify_patch_point(point, &other),
                        Err(InverseError::Invalid(ChartError::IdentityMismatch))
                    );
                }
                let outcome = face.lookup(point, UParity::Native).unwrap();
                let receipt = serde_json::to_value(&outcome).unwrap();
                assert_eq!(receipt["status"], "mapped");
                assert_eq!(receipt["source_triangle"], binding.source_triangle);
                if i == 3 {
                    let seam = track(Ok(face), [0.5, 0.25, 0.25], UParity::Native, None);
                    let Outcome::Mapped {
                        material: MaterialPoint::Leg(a),
                        ..
                    } = seam
                    else {
                        panic!("lost seam")
                    };
                    assert_eq!(a.reference.u_winding, 1);
                    assert_eq!(a.canonical_uv[0], 0.);
                }
                let Outcome::Mapped {
                    position, material, ..
                } = outcome
                else {
                    panic!("{outcome:?}")
                };
                if level == Level::Lod0 {
                    if preset == PosePreset::Relaxed {
                        positions[i] = position
                    } else {
                        assert!(
                            position
                                .iter()
                                .zip(positions[i])
                                .any(|(a, b)| (a - b).abs() > 1e-5)
                        )
                    }
                }
                let (uv, expected) = match material {
                    MaterialPoint::Patch(a) => {
                        assert_eq!(a.chart, patches[i]);
                        assert_eq!(a.chart.identity().mapping_version, 3);
                        (a.canonical_uv, [3.5 / 8., 4. / 16.])
                    }
                    MaterialPoint::Leg(a) => {
                        assert_eq!(i, 3);
                        assert_eq!(a.reference.address.chart.side, Right);
                        assert_eq!(a.reference.u_winding, 1);
                        (a.canonical_uv, [0.75 / 300., 10.5 / 160.])
                    }
                };
                for (v, target) in uv.into_iter().zip(expected) {
                    worst = worst.max((v - target).abs());
                    near(v, target);
                }
            }
        }
    }
    println!("36 retained material lookups, max UV error {worst:e}");
    let palette = evaluate_pose(body.skeleton(), &recipe.pose, 0.);
    let mut stale = provenance.clone();
    stale.lod1.as_mut().unwrap().vertex_destinations[2208] = None;
    assert!(matches!(
        PosedFace::bind(&assets, &stale, &bindings[0], Level::Lod1, &palette),
        Err(Failure::InvalidProvenance)
    ));
    stale.lod2 = None;
    assert!(matches!(
        PosedFace::bind(&assets, &stale, &bindings[0], Level::Lod2, &palette),
        Err(Failure::MissingLod)
    ));
    let mut broken = palette;
    broken.matrices[7][0][0] = f32::NAN;
    assert!(matches!(
        PosedFace::bind(&assets, &provenance, &bindings[0], Level::Lod0, &broken),
        Err(Failure::Chart(ChartError::InvalidSurface))
    ));
    let fallback = |binding: &Binding, level| {
        track(
            PosedFace::bind(&assets, &provenance, binding, level, &palette),
            b,
            UParity::Native,
            Some([0.25, 0.5]),
        )
    };
    for wrong in [
        Reference::Patch(&patches[1], &corners[1]),
        Reference::Patch(&patches[2], &corners[2]),
        Reference::Leg(&chart, &tri),
    ] {
        let bad = Binding {
            source_triangle: 4608,
            vertices: [2208, 2487, 2488],
            reference: wrong,
        };
        assert!(matches!(
            fallback(&bad, Level::Lod0),
            Outcome::LegacyUvOnly {
                reason: Failure::WrongOwner,
                ..
            }
        ));
    }
    let mut lost = Binding {
        source_triangle: 734,
        vertices: [519, 520, 506],
        reference: Reference::Leg(&chart, &tri),
    };
    let shared_on_leg = Binding {
        source_triangle: 724,
        vertices: [501, 502, 503],
        reference: Reference::Patch(&patches[2], &corners[2]),
    };
    assert!(matches!(
        fallback(&shared_on_leg, Level::Lod0),
        Outcome::LegacyUvOnly {
            reason: Failure::WrongOwner,
            ..
        }
    ));
    assert!(matches!(
        fallback(&lost, Level::Lod2),
        Outcome::LegacyUvOnly {
            reason: Failure::Collapsed | Failure::Replaced,
            legacy_uv: [0.25, 0.5]
        }
    ));
    lost.vertices.swap(0, 1);
    assert!(matches!(
        fallback(&lost, Level::Lod0),
        Outcome::LegacyUvOnly {
            reason: Failure::InvalidProvenance,
            ..
        }
    ));
    assert!(matches!(
        track(
            Err(Failure::MissingReference),
            b,
            UParity::Native,
            Some([f64::NAN, 0.])
        ),
        Outcome::Unmapped { .. }
    ));
}

#[test]
fn locate_shared_patch_before_filtering_by_retention() {
    let body = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
        .load()
        .unwrap();
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = BuiltinMannequin::Cc0FemaleStandard;
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = 1.;
    let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
    let palette = evaluate_pose(body.skeleton(), &recipe.pose, 0.);
    let chart = patch(Owner::SharedCrotch);
    let corners = [[1., 2.], [5., 2.], [1., 10.]].map(|p| chart.from_indices(p).unwrap());
    let original = Binding {
        source_triangle: 339,
        vertices: [232, 242, 233],
        reference: Reference::Patch(&chart, &corners),
    };
    // Author a second triangle on another actual mixed-support face.
    // These coordinates are test data, not a generated saddle atlas.
    let other = assets.lod0.indices.as_chunks::<3>().0.iter().enumerate()
        .filter(|(i, _)| *i != 339)
        .map(|(i, &vertices)| Binding {
            source_triangle: i as u32,
            vertices,
            reference: Reference::Patch(&chart, &corners),
        })
        .find(|b| PosedFace::bind(&assets, &provenance, b, Level::Lod0, &palette).is_ok())
        .expect("second shared witness");
    let adjacent = [[5., 10.], [1., 10.], [5., 2.]].map(|p| chart.from_indices(p).unwrap());
    let neighbour = Binding {
        reference: Reference::Patch(&chart, &adjacent),
        ..other
    };
    let query = |indices, sibling: &Binding<'_>| {
        locate_patch(
            &assets,
            &provenance,
            &palette,
            Level::Lod2,
            &original,
            std::slice::from_ref(sibling),
            &chart.from_indices(indices).unwrap(),
        )
    };
    let hit = query([2., 4.], &neighbour).unwrap();
    assert_eq!(hit.source_triangle, 339);
    assert_eq!(hit.weights, [0.5, 0.25, 0.25]);
    assert_eq!(hit.address, chart.from_indices([2., 4.]).unwrap());
    let face = PosedFace::bind(&assets, &provenance, &original, Level::Lod2, &palette).unwrap();
    let [a, b, c] = face.positions();
    assert_eq!(hit.position, std::array::from_fn(|i| (2. * a[i] + b[i] + c[i]) / 4.));
    assert_eq!(query([2., 4.], &other), Err(PatchQueryError::Overlap));
    assert_eq!(query([3., 6.], &neighbour), Err(PatchQueryError::Overlap));
    assert_eq!(query([4., 8.], &neighbour), Err(PatchQueryError::WrongSource));
    assert_eq!(query([0., 0.], &neighbour), Err(PatchQueryError::Outside));
    assert_eq!(query([2., 4.], &original), Err(PatchQueryError::Overlap));
    let thirds = [[1., 2.], [4., 2.], [1., 10.]].map(|p| chart.from_indices(p).unwrap());
    let unsupported = Binding {
        reference: Reference::Patch(&chart, &thirds),
        ..other
    };
    assert_eq!(query([2., 4.], &unsupported), Err(PatchQueryError::Unproven));

    // A lost face still competes for the material point. Losing the
    // original must never redirect the query to a neighbour.
    let mut lost = provenance.clone();
    let check = |map: &reachin_geometry::AssetProvenance, sibling: &Binding<'_>| {
        locate_patch(
            &assets,
            map,
            &palette,
            Level::Lod2,
            &original,
            std::slice::from_ref(sibling),
            &chart.from_indices([2., 4.]).unwrap(),
        )
    };
    lost.lod2.as_mut().unwrap().face_retentions[other.source_triangle as usize] =
        reachin_geometry::FaceRetention::LostReplaced;
    assert_eq!(check(&lost, &other), Err(PatchQueryError::Overlap));
    lost.lod2.as_mut().unwrap().face_retentions[339] =
        reachin_geometry::FaceRetention::LostCollapsed;
    assert_eq!(
        check(&lost, &neighbour),
        Err(PatchQueryError::Binding(Failure::Collapsed))
    );
    let mut stale = neighbour;
    stale.vertices.swap(0, 1);
    assert_eq!(
        query([2., 4.], &stale),
        Err(PatchQueryError::Binding(Failure::InvalidProvenance))
    );
}
