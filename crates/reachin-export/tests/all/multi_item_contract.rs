use std::sync::Arc;

use glam::{DMat4, DVec3, DVec4};
use reachin_body::{BodyProfile, ImportedBodyMesh};
use reachin_core::{
    BodyInputOrientation, BodyInputUnits, CutType, ExportFitBasis, ExternalBodyInput, Recipe,
};
use reachin_export::StaticBody;
use reachin_export::multi_item::{
    CoordinateAxisUp, CoordinateHandedness, ItemSide, KnitCoordinateSpec, MULTI_ITEM_CONTRACT_VERSION,
    MultiItemBundle, MultiItemEditV1, MultiItemErrorKind, MultiItemLayeringMode, MultiItemRequestV1,
    MultiItemSpecV1, RequiredTextureKind, SpaceTransformContract,
};
use serde_json::Value;

const BLACK_RECIPE: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const EXPECTED_JSON: &str = include_str!("../../../../validation/asset-v1/expected.json");

fn thigh_high_recipe(color: [f32; 3]) -> Recipe {
    let mut r = Recipe::from_json(BLACK_RECIPE).unwrap();
    r.silhouette.cut_type = CutType::OverKnee;
    r.silhouette.s_end = 0.62;
    r.export.fit_basis = ExportFitBasis::TargetNeutral;
    r.textile.base_color = color;
    r.textile.top_color = Some(color);
    r
}

fn spec(id: &str, design: &str, side: ItemSide, recipe: Recipe) -> MultiItemSpecV1 {
    MultiItemSpecV1 {
        item_id: id.into(),
        design_id: design.into(),
        side,
        visible: true,
        recipe,
        required_textures: vec![RequiredTextureKind::BaseColor, RequiredTextureKind::Normal],
        knit_coordinates: Some(KnitCoordinateSpec {
            chart_id: "chart_v1".into(),
            periodic_u: true,
            seam_phase: 0.0,
        }),
    }
}

#[test]
fn bilateral_asset_v1_fixture_matches_expected_digest() {
    let expected: Value = serde_json::from_str(EXPECTED_JSON).unwrap();
    let recipe = Recipe::from_json(BLACK_RECIPE).unwrap();
    let req = MultiItemRequestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        layering_mode: MultiItemLayeringMode::DisjointOrSingle,
        space_transform: SpaceTransformContract::canonical_identity(),
        items: vec![spec("black_both", "sheer_20d_black", ItemSide::Both, recipe)],
        inner_to_outer: vec!["black_both".into()],
    };
    let bundle = MultiItemBundle::generate(req, StaticBody::Bundled).unwrap();
    let entry = &bundle.manifest.items[0];
    assert_eq!(entry.meshes[0].index_crc32, expected["index_crc32"].as_str().unwrap());
    assert_eq!(entry.meshes[0].vertex_count, expected["vertex_count"].as_u64().unwrap() as usize);
    assert_eq!(entry.meshes[0].triangle_count, expected["triangles"].as_u64().unwrap() as usize);
}

#[test]
fn left_black_right_white_same_design_and_transactional_edits() {
    let black = thigh_high_recipe([0.04, 0.04, 0.045]);
    let white = thigh_high_recipe([0.92, 0.92, 0.94]);
    let req = MultiItemRequestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        layering_mode: MultiItemLayeringMode::DisjointOrSingle,
        space_transform: SpaceTransformContract::canonical_identity(),
        items: vec![
            spec("left_item", "design_a", ItemSide::Left, black.clone()),
            spec("right_item", "design_a", ItemSide::Right, white.clone()),
        ],
        inner_to_outer: vec!["left_item".into(), "right_item".into()],
    };
    let bundle = MultiItemBundle::generate(req, StaticBody::Bundled).unwrap();
    assert_eq!(bundle.manifest.items.len(), 2);
    assert_ne!(
        bundle.manifest.items[0].item_digest_sha256,
        bundle.manifest.items[1].item_digest_sha256
    );
    let orig_left_digest = bundle.manifest.items[0].item_digest_sha256.clone();
    let orig_left_ptr = Arc::as_ptr(&bundle.items["left_item"].assets);

    // Reorder keeps untouched digests and independent Arc pointers.
    let reordered = bundle
        .apply_edit(
            &MultiItemEditV1::Reorder {
                inner_to_outer: vec!["right_item".into(), "left_item".into()],
            },
            StaticBody::Bundled,
        )
        .unwrap();
    assert_eq!(reordered.manifest.items[1].item_digest_sha256, orig_left_digest);
    assert_eq!(Arc::as_ptr(&reordered.items["left_item"].assets), orig_left_ptr);

    // Hide right item does not mutate left item.
    let hidden = reordered
        .apply_edit(
            &MultiItemEditV1::SetVisible {
                item_id: "right_item".into(),
                visible: false,
            },
            StaticBody::Bundled,
        )
        .unwrap();
    assert!(!hidden.manifest.items[0].visible);
    assert!(hidden.manifest.items[1].visible);
    assert_eq!(hidden.manifest.items[1].item_digest_sha256, orig_left_digest);

    // Remove right item leaves left item intact.
    let removed = hidden
        .apply_edit(
            &MultiItemEditV1::Remove {
                item_id: "right_item".into(),
            },
            StaticBody::Bundled,
        )
        .unwrap();
    assert_eq!(removed.manifest.items.len(), 1);
    assert_eq!(removed.manifest.items[0].item_digest_sha256, orig_left_digest);

    // Failed edit leaves original bundle untouched.
    let err = removed
        .apply_edit(
            &MultiItemEditV1::Duplicate {
                source_item_id: "missing".into(),
                new_item_id: "dup".into(),
                side: None,
            },
            StaticBody::Bundled,
        )
        .err()
        .unwrap();
    assert_eq!(err.kind, MultiItemErrorKind::InvalidItemId);
    assert_eq!(removed.manifest.items.len(), 1);
}

