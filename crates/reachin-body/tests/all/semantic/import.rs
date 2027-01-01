use super::*;
use reachin_body::{BodySource, metahuman::SemanticBody};
use std::path::Path;

fn fixtures() -> Vec<(BodySource, BodySemanticV1)> {
    let json: Vec<Value> = serde_json::from_str(FIXTURES).unwrap();
    assert_eq!(json.len(), 3);
    json.into_iter()
        .map(|v| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets/mannequins")
                .join(v["file"].as_str().unwrap());
            (
                BodySource::ExternalConfigured(
                    path,
                    ExternalBodyInput {
                        orientation: BodyInputOrientation::YUpPositiveZ,
                        units: BodyInputUnits::M,
                    },
                ),
                serde_json::from_value(v["semantic"].clone()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn external_files_bind_replayed_author_edits_without_mutating_static_mesh() {
    for (source, doc) in fixtures() {
        let expected = &doc.input().source;
        let legacy = source.load().unwrap();
        let mut base = doc.input().clone();
        let mut log = vec![];
        for (i, side) in SemanticSide::ALL.into_iter().enumerate() {
            let id = id(
                side,
                if i == 0 {
                    Region::Knee
                } else {
                    Region::ToeRegion
                },
            );
            let unknown = Witness::Unknown {
                reason: UnknownReason::NotAnnotated,
            };
            let replacement = std::mem::replace(mark(&mut base, id), unknown.clone());
            log.push(Correction {
                version: 1,
                source: expected.clone(),
                from_revision: i as u32 + 1,
                to_revision: i as u32 + 2,
                record_id: format!("manual-{i}"),
                change: CorrectionChange::Marker {
                    id,
                    expected: unknown,
                    replacement,
                },
            });
        }
        let base = BodySemanticV1::try_from(base).unwrap();
        let saved = base.to_json_pretty().unwrap();
        let commands = serde_json::to_vec(&log).unwrap();
        let reopened = BodySemanticV1::from_json(&saved).unwrap();
        let replay: Vec<Correction> = serde_json::from_slice(&commands).unwrap();
        assert!(
            source
                .load_with_semantics(expected, &reopened, &replay[..1])
                .unwrap_err()
                .contains("ToeRegion")
        );
        assert!(
            source
                .load_with_semantics(expected, &reopened, &replay[1..])
                .unwrap_err()
                .contains("stale")
        );
        let bound = source
            .load_with_semantics(expected, &reopened, &replay)
            .unwrap();
        assert_eq!(bound.document().input().semantic_revision, 3);
        assert_eq!(bound.document().input().markers, doc.input().markers);
        assert_eq!(reopened.input().semantic_revision, 1);
        assert_eq!(
            legacy.preview_mesh_override(),
            bound.body().preview_mesh_override()
        );
        let repeat = source.load_with_semantics(expected, &doc, &[]).unwrap();
        for marker in &doc.input().markers {
            close(
                bound.position_m(marker.id),
                doc.position_m(marker.id).unwrap(),
            );
            assert_eq!(bound.position_m(marker.id), repeat.position_m(marker.id));
        }
    }
}

#[test]
fn asymmetric_body_and_cc0_reindex_and_transform_through_importer() {
    for ((_, doc), obj) in fixtures().into_iter().zip(CC0) {
        let (raw, triangles) = raw_mesh(obj);
        for asymmetric in [false, true] {
            // Stretch only the left leg. The shift of the bounding box is
            // independent of the author's sagittal plane.
            let warp = |[x, y, z]: [f64; 3]| {
                if asymmetric && x > 0. {
                    [x * 1.08, y * 1.03, z]
                } else {
                    [x, y, z]
                }
            };
            let points: Vec<_> = raw.iter().copied().map(warp).collect();
            let mut input = doc.input().clone();
            if asymmetric {
                input.source.mesh_id.push_str("-warped");
            }
            for marker in &mut input.markers {
                let Witness::Authored {
                    source_position, ..
                } = &mut marker.witness
                else {
                    panic!()
                };
                *source_position = warp(*source_position);
            }
            let reference = BodySemanticV1::try_from(input).unwrap();
            let expected = &reference.input().source;
            let shift = if asymmetric { 0.21927 * 0.04 } else { 0. };
            let original =
                SemanticBody::from_positions(&points, triangles.clone(), expected, &reference, &[])
                    .unwrap();
            for frame in transformed_frames() {
                let transformed = reexpress(reference.input(), frame);
                let rotated: Vec<_> = points
                    .iter()
                    .rev()
                    .map(|&p| frame.from_canonical_m(p).unwrap())
                    .collect();
                let remapped = triangles
                    .iter()
                    .map(|&i| points.len() as u32 - 1 - i)
                    .collect();
                let bound =
                    SemanticBody::from_positions(&rotated, remapped, expected, &transformed, &[])
                        .unwrap();
                for marker in &reference.input().markers {
                    let [x, y, z] = reference.position_m(marker.id).unwrap();
                    close(bound.position_m(marker.id), [x - shift, y, z]);
                    close(original.position_m(marker.id), bound.position_m(marker.id));
                }
            }
        }
    }
}

#[test]
fn reject_mismatched_source_frames_and_unreferenced_surface_points() {
    let cases = fixtures();
    let (source, doc) = &cases[0];
    let expected = &doc.input().source;
    let BodySource::ExternalConfigured(path, input) = source else {
        panic!()
    };
    assert!(
        BodySource::External(path.clone())
            .load_with_semantics(expected, doc, &[])
            .is_err()
    );
    for config in [
        ExternalBodyInput {
            units: BodyInputUnits::Cm,
            ..*input
        },
        ExternalBodyInput {
            orientation: BodyInputOrientation::YUpNegativeZ,
            ..*input
        },
    ] {
        assert!(
            BodySource::ExternalConfigured(path.clone(), config)
                .load_with_semantics(expected, doc, &[])
                .unwrap_err()
                .contains("axes or units")
        );
    }
    assert!(
        source
            .load_with_semantics(&cases[1].1.input().source, doc, &[])
            .unwrap_err()
            .contains("identity")
    );
    assert!(
        cases[1]
            .0
            .load_with_semantics(expected, doc, &[])
            .unwrap_err()
            .contains("surface vertex")
    );
    let (mut points, mut triangles) = raw_mesh(CC0[0]);
    let toe = doc
        .position_m(id(SemanticSide::Right, Region::ToeRegion))
        .unwrap();
    let vertex = points.iter().position(|&p| p == toe).unwrap() as u32;
    triangles = triangles
        .as_chunks::<3>().0.iter()
        .filter(|t| !t.contains(&vertex))
        .flatten()
        .copied()
        .collect();
    triangles.extend([vertex; 3]);
    assert!(
        SemanticBody::from_positions(&points, triangles.clone(), expected, doc, &[])
            .unwrap_err()
            .contains("ToeRegion")
    );
    points.push([0.32, 0., 0.]);
    assert!(
        SemanticBody::from_positions(&points, triangles, expected, doc, &[])
            .unwrap_err()
            .contains("side")
    );
}
