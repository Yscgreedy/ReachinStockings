use glam::{DQuat, DVec3, Vec3};
use reachin_body::{
    BodyProfile, ImportedBodyMesh,
    semantic::{
        BodySemanticInput, BodySemanticV1, Correction, CorrectionChange, FootDiagnosticStatus,
        FootSupport, FootWitnessKind, GeometryEvidence, Handedness, LegacyLandmarkEvidence,
        Marker, MarkerId, NeutralAsset, NeutralFrame, PoseDeclaration, Region, SemanticSide,
        SideSupport, UnknownReason, Witness,
    },
};
use reachin_core::{BodyInputOrientation, BodyInputUnits, BuiltinMannequin, ExternalBodyInput};
use serde_json::{Value, json};

const CC0: [&str; 3] = [
    include_str!("../../assets/mannequins/cc0_female_lower.obj"),
    include_str!("../../assets/mannequins/cc0_female_generic_lower.obj"),
    include_str!("../../assets/mannequins/cc0_female_athletic_lower.obj"),
];
const FIXTURES: &str = include_str!("../../../../validation/body-semantic-v1/cc0_witnesses.json");

fn neutral_frame() -> NeutralFrame {
    NeutralFrame {
        units: BodyInputUnits::M,
        handedness: Handedness::RightHanded,
        origin: [0., 0., 0.],
        toward_left: [1., 0., 0.],
        up: [0., 1., 0.],
        forward: [0., 0., 1.],
    }
}

fn id(side: SemanticSide, region: Region) -> MarkerId {
    MarkerId { side, region }
}

fn mark(input: &mut BodySemanticInput, marker: MarkerId) -> &mut Witness {
    &mut input.markers.iter_mut().find(|m| m.id == marker).unwrap().witness
}

fn authored(position: [f64; 3]) -> Witness {
    Witness::Authored {
        source_position: position,
        record_id: "explicit-fixture".into(),
    }
}

fn asymmetric() -> BodySemanticInput {
    let left = [
        [0.18, 1.03, 0.05], [0.025, 0.71, 0.02], [0.19, 0.87, 0.06],
        [0.14, 0.53, 0.08], [0.16, 0.11, 0.02], [0.16, 0.022, -0.045],
        [0.20, 0.027, 0.12], [0.22, 0.019, 0.21],
    ];
    let right = [
        [-0.20, 1.0, 0.02], [-0.024, 0.70, 0.03], [-0.21, 0.85, 0.04],
        [-0.18, 0.50, 0.05], [-0.19, 0.12, -0.01], [-0.18, 0.023, -0.05],
        [-0.24, 0.028, 0.14], [-0.27, 0.018, 0.23],
    ];
    BodySemanticInput {
        version: 1,
        source: NeutralAsset {
            mesh_id: "asymmetric-synthetic".into(),
            mesh_revision: 1,
            neutral_pose_id: "neutral-fixture".into(),
            neutral_pose_revision: 1,
        },
        semantic_revision: 1,
        pose: PoseDeclaration::NeutralBind,
        frame: neutral_frame(),
        sides: SemanticSide::ALL.map(|side| SideSupport {
            side,
            foot: FootSupport::Authored { record_id: "fixture-host".into() },
        }),
        markers: std::array::from_fn(|i| {
            let side = SemanticSide::ALL[i / 8];
            Marker {
                id: id(side, Region::ALL[i % 8]),
                witness: authored(if i < 8 { left[i] } else { right[i - 8] }),
            }
        }),
    }
}

fn close(a: [f64; 3], b: [f64; 3]) {
    assert!((DVec3::from_array(a) - DVec3::from_array(b)).abs().max_element() <= 1e-5);
}

fn reexpress(input: &BodySemanticInput, frame: NeutralFrame) -> BodySemanticV1 {
    let mut converted = input.clone();
    converted.frame = frame;
    for marker in &mut converted.markers {
        let Witness::Authored { source_position, .. } = &mut marker.witness else {
            panic!("fixture must use explicit markers")
        };
        *source_position = frame.from_canonical_m(
            input.frame.to_canonical_m(*source_position).unwrap()
        ).unwrap();
    }
    BodySemanticV1::try_from(converted).unwrap()
}