#[test]
fn fail_closed_negative_controls() {
    let mut pantyhose = Recipe::from_json(BLACK_RECIPE).unwrap();
    pantyhose.silhouette.cut_type = CutType::Pantyhose;
    let th = thigh_high_recipe([0.1, 0.1, 0.1]);

    // Unknown version
    let bad_ver = MultiItemRequestV1 {
        contract_version: 99,
        layering_mode: MultiItemLayeringMode::DisjointOrSingle,
        space_transform: SpaceTransformContract::canonical_identity(),
        items: vec![spec("a", "d", ItemSide::Both, pantyhose.clone())],
        inner_to_outer: vec!["a".into()],
    };
    assert_eq!(
        MultiItemBundle::generate(bad_ver, StaticBody::Bundled).err().unwrap().kind,
        MultiItemErrorKind::UnsupportedVersion
    );

    // Shared crotch ambiguity (single-leg side on Pantyhose)
    let bad_crotch = MultiItemRequestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        layering_mode: MultiItemLayeringMode::DisjointOrSingle,
        space_transform: SpaceTransformContract::canonical_identity(),
        items: vec![spec("a", "d", ItemSide::Left, pantyhose.clone())],
        inner_to_outer: vec!["a".into()],
    };
    assert_eq!(
        MultiItemBundle::generate(bad_crotch, StaticBody::Bundled).err().unwrap().kind,
        MultiItemErrorKind::SharedCrotchAmbiguity
    );

    // Invalid transform handedness
    let mut bad_tx = SpaceTransformContract::canonical_identity();
    bad_tx.host_handedness = CoordinateHandedness::LeftHanded;
    bad_tx.host_up = CoordinateAxisUp::ZUp;
    bad_tx.host_from_canonical = DMat4::IDENTITY.to_cols_array();
    let bad_tx_req = MultiItemRequestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        layering_mode: MultiItemLayeringMode::DisjointOrSingle,
        space_transform: bad_tx,
        items: vec![spec("a", "d", ItemSide::Both, pantyhose.clone())],
        inner_to_outer: vec!["a".into()],
    };
    assert_eq!(
        MultiItemBundle::generate(bad_tx_req, StaticBody::Bundled).err().unwrap().kind,
        MultiItemErrorKind::InvalidTransform
    );

    // Missing required texture (optics_v1 requested while disabled)
    let mut no_optics = th.clone();
    no_optics.export.optics_v1 = false;
    let mut s = spec("a", "d", ItemSide::Left, no_optics);
    s.required_textures.push(RequiredTextureKind::OpticsV1);
    let bad_tex = MultiItemRequestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        layering_mode: MultiItemLayeringMode::DisjointOrSingle,
        space_transform: SpaceTransformContract::canonical_identity(),
        items: vec![s],
        inner_to_outer: vec!["a".into()],
    };
    assert_eq!(
        MultiItemBundle::generate(bad_tex, StaticBody::Bundled).err().unwrap().kind,
        MultiItemErrorKind::MissingRequiredTexture
    );

    // Same-side overlap without explicit IndependentUnresolved acknowledgment fails closed.
    let overlap = MultiItemRequestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        layering_mode: MultiItemLayeringMode::DisjointOrSingle,
        space_transform: SpaceTransformContract::canonical_identity(),
        items: vec![
            spec("a", "d", ItemSide::Left, th.clone()),
            spec("b", "d", ItemSide::Left, th.clone()),
        ],
        inner_to_outer: vec!["a".into(), "b".into()],
    };
    assert_eq!(
        MultiItemBundle::generate(overlap, StaticBody::Bundled).err().unwrap().kind,
        MultiItemErrorKind::LayeredCollisionUnsolved
    );
}

