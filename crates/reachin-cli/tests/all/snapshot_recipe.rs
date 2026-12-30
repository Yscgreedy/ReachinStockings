use reachin_core::{
    product::ProductDocument,
    product_library::{ProductLibrary, Provenance},
};
use serde_json::Value;
use sha2::{Digest, Sha256};

use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn decode(input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .args(["product-library", "snapshot-recipe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn refuse(input: &[u8]) {
    let output = decode(input);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn only_canonical_single_supported_project_emits_exact_recipe_and_keys() {
    let source = include_str!("../../../../validation/asset-v1/black.rsk.json");
    let mut doc = ProductDocument::migrate_json("--sample@x", source).unwrap();
    doc.product.data.name = Some("QA label".into());
    let mut library = ProductLibrary::default();
    let origin = Provenance {
        source: "synthetic".into(),
        license: "unknown".into(),
    };
    library.insert(doc.clone(), origin.clone()).unwrap();
    let snapshot = library.freeze(&doc.instance.key).unwrap();
    let output = decode(snapshot.as_bytes());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    let recipe = doc.to_recipe_json().unwrap();
    assert_eq!(result["recipe_json"], recipe);
    assert_eq!(
        result["instance"],
        serde_json::to_value(&doc.instance.key).unwrap()
    );
    assert_eq!(result["recipe_sha256"], sha256(&recipe));
    assert_eq!(result["snapshot_sha256"], sha256(&snapshot));
    refuse(format!("{snapshot}\n").as_bytes());
    refuse(
        snapshot
            .replacen('{', "{\"library_version\":1,", 1)
            .as_bytes(),
    );
    refuse(&vec![b' '; 1024 * 1024 + 1]);
    let cotton = ProductDocument::from_json(include_str!(
        "../../../../validation/product-v1/plain-cotton.json"
    ))
    .unwrap();
    let root = cotton.instance.key.clone();
    library.insert(cotton, origin).unwrap();
    refuse(library.to_json().unwrap().as_bytes());
    refuse(library.freeze(&root).unwrap().as_bytes());
}