fn transformed_frames() -> [NeutralFrame; 4] {
    let q = DQuat::from_rotation_z(0.64) * DQuat::from_rotation_y(-0.37);
    [
        neutral_frame(),
        NeutralFrame { units: BodyInputUnits::Cm, origin: [12., -23., 35.],
            ..neutral_frame() },
        // Right-handed Z-up, toward anatomical left still +X and forward -Y.
        NeutralFrame { units: BodyInputUnits::Cm, origin: [9., 2., -18.],
            up: [0., 0., 1.], forward: [0., -1., 0.], ..neutral_frame() },
        NeutralFrame { units: BodyInputUnits::M, origin: [-2., 0.4, 1.7],
            toward_left: (q * DVec3::X).to_array(), up: (q * DVec3::Y).to_array(),
            forward: (q * DVec3::Z).to_array(), ..neutral_frame() },
    ]
}

fn assert_roundtrips(reference: &BodySemanticV1) {
    for frame in transformed_frames() {
        let transformed = reexpress(reference.input(), frame);
        for m in &reference.input().markers {
            close(reference.position_m(m.id).unwrap(), transformed.position_m(m.id).unwrap());
        }
        let saved = transformed.to_json_pretty().unwrap();
        let reopened = BodySemanticV1::from_json(&saved).unwrap();
        assert_eq!(reopened.input().source, transformed.input().source);
        assert_eq!(reopened.readiness(), transformed.readiness());
        for m in &transformed.input().markers {
            close(transformed.position_m(m.id).unwrap(), reopened.position_m(m.id).unwrap());
        }
    }
}

fn raw_mesh(obj: &str) -> (Vec<[f64; 3]>, Vec<u32>) {
    let mut positions = vec![];
    let mut triangles = vec![];
    for line in obj.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => positions.push(std::array::from_fn(|_| {
                fields.next().unwrap().parse().unwrap()
            })),
            Some("f") => {
                let face: Vec<u32> = fields.map(|f|
                    f.split('/').next().unwrap().parse::<u32>().unwrap() - 1
                ).collect();
                for i in 1..face.len() - 1 {
                    triangles.extend([face[0], face[i], face[i + 1]]);
                }
            }
            _ => {}
        }
    }
    (positions, triangles)
}

#[test]
fn authored_cc0_fixtures_preserve_source_points_under_transform_and_reindex() {
    let inputs: Vec<Value> = serde_json::from_str(FIXTURES).unwrap();
    for ((fixture, mesh), mannequin) in inputs.into_iter().zip(CC0).zip(BuiltinMannequin::ALL) {
        let doc: BodySemanticV1 = serde_json::from_value(fixture["semantic"].clone()).unwrap();
        assert_eq!(doc.input().source.mesh_id, mannequin.id());
        let (mut raw, mut triangles) = raw_mesh(mesh);
        assert!(doc.readiness().supplied_witnesses_complete);
        for m in &doc.input().markers {
            let point = doc.position_m(m.id).unwrap();
            assert!(raw.iter().any(|p|
                (DVec3::from_array(*p) - DVec3::from_array(point)).abs().max_element() <= 1e-9
            ), "fixture point must be an actual CC0 vertex");
        }

        let explicit = ExternalBodyInput {
            orientation: BodyInputOrientation::YUpPositiveZ,
            units: BodyInputUnits::M,
        };
        let body = ImportedBodyMesh::from_obj_with_input(mesh, Some(explicit)).unwrap();
        let before = NeutralFrame::from_explicit_alignment(body.source_alignment().unwrap()).unwrap();
        let scalar = LegacyLandmarkEvidence::try_from(body.landmarks()).unwrap();
        assert!(scalar.waist_y > scalar.sole_y);
        let count = raw.len() as u32;
        raw.reverse();
        triangles.iter_mut().for_each(|index| *index = count - 1 - *index);
        let reordered = ImportedBodyMesh::from_positions_with_input(
            raw.iter().map(|p| DVec3::from_array(*p).as_vec3()).collect(),
            triangles,
            Some(explicit),
        ).unwrap();
        let after = NeutralFrame::from_explicit_alignment(reordered.source_alignment().unwrap()).unwrap();
        assert_eq!(before, after);
        assert_eq!(reordered.vertex_count(), body.vertex_count());
        assert_eq!(reordered.triangle_count(), body.triangle_count());
        for m in &doc.input().markers {
            let point = doc.position_m(m.id).unwrap();
            assert!(raw.iter().any(|p|
                (DVec3::from_array(*p) - DVec3::from_array(point)).abs().max_element() <= 1e-9
            ));
            close(before.to_canonical_m(point).unwrap(), after.to_canonical_m(point).unwrap());
        }
        let z_up = ExternalBodyInput {
            orientation: BodyInputOrientation::ZUpNegativeY,
            units: BodyInputUnits::Cm,
        };
        let (original, indices) = raw_mesh(mesh);
        let translated = ImportedBodyMesh::from_positions_with_input(
            original.iter().map(|p| Vec3::new(
                (100. * p[0]) as f32, (-100. * p[2]) as f32, (100. * p[1]) as f32,
            )).collect(),
            indices,
            Some(z_up),
        ).unwrap();
        let z_frame = NeutralFrame::from_explicit_alignment(
            translated.source_alignment().unwrap()
        ).unwrap();
        for m in &doc.input().markers {
            let [x,y,z] = doc.position_m(m.id).unwrap();
            close(before.to_canonical_m([x,y,z]).unwrap(),
                  z_frame.to_canonical_m([100.*x,-100.*z,100.*y]).unwrap());
        }
        assert_roundtrips(&doc);
    }
}