#[test]
fn coordinate_declarations_require_affine_unit_scale_positive_up_and_handedness() {
    let source_to_canonical = DMat4::from_cols(
        DVec4::X * 0.01,
        -DVec4::Z * 0.01,
        DVec4::Y * 0.01,
        DVec4::new(0.2, -0.1, 0.4, 1.0),
    );
    let canonical_to_host = DMat4::from_cols(
        DVec4::X * 100.0,
        DVec4::Z * 100.0,
        DVec4::Y * 100.0,
        DVec4::new(12.0, 34.0, -56.0, 1.0),
    );
    let valid = SpaceTransformContract {
        source_units: BodyInputUnits::Cm,
        source_up: CoordinateAxisUp::ZUp,
        source_handedness: CoordinateHandedness::RightHanded,
        canonical_from_source: source_to_canonical.to_cols_array(),
        host_units: BodyInputUnits::Cm,
        host_up: CoordinateAxisUp::ZUp,
        host_handedness: CoordinateHandedness::LeftHanded,
        host_from_canonical: canonical_to_host.to_cols_array(),
    };
    valid.validate().unwrap();
    let source_metres = source_to_canonical.transform_point3(DVec3::new(5.0, 10.0, 25.0));
    assert!(source_metres.abs_diff_eq(DVec3::new(0.25, 0.15, 0.30), 1e-12));
    assert!(
        canonical_to_host
            .transform_point3(source_metres)
            .abs_diff_eq(DVec3::new(37.0, 64.0, -41.0), 1e-12)
    );

    let mut wrong_unit = valid;
    wrong_unit.host_units = BodyInputUnits::M;
    let mut wrong_up = valid;
    wrong_up.source_up = CoordinateAxisUp::YUp;
    let mut projective = valid;
    projective.canonical_from_source[3] = 1e-7;
    let mut negative_up = valid;
    for value in &mut negative_up.host_from_canonical[4..12] {
        *value *= -1.0;
    }
    let mut shear = valid;
    shear.host_from_canonical[4] = 17.0;
    let mut scale = valid;
    scale.host_from_canonical[0] = 120.0;
    let mut mislabeled_identity = valid;
    mislabeled_identity.host_handedness = CoordinateHandedness::RightHanded;
    mislabeled_identity.host_from_canonical = DMat4::IDENTITY.to_cols_array();
    for bad in [
        wrong_unit,
        wrong_up,
        projective,
        negative_up,
        shear,
        scale,
        mislabeled_identity,
    ] {
        assert_eq!(
            bad.validate().unwrap_err().kind,
            MultiItemErrorKind::InvalidTransform
        );
    }
}

fn authored_mesh() -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for line in include_str!("../../../reachin-body/assets/mannequins/cc0_female_lower.obj").lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("v") => {
                let p: Vec<f32> = parts.map(|x| x.parse().unwrap()).collect();
                positions.push(p.try_into().unwrap());
            }
            Some("f") => {
                let face: Vec<u32> = parts
                    .map(|x| x.split('/').next().unwrap().parse::<u32>().unwrap() - 1)
                    .collect();
                for pair in face[1..].windows(2) {
                    indices.extend([face[0], pair[0], pair[1]]);
                }
            }
            _ => {}
        }
    }
    (positions, indices)
}

