use reachin_core::{
    ACCESSORY_KITS, AccessoryAnchor, Recipe, SymmetryMode, find_accessory_kit, find_preset,
    product::{Craft, ProductDocument},
    wardrobe::{AttachmentId, Scope, Wardrobe},
};
use serde_json::{Value, json};

fn design(id: &str) -> ProductDocument {
    ProductDocument::from_recipe(id, find_preset(id).unwrap()).unwrap()
}
fn black() -> ProductDocument {
    design("sheer_20d_black")
}
fn white() -> ProductDocument {
    design("white_lace_bridal")
}

fn roundtrip(w: &Wardrobe) {
    let json = w.to_json_pretty().unwrap();
    let restored = Wardrobe::from_json(&json).unwrap();
    assert_eq!(restored, *w);
    assert_eq!(restored.to_json_pretty().unwrap(), json);
    assert!(Recipe::from_json(&json).is_err());
}

#[test]
fn old_recipe_is_opt_in_and_retains_its_asset_input() {
    let source = include_str!("../../../../validation/asset-v1/black.rsk.json");
    let w = Wardrobe::migrate_json("black", source).unwrap();
    let p = w.piece("black/piece").unwrap();
    assert_eq!(p.scope, Scope::Both);
    assert!(p.visible);
    assert_eq!(w.inner_to_outer().count(), 1);
    assert_eq!(
        w.context().clone().into_recipe().unwrap(),
        Recipe::from_json(source).unwrap()
    );
    roundtrip(&w);
}

#[test]
fn black_white_reorder_only_changes_order() {
    let mut w = Wardrobe::new(black(), "black", Scope::Both).unwrap();
    w.add(white(), "white", Scope::Both).unwrap();
    let mut before = serde_json::to_value(&w).unwrap();
    w.reorder(vec!["white".into(), "black".into()]).unwrap();
    before["inner_to_outer"] = json!(["white", "black"]);
    assert_eq!(before, serde_json::to_value(&w).unwrap());
    assert_eq!(w.inner_to_outer().next().unwrap().id, "white");
    assert_eq!(w.context(), &black());
    roundtrip(&w);
}

#[test]
fn nude_under_fishnet_and_left_right_pairs() {
    let mut layers = Wardrobe::new(design("sheer_nude_10d"), "skin", Scope::Both).unwrap();
    layers
        .add(design("fishnet_thigh_high"), "net", Scope::Both)
        .unwrap();
    assert_eq!(
        layers.inner_to_outer().map(|p| &*p.id).collect::<Vec<_>>(),
        ["skin", "net"]
    );
    roundtrip(&layers);
    let mut pair = Wardrobe::new(black(), "black", Scope::Left).unwrap();
    pair.add(white(), "white", Scope::Right).unwrap();
    assert_eq!(pair.piece("black").unwrap().scope, Scope::Left);
    assert_eq!(pair.piece("white").unwrap().scope, Scope::Right);
    roundtrip(&pair);
}