#[test]
fn explicit_neutral_frame_roundtrip_and_invariant_region_ids() {
    let input = asymmetric();
    let a = BodySemanticV1::try_from(input.clone()).unwrap();
    assert_roundtrips(&a);
    let mut reordered = input;
    reordered.markers.reverse();
    reordered.sides.reverse();
    assert_eq!(a, BodySemanticV1::try_from(reordered).unwrap());
}

#[test]
fn invalid_transform_side_and_ambiguous_markers_rejected() {
    let valid = asymmetric();
    let left_toe = id(SemanticSide::Left, Region::ToeRegion);
    for frame in [
        NeutralFrame { handedness: Handedness::LeftHanded, ..neutral_frame() },
        NeutralFrame { forward: [0., 0., -1.], ..neutral_frame() },
        NeutralFrame { up: [0., 2., 0.], ..neutral_frame() },
        NeutralFrame { forward: [0.5, 0., 1.], ..neutral_frame() },
        NeutralFrame { up: [0., f64::NAN, 0.], ..neutral_frame() },
        NeutralFrame { origin: [f64::INFINITY, 0., 0.], ..neutral_frame() },
    ] {
        let mut bad = valid.clone();
        bad.frame = frame;
        assert!(BodySemanticV1::try_from(bad).is_err());
    }
    for position in [
        [-0.18, 0.02, 0.22], [0., 0.02, 0.22], [0.18, 0.02, -0.10],
        [0.18, 0.02, f64::NAN], [0.18, 0.02, 200.],
    ] {
        let mut bad = valid.clone();
        *mark(&mut bad, left_toe) = authored(position);
        assert!(BodySemanticV1::try_from(bad).is_err());
    }
    let mut bad = valid.clone();
    bad.markers[1].id = bad.markers[0].id;
    assert!(BodySemanticV1::try_from(bad).is_err());
    let mut bad = valid.clone();
    bad.sides[1].side = SemanticSide::Left;
    assert!(BodySemanticV1::try_from(bad).is_err());
}