#[test]
fn explicit_mesh_alignment_and_edit_binding_are_verified_before_reuse() {
    let (positions, indices) = authored_mesh();
    let mut recipe = thigh_high_recipe([0.04, 0.04, 0.045]);
    let body_input = ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: BodyInputUnits::M,
    };
    recipe.body_input = Some(body_input);
    let profile = ImportedBodyMesh::from_positions_with_input(
        positions
            .iter()
            .copied()
            .map(glam::Vec3::from_array)
            .collect(),
        indices.clone(),
        Some(body_input),
    )
    .unwrap();
    let mut space_transform = SpaceTransformContract::canonical_identity();
    space_transform.canonical_from_source = profile
        .source_alignment()
        .unwrap()
        .normalization
        .canonical_from_positions()
        .to_cols_array();
    let mut req = MultiItemRequestV1 {
        contract_version: MULTI_ITEM_CONTRACT_VERSION,
        layering_mode: MultiItemLayeringMode::IndependentUnresolved,
        space_transform,
        items: vec![spec("a", "d", ItemSide::Both, recipe.clone())],
        inner_to_outer: vec!["a".into()],
    };
    let original_body = StaticBody::Mesh {
        positions: &positions,
        indices: &indices,
    };
    let bundle = MultiItemBundle::generate(req.clone(), original_body).unwrap();
    let before = bundle.manifest_json_pretty().unwrap();
    let second_positions = positions.clone();
    let second_indices = indices.clone();
    let next = bundle
        .apply_edit(
            &MultiItemEditV1::Add {
                item: spec("b", "d", ItemSide::Both, recipe.clone()),
            },
            StaticBody::Mesh {
                positions: &second_positions,
                indices: &second_indices,
            },
        )
        .unwrap();
    assert_eq!(next.items.len(), 2);
    assert!(Arc::ptr_eq(
        &bundle.items["a"].assets,
        &next.items["a"].assets
    ));
    assert_eq!(
        bundle.items["a"].entry.item_digest_sha256,
        next.items["b"].entry.item_digest_sha256
    );
    assert_ne!(
        next.items["a"].entry.ownership_namespace,
        next.items["b"].entry.ownership_namespace
    );

    let edit = MultiItemEditV1::Add {
        item: spec("b", "d", ItemSide::Both, recipe),
    };
    let mut changed_positions = second_positions;
    changed_positions[0][0] += 0.001;
    let mut changed_indices = second_indices;
    changed_indices.swap(0, 1);
    for body in [
        StaticBody::Bundled,
        StaticBody::Mesh {
            positions: &changed_positions,
            indices: &indices,
        },
        StaticBody::Mesh {
            positions: &positions,
            indices: &changed_indices,
        },
    ] {
        let err = bundle.apply_edit(&edit, body).err().unwrap();
        assert_eq!(err.kind, MultiItemErrorKind::InvalidBodyBinding);
        assert_eq!(bundle.manifest_json_pretty().unwrap(), before);
    }

    // This is a valid affine coordinate declaration in isolation, but not
    // the transform actually applied by the external body's import route.
    req.space_transform.canonical_from_source[12] += 0.02;
    req.space_transform.validate().unwrap();
    let err = MultiItemBundle::generate(
        req,
        StaticBody::Mesh {
            positions: &positions,
            indices: &indices,
        },
    )
    .err()
    .unwrap();
    assert_eq!(err.kind, MultiItemErrorKind::InvalidTransform);
}

#[test]
fn positional_nested_wire_objects_do_not_bypass_the_schema() {
    use reachin_export::multi_item::{parse_strict_edit_json, parse_strict_request_json};

    let item = serde_json::to_value(spec(
        "a",
        "d",
        ItemSide::Both,
        Recipe::from_json(BLACK_RECIPE).unwrap(),
    ))
    .unwrap();
    let req = serde_json::json!({
        "contract_version": 1,
        "space_transform": SpaceTransformContract::canonical_identity(),
        "items": [item],
        "inner_to_outer": ["a"],
    });
    parse_strict_request_json(&req.to_string()).unwrap();
    let mut bad = req.clone();
    let mut tx = bad["space_transform"].clone();
    let tx_array = [
        "source_units",
        "source_up",
        "source_handedness",
        "canonical_from_source",
        "host_units",
        "host_up",
        "host_handedness",
        "host_from_canonical",
    ]
    .map(|key| tx[key].take());
    bad["space_transform"] = serde_json::json!(tx_array);
    assert_eq!(
        parse_strict_request_json(&bad.to_string())
            .unwrap_err()
            .kind,
        MultiItemErrorKind::InvalidRequest
    );
    let mut bad = req.clone();
    bad["items"][0]["knit_coordinates"] = serde_json::json!(["chart_v1", true, 0.0]);
    assert!(parse_strict_request_json(&bad.to_string()).is_err());
    let edit = serde_json::json!({"op": "add", "item": bad["items"][0]});
    assert!(parse_strict_edit_json(&edit.to_string()).is_err());
}
