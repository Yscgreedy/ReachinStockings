use reachin_core::{
    CutType,
    product::{AssetRef, Material, ProductDocument, RestPattern},
    product_compiler::{Compilation, compile_product},
    product_library::{ProductLibrary, Provenance},
};
use serde_json::{Value, json};

fn key(id: &str, revision: u32) -> AssetRef {
    AssetRef {
        id: id.into(),
        revision,
    }
}
fn origin() -> Provenance {
    Provenance {
        source: "fixture".into(),
        license: "unknown".into(),
    }
}
fn black() -> ProductDocument {
    ProductDocument::migrate_json(
        "black",
        include_str!("../../../../validation/asset-v1/black.rsk.json"),
    )
    .unwrap()
}
fn assets(lib: &ProductLibrary) -> Vec<Value> {
    let package: Value = serde_json::from_str(&lib.to_json().unwrap()).unwrap();
    package["assets"].as_array().unwrap().clone()
}

#[test]
fn two_cuts_share_one_material_then_advance_independently() {
    let mut library = ProductLibrary::default();
    let a = black();
    let mut b = a.clone();
    b.product.key = key("short", 1);
    b.instance.key = key("wear-short", 1);
    b.instance.data.product = b.product.key.clone();
    b.rest_pattern.key = key("ankle", 1);
    b.product.data.rest_pattern = b.rest_pattern.key.clone();
    let RestPattern::Legacy(shape) = &mut b.rest_pattern.data else {
        unreachable!()
    };
    shape.cut_type = CutType::Ankle;
    shape.s_end = 0.25;
    library.insert(a.clone(), origin()).unwrap();
    let frozen = library.freeze(&a.instance.key).unwrap();
    library.insert(b.clone(), origin()).unwrap();
    assert_eq!(assets(&library).len(), 12);
    let mut reverse = ProductLibrary::default();
    reverse.insert(b.clone(), origin()).unwrap();
    reverse.insert(a.clone(), origin()).unwrap();
    assert_eq!(library.to_json(), reverse.to_json());

    let mut updated = b.clone();
    updated.product.key.revision = 2;
    updated.instance.key.revision = 2;
    updated.instance.data.product.revision = 2;
    updated.material.key.revision = 2;
    updated.product.data.material.revision = 2;
    let Material::Legacy { industrial, .. } = &mut updated.material.data else {
        unreachable!()
    };
    industrial.components[1].linear_density = 16.0;
    library.insert(updated.clone(), origin()).unwrap();
    assert_eq!(assets(&library).len(), 15);
    let new = key("wear-new", 1);
    library
        .copy_variant(
            &a.instance.key,
            key("new", 1),
            new.clone(),
            Some(&updated.material.key),
            origin(),
        )
        .unwrap();
    let copied = library.resolve(&new).unwrap();
    assert_eq!(copied.rest_pattern, a.rest_pattern);
    assert_eq!(copied.material, updated.material);
    let Compilation::Legacy { recipe, .. } = compile_product(&copied).unwrap() else {
        panic!()
    };
    assert_ne!(*recipe, a.clone().into_recipe().unwrap());
    let reopened = ProductLibrary::from_json(&library.to_json().unwrap()).unwrap();
    assert_eq!(reopened, library);
    assert_eq!(reopened.resolve(&b.instance.key).unwrap(), b);
    assert_eq!(reopened.freeze(&a.instance.key).unwrap(), frozen);
    let snapshot = ProductLibrary::from_json(&frozen).unwrap();
    assert_eq!(assets(&snapshot).len(), 9);
    assert_eq!(snapshot.resolve(&a.instance.key).unwrap(), a);
    assert!(snapshot.resolve(&new).is_err());
}

#[test]
fn conflicts_and_bad_replacements_are_atomic() {
    let mut lib = ProductLibrary::default();
    let a = black();
    lib.insert(a.clone(), origin()).unwrap();
    let before = lib.to_json().unwrap();
    let mut bad = a.clone();
    bad.product.data.name = Some("changed".into());
    assert!(lib.insert(bad, origin()).is_err());
    let mut bad = a.clone();
    bad.body.data.mesh_path = Some("other.obj".into());
    assert!(lib.insert(bad, origin()).unwrap_err().contains("external"));
    for target in [
        key("missing", 1),
        key(&a.material.key.id, 2),
        a.product.key.clone(),
    ] {
        assert!(
            lib.copy_variant(
                &a.instance.key,
                key("copy", 1),
                key("wear", 1),
                Some(&target),
                origin()
            )
            .is_err()
        );
    }
    assert!(
        lib.copy_variant(
            &a.instance.key,
            key(&a.pose.key.id, 2),
            key("wear", 1),
            None,
            origin()
        )
        .is_err()
    );
    assert!(
        lib.copy_variant(
            &a.instance.key,
            a.product.key.clone(),
            key("wear", 1),
            None,
            origin()
        )
        .is_err()
    );
    assert_eq!(before, lib.to_json().unwrap());
    lib.copy_variant(
        &a.instance.key,
        key("copy", 1),
        key("wear", 1),
        None,
        origin(),
    )
    .unwrap();
    assert_eq!(assets(&lib).len(), 11);
}

