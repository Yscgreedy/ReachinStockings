use reachin_core::{
    Recipe, find_preset,
    product::ProductDocument,
    wardrobe::{Scope, Wardrobe},
    wardrobe_replay::{Command::*, Session},
};
fn design(id: &str) -> ProductDocument {
    ProductDocument::from_recipe(id, find_preset(id).unwrap()).unwrap()
}
fn start(id: &str) -> Session {
    Session::new(Wardrobe::new(design(id), "a", Scope::Both).unwrap())
}
fn check(s: &Session) {
    let json = s.to_json_pretty().unwrap();
    assert!(Recipe::from_json(&json).is_err());
    let restored = Session::from_json(&json).unwrap();
    assert_eq!(&restored, s);
    assert_eq!(restored.cache_keys(), s.cache_keys());
}
#[test]
fn four_histories_and_minimal_invalidation() {
    let mut s = start("sheer_20d_black");
    check(&s);
    assert_eq!(
        Recipe::from_json(&s.single_recipe_json().unwrap()).unwrap(),
        find_preset("sheer_20d_black").unwrap()
    );
    s.apply(Copy {
        source: "a".into(),
        id: "b".into(),
    })
    .unwrap();
    check(&s);
    let keys = s.cache_keys().unwrap();
    assert_eq!(keys.pieces["a"], keys.pieces["b"]);
    assert!(s.single_recipe_json().is_err());
    for (base, outer) in [
        ("sheer_nude_10d", "fishnet_thigh_high"),
        ("sheer_20d_black", "white_lace_bridal"),
    ] {
        let mut s = start(base);
        s.apply(Add {
            id: "b".into(),
            template: Box::new(design(outer)),
            scope: Scope::Both,
        })
        .unwrap();
        check(&s);
        for cmd in [
            Reorder {
                inner_to_outer: vec!["b".into(), "a".into()],
            },
            Visibility {
                id: "b".into(),
                visible: false,
            },
        ] {
            let before = s.cache_keys().unwrap();
            s.apply(cmd).unwrap();
            let after = s.cache_keys().unwrap();
            assert_eq!(before.pieces, after.pieces);
            assert_ne!(before.composition, after.composition);
            assert!(s.single_recipe_json().is_err());
            check(&s);
        }
        s.apply(Remove { id: "b".into() }).unwrap();
        check(&s);
    }
}
#[test]
fn reject_broken_history_atomically() {
    let mut s = start("sheer_20d_black");
    let before = s.clone();
    assert!(
        s.apply(Remove {
            id: "missing".into()
        })
        .unwrap_err()
        .contains("commands[0]")
    );
    assert_eq!(s, before);
    let mut json = serde_json::to_value(s.wardrobe()).unwrap();
    json["pieces"][0]["product"]["revision"] = serde_json::json!(999);
    let bad = serde_json::json!({"wardrobe_replay_version":1,"initial":json,"commands":[]});
    assert!(
        Session::from_json(&bad.to_string())
            .unwrap_err()
            .contains("pieces[0].product")
    );
}

#[test]
fn history_requires_a_single_object() {
    use serde_json::{Value, json};
    let session = start("sheer_20d_black");
    let object = session.to_json_pretty().unwrap();
    let history: Value = serde_json::from_str(&object).unwrap();
    let positional = json!([1, history["initial"], []]);
    assert!(Session::from_json(&positional.to_string()).is_err());
    let duplicate = object.replacen(
        "\"wardrobe_replay_version\": 1,",
        "\"wardrobe_replay_version\": 1, \"wardrobe_replay_version\": 1,",
        1,
    );
    assert!(
        Session::from_json(&duplicate)
            .unwrap_err()
            .contains("duplicate field")
    );
    assert!(Session::from_json(&format!("{object} null")).is_err());
    assert_eq!(Session::from_json(&object).unwrap(), session);
}

#[test]
fn legacy_recipe_rejects_even_unused_catalog_products() {
    let session = start("sheer_20d_black");
    assert_eq!(
        Recipe::from_json(&session.single_recipe_json().unwrap()).unwrap(),
        find_preset("sheer_20d_black").unwrap()
    );
    let mut document = serde_json::to_value(session.wardrobe()).unwrap();
    let unused = design("sheer_nude_10d");
    document["products"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::to_value(&unused).unwrap());
    let wardrobe = Wardrobe::from_json(&document.to_string()).unwrap();
    assert_eq!(wardrobe.inner_to_outer().count(), 1);
    assert_eq!(wardrobe.template(&unused.product.key), Some(&unused));
    let with_catalog = Session::new(wardrobe);
    check(&with_catalog);
    assert!(with_catalog.single_recipe_json().is_err());
}