#[test]
fn copy_keeps_design_and_independent_piece_and_attachment_identity() {
    for kit in ACCESSORY_KITS {
        let accessories = find_accessory_kit(kit.id).unwrap().accessories;
        let recipe = Recipe {
            accessories,
            ..Recipe::default()
        };
        let mut w = Wardrobe::migrate_json("a", &recipe.to_json_pretty().unwrap()).unwrap();
        w.copy("a/piece", "copy").unwrap();
        assert_eq!(
            w.piece("a/piece").unwrap().product,
            w.piece("copy").unwrap().product
        );
        assert_eq!(
            serde_json::to_value(&w).unwrap()["products"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let original = w.clone();
        w.set_visible("copy", false).unwrap();
        assert!(w.piece("a/piece").unwrap().visible);
        assert!(!w.piece("copy").unwrap().visible);
        roundtrip(&w);
        w.set_visible("copy", true).unwrap();
        assert_eq!(w, original);
        for a in &recipe.accessories {
            let key = AttachmentId {
                piece: "a/piece",
                accessory: &a.id,
            };
            let other = AttachmentId {
                piece: "copy",
                ..key
            };
            assert_ne!(key, other);
            assert_eq!(w.attachment(key), Some(a));
            assert_eq!(w.attachment(other), Some(a));
        }
        w.remove("a/piece").unwrap();
        assert!(w.piece("a/piece").is_none());
        assert_eq!(w.inner_to_outer().count(), 1);
        roundtrip(&w);
        w.remove("copy").unwrap();
        assert_eq!(w.inner_to_outer().count(), 0);
        roundtrip(&w);
    }
}

#[test]
fn every_failed_edit_leaves_all_data_intact() {
    let mut w = Wardrobe::new(black(), "one", Scope::Both).unwrap();
    let original = w.clone();
    let mut conflict = black();
    conflict.product.data.name = Some("different".into());
    let mut invalid_scene = white();
    invalid_scene.scene.style.rim_strength = f32::NAN;
    for invalid in [
        w.add(invalid_scene, "two", Scope::Both),
        w.add(white(), "one", Scope::Both),
        w.add(conflict, "two", Scope::Left),
        w.copy("one", "one"),
        w.copy("one", ""),
        w.copy("missing", "two"),
        w.copy("one", "sheer_20d_black/product"),
        w.reorder(vec![]),
        w.reorder(vec!["one".into(), "one".into()]),
        w.reorder(vec!["unknown".into()]),
        w.set_visible("unknown", false),
        w.remove("unknown"),
    ] {
        assert!(invalid.is_err());
    }
    assert_eq!(w, original);
}

#[test]
fn invalid_documents_report_the_offending_reference() {
    let w = Wardrobe::new(black(), "black", Scope::Both).unwrap();
    let good = serde_json::to_value(&w).unwrap();
    for (path, value, reason) in [
        ("/wardrobe_version", json!(2), "wardrobe_version"),
        ("/context_product/id", json!("missing"), "context_product"),
        (
            "/products",
            json!([good["products"][0], good["products"][0]]),
            "products[1]",
        ),
        (
            "/pieces",
            json!([good["pieces"][0], good["pieces"][0]]),
            "pieces[1]",
        ),
        ("/pieces/0/product/revision", json!(55), "pieces[0].product"),
        ("/pieces/0/scope", json!("none"), "none"),
        (
            "/inner_to_outer",
            json!(["black", "black"]),
            "inner_to_outer[1]",
        ),
        ("/inner_to_outer", json!([]), "missing piece"),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(path).unwrap() = value;
        let err = serde_json::from_value::<Wardrobe>(bad)
            .unwrap_err()
            .to_string();
        assert!(err.contains(reason), "{path}: {err}");
    }
    let mut bad = good.clone();
    bad["pieces"][0]["layer"] = Value::from(3);
    assert!(Wardrobe::from_json(&bad.to_string()).is_err());
    assert!(
        Wardrobe::from_json(&good.to_string().replacen(
            "\"wardrobe_version\":1",
            "\"wardrobe_version\":1,\"wardrobe_version\":1",
            1
        ))
        .is_err()
    );
}

#[test]
fn attachment_graph_and_scope_conflicts_do_not_commit() {
    let mut w = Wardrobe::new(black(), "original", Scope::Both).unwrap();
    let mut belt = white();
    let accessories = find_accessory_kit("french_garter").unwrap().accessories;
    belt.craft.data = Craft::Legacy { accessories };
    let original = w.clone();
    assert!(
        w.add(belt.clone(), "waist", Scope::Left)
            .unwrap_err()
            .contains("scope")
    );
    let Craft::Legacy { accessories } = &mut belt.craft.data else {
        panic!()
    };
    accessories[0].symmetry = SymmetryMode::LeftOnly;
    accessories.truncate(1);
    assert!(
        w.add(belt.clone(), "right", Scope::Right)
            .unwrap_err()
            .contains("scope")
    );
    assert_eq!(w, original);
    let mut dormant = Wardrobe::migrate_json(
        "kit",
        &Recipe {
            accessories: find_accessory_kit("french_garter").unwrap().accessories,
            ..Recipe::default()
        }
        .to_json_pretty()
        .unwrap(),
    )
    .unwrap();
    dormant.remove("kit/piece").unwrap();
    let mut duplicate = serde_json::to_value(&dormant).unwrap();
    let nodes = &mut duplicate["products"][0]["craft"]["data"]["legacy"]["accessories"];
    nodes[1]["id"] = nodes[0]["id"].clone();
    assert!(
        Wardrobe::from_json(&duplicate.to_string())
            .unwrap_err()
            .contains("duplicate accessory")
    );
    for (parent, reason) in [("missing", "missing parent"), ("kit_garter_belt", "cycle")] {
        let mut bad = serde_json::to_value(&dormant).unwrap();
        let nodes = &mut bad["products"][0]["craft"]["data"]["legacy"]["accessories"];
        nodes[0]["anchor"] = json!({"mode":"attach_to","parent_id":parent});
        let err = Wardrobe::from_json(&bad.to_string()).unwrap_err();
        assert!(err.contains(reason), "{err}");
    }
}

#[test]
fn wardrobe_records_reject_positional_json_without_losing_duplicate_field_errors() {
    let w = Wardrobe::new(black(), "worn", Scope::Both).unwrap();
    let good = serde_json::to_value(&w).unwrap();
    let positional_ref = |value: &Value| json!([value["id"], value["revision"]]);
    let positional_piece = |value: &Value| {
        json!([value["id"], value["product"], value["scope"], value["visible"]])
    };
    let positional_document = json!([
        good["wardrobe_version"],
        good["context_product"],
        good["products"],
        good["pieces"],
        good["inner_to_outer"],
    ]);
    let mut cases = vec![("document", positional_document)];
    for (path, value) in [
        ("/context_product", positional_ref(&good["context_product"])),
        ("/pieces/0", positional_piece(&good["pieces"][0])),
        (
            "/pieces/0/product",
            positional_ref(&good["pieces"][0]["product"]),
        ),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(path).unwrap() = value;
        cases.push((path, bad));
    }
    for (path, bad) in cases {
        let input = bad.to_string();
        assert!(
            serde_json::from_str::<Wardrobe>(&input).is_err(),
            "{path} accepted by direct serde"
        );
        assert!(
            Wardrobe::from_json(&input).is_err(),
            "{path} accepted by wrapper"
        );
    }

    let canonical = good.to_string();
    assert_eq!(serde_json::from_str::<Wardrobe>(&canonical).unwrap(), w);
    assert_eq!(Wardrobe::from_json(&canonical).unwrap(), w);
    let mut duplicate_fields = vec![
        (
            r#""wardrobe_version":1"#.into(),
            r#""wardrobe_version":1,"wardrobe_version":1"#.into(),
        ),
        (r#""id":"worn""#.into(), r#""id":"worn","id":"worn""#.into()),
    ];
    for field in ["context_product", "product"] {
        let reference = &good["context_product"];
        let original = format!(r#""{field}":{reference}"#);
        let duplicate = format!(
            r#""{field}":{{"id":{},"id":{},"revision":{}}}"#,
            reference["id"], reference["id"], reference["revision"]
        );
        duplicate_fields.push((original, duplicate));
    }
    for (original, duplicate) in duplicate_fields {
        let bad = canonical.replacen(&original, &duplicate, 1);
        assert_ne!(bad, canonical);
        let direct = serde_json::from_str::<Wardrobe>(&bad).unwrap_err();
        assert!(direct.to_string().contains("duplicate field"), "{direct}");
        let wrapped = Wardrobe::from_json(&bad).unwrap_err();
        assert!(wrapped.contains("duplicate field"), "{wrapped}");
    }
}

fn bow_with_charm(parent: SymmetryMode, child: SymmetryMode) -> ProductDocument {
    let mut accessories = find_accessory_kit("lolita_frill_bow").unwrap().accessories;
    accessories.remove(0); // The bow now anchors directly to the welt.
    let [bow, charm] = accessories.as_mut_slice() else {
        panic!("expected a bow and its charm");
    };
    bow.symmetry = parent;
    bow.anchor = AccessoryAnchor::TrackWelt {
        offset_s: 0.0,
        theta_deg: 0.0,
        normal_offset: 0.0,
    };
    charm.symmetry = child;
    let mut product = white();
    product.craft.data = Craft::Legacy { accessories };
    product
}

#[test]
fn attachments_distinguish_waist_sockets_from_mirrored_sides() {
    use SymmetryMode::{BothMirrored, LeftOnly, RightOnly, WaistGlobal};

    for (parent, child, piece) in [
        (WaistGlobal, BothMirrored, Scope::Both),
        (WaistGlobal, LeftOnly, Scope::Both),
        (WaistGlobal, WaistGlobal, Scope::Both),
        (BothMirrored, LeftOnly, Scope::Both),
        (BothMirrored, BothMirrored, Scope::Left),
        (LeftOnly, LeftOnly, Scope::Left),
        (RightOnly, RightOnly, Scope::Right),
    ] {
        let w = Wardrobe::new(bow_with_charm(parent, child), "one", piece).unwrap();
        roundtrip(&w);
    }

    let valid = Wardrobe::new(
        bow_with_charm(BothMirrored, BothMirrored),
        "valid",
        Scope::Both,
    )
    .unwrap();
    let mut invalid = serde_json::to_value(&valid).unwrap();
    invalid["products"][0]["craft"]["data"]["legacy"]["accessories"][1]["symmetry"] =
        serde_json::to_value(WaistGlobal).unwrap();
    let input = invalid.to_string();
    let direct = serde_json::from_str::<Wardrobe>(&input).unwrap_err();
    assert!(
        direct.to_string().contains("conflicts with parent scope"),
        "{direct}"
    );
    let wrapped = Wardrobe::from_json(&input).unwrap_err();
    assert!(wrapped.contains("conflicts with parent scope"), "{wrapped}");

    let mut w = Wardrobe::new(black(), "original", Scope::Both).unwrap();
    let before = w.to_json_pretty().unwrap();
    for (parent, child) in [
        (BothMirrored, WaistGlobal),
        (LeftOnly, RightOnly),
        (RightOnly, LeftOnly),
        (RightOnly, BothMirrored),
    ] {
        let err = w
            .add(bow_with_charm(parent, child), "invalid", Scope::Both)
            .unwrap_err();
        assert!(err.contains("conflicts with parent scope"), "{err}");
        assert_eq!(w.to_json_pretty().unwrap(), before);
    }
}


#[test]
fn catalog_template_attachments_must_be_valid_before_single_leg_selection() {
    use SymmetryMode::{BothMirrored, LeftOnly};

    let error = Wardrobe::new(
        bow_with_charm(LeftOnly, BothMirrored),
        "left",
        Scope::Left,
    )
    .unwrap_err();
    assert!(error.contains("conflicts with parent scope"), "{error}");

    let valid = Wardrobe::new(bow_with_charm(LeftOnly, LeftOnly), "left", Scope::Left)
        .unwrap();
    roundtrip(&valid);
}