#[test]
fn malformed_graphs_never_open() {
    let a = black();
    let mut lib = ProductLibrary::default();
    lib.insert(a.clone(), origin()).unwrap();
    let text = lib.to_json().unwrap();
    let good: Value = serde_json::from_str(&text).unwrap();
    let refuse = |value: Value| ProductLibrary::from_json(&value.to_string()).unwrap_err();
    let mut bad = good.clone();
    bad["library_version"] = json!(2);
    assert!(refuse(bad).contains("version"));
    assert!(
        ProductLibrary::from_json(&text.replacen('{', "{\"library_version\":1,", 1))
            .unwrap_err()
            .contains("duplicate")
    );
    for target in [
        a.instance.key.clone(),
        a.product.key.clone(),
        key(&a.material.key.id, 2),
        key("missing", 1),
    ] {
        let mut bad = good.clone();
        let product = bad["assets"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|v| v["data"]["product"].is_object())
            .unwrap();
        product["data"]["product"]["material"] = json!(target);
        let reason = refuse(bad);
        assert!(
            reason.contains("cycle") || reason.contains("missing exact"),
            "{reason}"
        );
    }
    let mut bad = good.clone();
    bad["assets"]
        .as_array_mut()
        .unwrap()
        .push(good["assets"][0].clone());
    assert!(refuse(bad).contains("duplicate"));
    let mut bad = good.clone();
    bad["assets"]
        .as_array_mut()
        .unwrap()
        .retain(|v| v["data"]["root"].is_null());
    assert!(refuse(bad).contains("unreachable"));
    let mut bad = good;
    let knit = bad["assets"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|v| v["data"]["knit"].is_object())
        .unwrap();
    knit["data"]["knit"]["legacy"]["host_only"] = json!(1);
    assert!(refuse(bad).contains("unknown"));
}

#[test]
fn typed_fabric_keeps_sources_units_and_unsupported_diagnostics() {
    let mut doc = ProductDocument::from_json(include_str!(
        "../../../../validation/product-v1/plain-cotton.json"
    ))
    .unwrap();
    doc.material.data = serde_json::from_str(include_str!(
        "../../../../validation/product-v1/cotton-plating.json"
    ))
    .unwrap();
    let mut lib = ProductLibrary::default();
    lib.insert(doc.clone(), origin()).unwrap();
    let json = lib.freeze(&doc.instance.key).unwrap();
    assert!(json.contains("NeCotton") && json.contains("dtex") && json.contains("nominal"));
    let saved = ProductLibrary::from_json(&json).unwrap();
    assert_eq!(saved.instances().next().unwrap().1, &origin());
    let restored = saved.resolve(&doc.instance.key).unwrap();
    assert_eq!(restored, doc);
    let Compilation::Unsupported(report) = compile_product(&restored).unwrap() else {
        panic!()
    };
    assert!(!report.diagnostics.is_empty());
    assert!(ProductLibrary::from_json(&json.replace("NeCotton", "unrecognized")).is_err());
}

#[test]
fn incompatible_material_and_missing_declarations_leave_no_new_keys() {
    let mut lib = ProductLibrary::default();
    let legacy = black();
    let cotton = ProductDocument::from_json(include_str!(
        "../../../../validation/product-v1/plain-cotton.json"
    ))
    .unwrap();
    let mut missing = origin();
    missing.license.clear();
    assert!(
        lib.insert(cotton.clone(), missing)
            .unwrap_err()
            .contains("license")
    );
    assert_eq!(lib, ProductLibrary::default());
    lib.insert(legacy.clone(), origin()).unwrap();
    lib.insert(cotton.clone(), origin()).unwrap();
    let before = lib.to_json().unwrap();
    let err = lib
        .copy_variant(
            &legacy.instance.key,
            key("variant", 1),
            key("wear", 1),
            Some(&cotton.material.key),
            origin(),
        )
        .unwrap_err();
    assert!(err.contains("incompatible"), "{err}");
    assert_eq!(lib.to_json().unwrap(), before);
}