#[test]
fn side_edits_follow_copies_and_reset_independently() {
    use reachin_core::leg_override::{EditCommand, FieldEdit, LegSide, SideState};
    let mut s = start("sheer_20d_black");
    let before = s.cache_keys().unwrap();
    s.apply(Leg {
        id: "a".into(),
        edit: Box::new(EditCommand::Set {
            side: LegSide::Right,
            edit: FieldEdit::State {
                value: SideState::Disabled,
            },
        }),
    })
    .unwrap();
    let after = s.cache_keys().unwrap();
    assert_eq!(before.pieces["a"].sides[0], after.pieces["a"].sides[0]);
    assert_ne!(before.pieces["a"].sides[1], after.pieces["a"].sides[1]);
    assert!(s.single_recipe_json().is_err());
    s.apply(Copy {
        source: "a".into(),
        id: "b".into(),
    })
    .unwrap();
    s.apply(Leg {
        id: "a".into(),
        edit: Box::new(EditCommand::RestoreSide {
            side: LegSide::Right,
        }),
    })
    .unwrap();
    let keys = s.cache_keys().unwrap();
    assert_eq!(keys.pieces["a"], before.pieces["a"]);
    assert_eq!(keys.pieces["b"], after.pieces["a"]);
    check(&s);
}

#[test]
fn preserve_import_only_fields_and_retire_removed_ids() {
    let source = include_str!("../../../../validation/asset-v1/black.rsk.json");
    let mut json: serde_json::Value = serde_json::from_str(source).unwrap();
    json["name"] = serde_json::json!("label");
    json["industrial"]["filament_optics"] = serde_json::json!(false);
    let mut s = Session::new(Wardrobe::migrate_json("old", &json.to_string()).unwrap());
    let old: serde_json::Value = serde_json::from_str(&s.single_recipe_json().unwrap()).unwrap();
    assert_eq!(old["name"], "label");
    assert_eq!(old["industrial"]["filament_optics"], false);
    let copy = Copy {
        source: "old/piece".into(),
        id: "again".into(),
    };
    s.apply(copy.clone()).unwrap();
    s.apply(Remove { id: "again".into() }).unwrap();
    assert!(s.apply(copy).unwrap_err().contains("retired piece"));
    check(&s);
}

#[test]
fn hidden_donor_dye_invalidates_only_its_consumer_side_and_cannot_dangle() {
    use reachin_core::leg_override::{Donor, EditCommand, Field, FieldEdit, LegSide};
    let with_dye = |channel| {
        let mut s = start("sheer_20d_black");
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.textile.base_color = [channel, 0.5, 0.5];
        let donor = ProductDocument::from_recipe("donor", recipe).unwrap();
        let product = donor.product.key.clone();
        s.apply(Add {
            id: "hidden".into(),
            scope: Scope::Both,
            template: Box::new(donor),
        })
        .unwrap();
        s.apply(Visibility {
            id: "hidden".into(),
            visible: false,
        })
        .unwrap();
        s.apply(Leg {
            id: "a".into(),
            edit: Box::new(EditCommand::Set {
                side: LegSide::Left,
                edit: FieldEdit::Material {
                    value: Field::Override {
                        value: Donor { product },
                    },
                },
            }),
        })
        .unwrap();
        s
    };
    let mut s = with_dye(0.2);
    let first = s.cache_keys().unwrap();
    let second = with_dye(0.7).cache_keys().unwrap();
    assert_ne!(first.pieces["a"].sides[0], second.pieces["a"].sides[0]);
    assert_eq!(first.pieces["a"].sides[1], second.pieces["a"].sides[1]);
    let saved = s.clone();
    assert!(
        s.apply(Remove {
            id: "hidden".into()
        })
        .unwrap_err()
        .contains("overrides[a]")
    );
    assert_eq!(s, saved);
    check(&s);
}

#[test]
fn command_wire_errors_include_the_index_and_bad_field() {
    let mut s = start("sheer_20d_black");
    for visible in [false, true] {
        s.apply(Visibility {
            id: "a".into(),
            visible,
        })
        .unwrap();
    }
    let json = s.to_json_pretty().unwrap();
    for field in ["unknown", "id"] {
        let (prefix, suffix) = json.rsplit_once("\"visible\": true").unwrap();
        let bad = format!("{prefix}\"visible\": true, \"{field}\": \"a\"{suffix}");
        let err = Session::from_json(&bad).unwrap_err();
        assert!(err.contains("commands[1]") && err.contains(field), "{err}");
    }
}