#[test]
fn unknown_or_partial_geometry_never_becomes_anatomy() {
    let mut partial = asymmetric();
    partial.sides[0].foot = FootSupport::FootFrameV1 {
        diagnostic_id: "foot-frame-117-left".into(),
        status: FootDiagnosticStatus::Partial,
    };
    let heel = id(SemanticSide::Left, Region::Heel);
    *mark(&mut partial, heel) = Witness::GeometryInferred {
        source_position: [0.16, 0.02, -0.04],
        evidence: GeometryEvidence::FootFrameV1 {
            diagnostic_id: "foot-frame-117-left".into(),
            observation: FootWitnessKind::HeelBandCenter,
        },
    };
    let toe = id(SemanticSide::Left, Region::ToeRegion);
    *mark(&mut partial, toe) = Witness::Unknown { reason: UnknownReason::Missing };
    let doc = BodySemanticV1::try_from(partial.clone()).unwrap();
    assert!(doc.position_m(heel).is_some());
    assert_eq!(doc.position_m(toe), None);
    assert_eq!(doc.readiness().unknown_markers, [toe]);
    assert_eq!(doc.readiness().unsupported_feet, [SemanticSide::Left]);
    assert!(!doc.readiness().supplied_witnesses_complete);

    let mut unsupported = partial.clone();
    unsupported.sides[0].foot = FootSupport::FootFrameV1 {
        diagnostic_id: "foot-frame-117-left".into(),
        status: FootDiagnosticStatus::Unsupported,
    };
    // A matching ID is insufficient when that receipt has no supported evidence.
    assert!(BodySemanticV1::try_from(unsupported.clone()).is_err());
    *mark(&mut unsupported, heel) = authored([0.16, 0.02, -0.04]);
    let authored_fallback = BodySemanticV1::try_from(unsupported.clone()).unwrap();
    assert!(authored_fallback.position_m(heel).is_some());
    assert_eq!(authored_fallback.readiness().unsupported_feet, [SemanticSide::Left]);
    assert!(!authored_fallback.readiness().supplied_witnesses_complete);
    *mark(&mut unsupported, heel) = Witness::Unknown {
        reason: UnknownReason::InsufficientEvidence,
    };
    let unknown_fallback = BodySemanticV1::try_from(unsupported).unwrap();
    assert_eq!(unknown_fallback.position_m(heel), None);

    *mark(&mut partial, toe) = doc.input().markers.iter().find(|m| m.id == heel).unwrap().witness.clone();
    assert!(BodySemanticV1::try_from(partial).is_err());
}

#[test]
fn no_labels_or_feet_fabricated_from_legacy_cylinder() {
    let n = 16usize;
    let mut vertices = vec![];
    for y in [0.0, 0.5, 1.0] {
        for i in 0..n {
            let a = i as f32 * std::f32::consts::TAU / n as f32;
            vertices.push(Vec3::new(0.1 * a.cos(), y, 0.1 * a.sin()));
        }
    }
    let mut triangles = vec![];
    for ring in 0..2 {
        for i in 0..n {
            let a = (ring * n + i) as u32;
            let b = (ring * n + (i + 1) % n) as u32;
            triangles.extend([a, b, a + n as u32, b, b + n as u32, a + n as u32]);
        }
    }
    let raw: Vec<_> = vertices.iter().map(|p| p.as_dvec3().to_array()).collect();
    let body = ImportedBodyMesh::from_positions_and_indices(vertices, triangles.clone()).unwrap();
    assert!(LegacyLandmarkEvidence::try_from(body.landmarks()).is_ok());
    assert!(NeutralFrame::from_explicit_alignment(body.source_alignment().unwrap()).is_err());
    let mut input = asymmetric();
    input.source.mesh_id = "unclassified-cylinder".into();
    input.sides.iter_mut().for_each(|s| {
        s.foot = FootSupport::Unknown { reason: UnknownReason::UnsupportedShape };
    });
    input.markers.iter_mut().for_each(|m| {
        m.witness = Witness::Unknown { reason: UnknownReason::NotAnnotated };
    });
    let doc = BodySemanticV1::try_from(input).unwrap();
    let refusal = reachin_body::metahuman::SemanticBody::from_positions(
        &raw, triangles, &doc.input().source, &doc, &[],
    ).unwrap_err();
    assert!(refusal.contains("unsupported neutral annotations"));
    assert_eq!(doc.readiness().unknown_markers.len(), 16);
    assert_eq!(doc.readiness().unsupported_feet, SemanticSide::ALL);
    assert!(!doc.readiness().supplied_witnesses_complete);
}

