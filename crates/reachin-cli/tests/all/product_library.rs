use reachin_core::{
    Recipe,
    product::ProductDocument,
    product_library::{ProductLibrary, Provenance},
};
use std::{
    fs,
    process::{self, Command},
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn offline_snapshot_feeds_export_product() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("library-{}-{nonce}", process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("snapshot.json");
    let input = dir.join("product.json");
    let output = dir.join("export");
    let original = include_str!("../../../../validation/asset-v1/black.rsk.json");
    {
        let mut library = ProductLibrary::default();
        let doc = ProductDocument::migrate_json("black", original).unwrap();
        let key = doc.instance.key.clone();
        library
            .insert(
                doc,
                Provenance {
                    source: "asset-v1".into(),
                    license: "unverified".into(),
                },
            )
            .unwrap();
        fs::write(&file, library.freeze(&key).unwrap()).unwrap();
    }
    let reopened = ProductLibrary::from_json(&fs::read_to_string(file).unwrap()).unwrap();
    let (key, _) = reopened.instances().next().unwrap();
    let doc = reopened.resolve(key).unwrap();
    fs::write(&input, doc.to_json_pretty().unwrap()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .args(["export-product", "--document"])
        .arg(input)
        .arg("--out")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let receipt: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(receipt["status"], "exported");
    let saved = fs::read_to_string(output.join("recipe.rsk.json")).unwrap();
    assert_eq!(
        Recipe::from_json(&saved).unwrap(),
        Recipe::from_json(original).unwrap()
    );
    fs::remove_dir_all(dir).unwrap();
}
