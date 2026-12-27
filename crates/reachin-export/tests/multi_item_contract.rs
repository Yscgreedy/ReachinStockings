use std::sync::Arc;

use glam::DMat4;
use reachin_core::{CutType, ExportFitBasis, Recipe};
use reachin_export::StaticBody;
use reachin_export::multi_item::{
    CoordinateAxisUp, CoordinateHandedness, ItemSide, KnitCoordinateSpec, MULTI_ITEM_CONTRACT_VERSION,
    MultiItemBundle, MultiItemEditV1, MultiItemErrorKind, MultiItemLayeringMode, MultiItemRequestV1,
    MultiItemSpecV1, RequiredTextureKind, SpaceTransformContract,
};
use serde_json::Value;

const BLACK_RECIPE: &str = include_str!("../../../validation/asset-v1/black.rsk.json");
const EXPECTED_JSON: &str = include_str!("../../../validation/asset-v1/expected.json");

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