#[test]
fn corrections_replay_without_cross_side_mutation_or_stale_overwrite() {
    let seed = BodySemanticV1::try_from(asymmetric()).unwrap();
    let target = id(SemanticSide::Left, Region::Knee);
    let correction = Correction {
        version: 1,
        source: seed.input().source.clone(),
        from_revision: 1,
        to_revision: 2,
        record_id: "author-edit".into(),
        change: CorrectionChange::Marker {
            id: target,
            expected: authored(seed.position_m(target).unwrap()),
            replacement: authored([0.15, 0.54, 0.08]),
        },
    };
    let replay: Correction = serde_json::from_str(&serde_json::to_string(&correction).unwrap()).unwrap();
    let updated = seed.apply_correction(&replay).unwrap();
    assert_eq!(updated.input().semantic_revision, 2);
    close(updated.position_m(target).unwrap(), [0.15, 0.54, 0.08]);
    for m in &seed.input().markers {
        if m.id != target {
            assert_eq!(seed.position_m(m.id), updated.position_m(m.id));
        }
    }
    assert_eq!(seed.apply_correction(&correction).unwrap(), updated);
    assert!(updated.apply_correction(&correction).is_err());
    let reopened = BodySemanticV1::from_json(&updated.to_json_pretty().unwrap()).unwrap();
    close(reopened.position_m(target).unwrap(), updated.position_m(target).unwrap());
    let mut stale_value = correction.clone();
    let CorrectionChange::Marker { expected, .. } = &mut stale_value.change else { unreachable!() };
    *expected = authored([0.141, 0.53, 0.08]);
    assert!(seed.apply_correction(&stale_value).is_err());
    let mut invalid = correction.clone();
    let CorrectionChange::Marker { replacement, .. } = &mut invalid.change else { unreachable!() };
    *replacement = authored([-0.15, 0.54, 0.08]);
    assert!(seed.apply_correction(&invalid).is_err());
    assert_eq!(seed.input().semantic_revision, 1);
    let support_fix = Correction {
        version: 1,
        source: seed.input().source.clone(),
        from_revision: 1,
        to_revision: 2,
        record_id: "foot-ambiguous".into(),
        change: CorrectionChange::FootSupport {
            side: SemanticSide::Right,
            expected: FootSupport::Authored { record_id: "fixture-host".into() },
            replacement: FootSupport::Unknown { reason: UnknownReason::MergedOrAmbiguous },
        },
    };
    let changed = seed.apply_correction(&support_fix).unwrap();
    assert_eq!(changed.input().markers, seed.input().markers);
    assert_eq!(changed.readiness().unsupported_feet, [SemanticSide::Right]);
}

#[test]
fn strict_json_and_pose_version_identity() {
    let doc = BodySemanticV1::try_from(asymmetric()).unwrap();
    let wire = doc.to_json_pretty().unwrap();
    let source: Value = serde_json::from_str(&wire).unwrap();
    for (path, value) in [
        ("/version", json!(2)),
        ("/source/mesh_revision", json!(0)),
        ("/source/mesh_id", json!("bad id")),
        ("/semantic_revision", json!(0)),
        ("/frame", json!(["m","right_handed",[0,0,0],[1,0,0],[0,1,0],[0,0,1]])),
        ("/markers/0/id", json!(["left","waist"])),
        ("/markers/0/witness/source_position", json!([true,1.03,0.05])),
        ("/markers/0/witness/source_position", json!([null,1.03,0.05])),
    ] {
        let mut bad = source.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(serde_json::from_value::<BodySemanticV1>(bad).is_err(), "{path}");
    }
    let dup = wire.replacen("\"version\": 1", "\"version\": 1, \"vers\\u0069on\": 1", 1);
    assert_ne!(wire, dup);
    assert!(BodySemanticV1::from_json(&dup).is_err());
    let mut extra = source.clone();
    extra["source"]["fake_joint"] = json!(1);
    assert!(serde_json::from_value::<BodySemanticV1>(extra).is_err());
    let mut posed = source;
    posed["pose"] = json!("posed");
    let parsed: BodySemanticV1 = serde_json::from_value(posed).unwrap();
    assert!(!parsed.readiness().neutral_declared);
    assert!(!parsed.readiness().supplied_witnesses_complete);
}

#[path = "semantic/import.rs"]
mod import;
