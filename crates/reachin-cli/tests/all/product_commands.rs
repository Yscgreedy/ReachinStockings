use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

use reachin_core::{
    BodyInputOrientation, BodyInputUnits, BuiltinMannequin, ExportFitBasis, ExternalBodyInput,
    GarmentClass, Recipe,
    product::{Material, ProductDocument},
};
use serde_json::{Value, json};

const BLACK: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const PLAIN: &str = include_str!("../../../../validation/product-v1/plain-cotton.json");
const TERRY: &str = include_str!("../../../../validation/product-v1/thick-terry.json");
const PLATING: &str = include_str!("../../../../validation/product-v1/cotton-plating.json");

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
}

fn scratch(label: &str) -> PathBuf {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("reachin-cli-product-{label}-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();
    root
}

fn export(command: &str, input: &Path, out: &Path, options: &[&str]) -> Output {
    let input_flag = if command == "export-product" { "--document" } else { "--recipe" };
    cli().args([command, input_flag]).arg(input).args(options).arg("--out").arg(out).output().unwrap()
}

fn require_success(output: Output) -> Vec<u8> {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn report(output: Output) -> Value {
    serde_json::from_slice(&require_success(output)).unwrap()
}

fn relative_files(dir: &Path, root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            files.extend(relative_files(&path, root));
        } else {
            assert!(kind.is_file(), "{path:?}");
            files.push(path.strip_prefix(root).unwrap().to_path_buf());
        }
    }
    files.sort_unstable();
    files
}

fn identical_packages(a: &Path, b: &Path) -> usize {
    let files = relative_files(a, a);
    assert_eq!(files, relative_files(b, b));
    for path in &files {
        assert!(fs::read(a.join(path)).unwrap() == fs::read(b.join(path)).unwrap(), "{path:?}");
    }
    files.len()
}

fn checked_report(out: &Path, report: &Value, mannequin: BuiltinMannequin) {
    assert_eq!(report["report_version"], 1);
    assert_eq!(report["status"], "exported");
    assert_eq!(report["route"], "legacy_recipe");
    assert_eq!(report["effective_recipe"], "recipe.rsk.json");
    assert_eq!(report["file_count"], relative_files(out, out).len());
    let compiler = &report["compiler_input"];
    assert_eq!(compiler["solver_input"], "legacy_input_available");
    assert_eq!(compiler["hosts"]["cli_product_document"], "legacy_input_available");
    for host in ["studio_product_document", "blender_product_document", "unreal_product_document"] {
        assert_eq!(compiler["hosts"][host], "not_integrated");
    }
    assert_eq!(compiler["body_binding"]["bundled"]["manifest_id"], mannequin.id());
    assert_eq!(compiler["diagnostics"], json!([]));
    let manifest: Value = serde_json::from_slice(&fs::read(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["body_mesh_source"], mannequin.id());
    assert_eq!(manifest["files"].as_array().unwrap().len(), relative_files(out, out).len());
    let saved = Recipe::from_json(&fs::read_to_string(out.join("recipe.rsk.json")).unwrap()).unwrap();
    assert_eq!(saved.pose.mannequin, mannequin);
}

#[test]
fn migrate_and_export_frozen_asset_v1_match_old_cli_all_twenty_files() {
    let root = scratch("asset-v1");
    let input = root.join("frozen.rsk.json");
    fs::write(&input, BLACK).unwrap();
    let migrate = || cli().args(["migrate-product", "--namespace", "fixtures/asset-v1", "--recipe"])
        .arg(&input).output().unwrap();
    let product_bytes = require_success(migrate());
    assert_eq!(require_success(migrate()), product_bytes);
    assert_eq!(fs::read_to_string(&input).unwrap(), BLACK);
    let document = ProductDocument::from_json(std::str::from_utf8(&product_bytes).unwrap()).unwrap();
    let expected = ProductDocument::migrate_json("fixtures/asset-v1", BLACK).unwrap();
    assert_eq!(document, expected);

    let doc = root.join("product.json");
    fs::write(&doc, &product_bytes).unwrap();
    let legacy = root.join("legacy");
    let product = root.join("product");
    require_success(export("export", &input, &legacy, &[]));
    let receipt = report(export("export-product", &doc, &product, &[]));
    assert_eq!(identical_packages(&legacy, &product), 20);
    checked_report(&product, &receipt, BuiltinMannequin::Cc0FemaleStandard);
    let authored = reachin_core::product_compiler::compile_product(&document).unwrap();
    assert_eq!(receipt["compiler_input"], serde_json::to_value(authored.report()).unwrap());
    assert_eq!(receipt["display_camera"], Value::Null);
    assert_eq!(fs::read(&doc).unwrap(), product_bytes);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn selected_bodies_and_common_overrides_use_current_legacy_export_path() {
    let root = scratch("bodies");
    for mannequin in [BuiltinMannequin::Cc0FemaleGeneric, BuiltinMannequin::Cc0FemaleAthletic] {
        let mut recipe = Recipe::from_json(BLACK).unwrap();
        recipe.pose.mannequin = mannequin;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.export_lods = false;
        // Allowed finite legacy authoring value, normalized by existing CLI.
        recipe.textile.denier = 4.0;
        let recipe_path = root.join(format!("{}.rsk.json", mannequin.cli_name()));
        fs::write(&recipe_path, recipe.to_json_pretty().unwrap()).unwrap();
        let document = ProductDocument::from_recipe("catalog/body-test", recipe).unwrap();
        let doc = root.join(format!("{}.product.json", mannequin.cli_name()));
        fs::write(&doc, document.to_json_pretty().unwrap()).unwrap();
        let product = root.join(mannequin.cli_name());
        let options = [
            "--resolution", "256", "--normal", "gl", "--fit-basis", "target-neutral",
            "--specular-roughness", "0.35", "--display-scene",
            "--display-camera", "0.6,0.5,1.8,0,0.5,0.01",
        ];
        let receipt = report(export("export-product", &doc, &product, &options));
        checked_report(&product, &receipt, mannequin);
        assert_eq!(receipt["effective_recipe_changed"], true);
        assert_eq!(receipt["display_camera"], json!({"eye_m":[0.6_f32,0.5_f32,1.8_f32], "target_m":[0.0_f32,0.5_f32,0.01_f32]}));
        let saved = Recipe::from_json(&fs::read_to_string(product.join("recipe.rsk.json")).unwrap()).unwrap();
        assert_eq!(saved.textile.denier, 5.0);
        assert_eq!(saved.textile.specular_roughness_override, Some(0.35));
        assert_eq!(saved.export.fit_basis, ExportFitBasis::TargetNeutral);
        let authored = reachin_core::product_compiler::compile_product(&document).unwrap();
        assert_eq!(receipt["compiler_input"], serde_json::to_value(authored.report()).unwrap());

        // Same common options, normalization, and explicit camera through old CLI.
        if mannequin == BuiltinMannequin::Cc0FemaleGeneric {
            let old_package = root.join("legacy-generic");
            require_success(export("export", &recipe_path, &old_package, &options));
            identical_packages(&product, &old_package);
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn malformed_and_unresolved_documents_do_not_mutate_output_paths() {
    let root = scratch("invalid");
    let input = root.join("product.json");
    let missing = root.join("missing");
    let existing = root.join("existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("keep"), b"untouched").unwrap();
    let original = ProductDocument::migrate_json("fixture", BLACK).unwrap().to_json_pretty().unwrap();
    let value: Value = serde_json::from_str(&original).unwrap();
    let mut bad = Vec::new();
    let mut v = value.clone();
    v["version"] = json!(2);
    bad.push(v.to_string());
    let mut v = value.clone();
    v["instance"]["data"]["body"]["revision"] = json!(2);
    bad.push(v.to_string());
    let mut v = value.clone();
    v["body"]["data"]["unexpected_field"] = json!(false);
    bad.push(v.to_string());
    let mut v = value.clone();
    v["export"] = json!([]);
    bad.push(v.to_string());
    bad.push(original.replacen("\"version\": 1", "\"version\": 1, \"version\": 1", 1));
    bad.push("{malformed".into());
    for encoded in bad {
        fs::write(&input, encoded).unwrap();
        for output in [&missing, &existing] {
            let result = export("export-product", &input, output, &[]);
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("Invalid ProductDocument"));
        }
    }
    assert!(!missing.exists());
    assert_eq!(fs::read(existing.join("keep")).unwrap(), b"untouched");
    assert_eq!(fs::read_dir(existing).unwrap().count(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn valid_unsupported_products_never_fall_back_to_stocking_or_read_external_body() {
    let root = scratch("unsupported");
    let missing = root.join("missing");
    let input = root.join("product.json");
    let base = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    let plain = ProductDocument::from_json(PLAIN).unwrap();
    let mut typed = plain.clone();
    typed.material.data = serde_json::from_str::<Material>(PLATING).unwrap();
    let mut sleeve = base.clone();
    sleeve.product.data.garment_class = GarmentClass::Sleeve;
    let mut external = base.clone();
    external.body.data.mesh_path = Some("never-open-this-unresolved.obj".into());
    let mut required = base.clone();
    required.body.data.mesh_required = true;
    let mut axes_only = base;
    axes_only.body.data.input = Some(ExternalBodyInput { orientation: BodyInputOrientation::YUpPositiveZ, units: BodyInputUnits::M });
    for (doc, capability, reason) in [
        (plain, "unsupported", "unsupported_material"),
        (ProductDocument::from_json(TERRY).unwrap(), "unsupported", "unsupported_material"),
        (typed, "unsupported", "unsupported_material"),
        (sleeve, "unsupported", "unsupported_garment_class"),
        (external, "requires_external_body", "external_body_required"),
        (required, "requires_external_body", "external_body_required"),
        (axes_only, "requires_external_body", "external_body_required"),
    ] {
        fs::write(&input, doc.to_json_pretty().unwrap()).unwrap();
        let result = export("export-product", &input, &missing, &[]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("no supported legacy export route"));
        let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(receipt["status"], "unsupported");
        assert_eq!(receipt["compiler_input"]["solver_input"], capability);
        assert_eq!(receipt["compiler_input"]["hosts"]["cli_product_document"], capability);
        assert!(receipt["compiler_input"]["diagnostics"].as_array().unwrap().iter().any(|d| d["code"] == reason));
        assert!(receipt.get("effective_recipe").is_none());
        assert!(!missing.exists());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn forbidden_overrides_and_existing_destinations_are_not_written() {
    let root = scratch("collision");
    let input = root.join("product.json");
    let encoded = ProductDocument::migrate_json("fixture", BLACK).unwrap().to_json_pretty().unwrap();
    fs::write(&input, &encoded).unwrap();
    let missing = root.join("missing");
    for options in [
        vec!["--body", "body.obj"], vec!["--body-axes", "auto"], vec!["--body-units", "m"],
        vec!["--recipe", "fallback.rsk.json"], vec!["--preset", "sheer_20d_black"],
        vec!["--industrial", "spec.json"], vec!["--specular-roughness", "NaN"],
        vec!["--resolution", "2048"], // frozen Optics V1 limits this to 1024
        vec!["--display-camera", "0.6,0.5,1.8,0,0.5,0.01"],
        vec!["--resolution", "256", "--resolution", "512"],
        vec!["--accessory-kit", "x", "--accessories", "y"],
    ] {
        let output = export("export-product", &input, &missing, &options);
        assert!(!output.status.success(), "{options:?}");
        assert!(!missing.exists(), "{options:?}");
    }
    let empty = root.join("empty");
    fs::create_dir(&empty).unwrap();
    let full = root.join("full");
    fs::create_dir(&full).unwrap();
    fs::write(full.join("keep"), b"untouched").unwrap();
    let file = root.join("file");
    fs::write(&file, b"original").unwrap();
    for out in [&empty, &full, &file, &input] {
        let result = export("export-product", &input, out, &[]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("Cannot reserve new output directory"));
    }
    #[cfg(unix)]
    {
        for (name, target) in [("link", &full), ("dangling", &missing)] {
            let link = root.join(name);
            std::os::unix::fs::symlink(target, &link).unwrap();
            assert!(!export("export-product", &input, &link, &[]).status.success());
            assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        }
    }
    assert!(!missing.exists());
    assert_eq!(fs::read_dir(empty).unwrap().count(), 0);
    assert_eq!(fs::read(full.join("keep")).unwrap(), b"untouched");
    assert_eq!(fs::read_dir(full).unwrap().count(), 1);
    assert_eq!(fs::read(file).unwrap(), b"original");
    assert_eq!(fs::read_to_string(input).unwrap(), encoded);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn strict_migration_preserves_metadata_and_rejects_unknown_recipe_fields() {
    let root = scratch("migration");
    let input = root.join("legacy.rsk.json");
    let mut fixture: Value = serde_json::from_str(BLACK).unwrap();
    fixture["name"] = json!("historical fixture");
    fixture["pose"]["use_cc0_mannequin"] = json!(false);
    fixture["industrial"]["filament_optics"] = json!(true);
    fs::write(&input, fixture.to_string()).unwrap();
    let migrate = |ns: &str| cli().args(["migrate-product", "--namespace", ns, "--recipe"])
        .arg(&input).output().unwrap();
    let bytes = require_success(migrate("catalog/history"));
    let doc = ProductDocument::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(doc.product.key.id, "catalog/history/product");
    assert_eq!(doc.product.data.name.as_deref(), Some("historical fixture"));
    assert!(!doc.body.data.use_cc0_mannequin);
    let Material::Legacy { retired_filament_optics, .. } = doc.material.data else {
        panic!("expected legacy provenance")
    };
    assert_eq!(retired_filament_optics, Some(true));
    for ns in ["", "bad namespace"] {
        assert!(!migrate(ns).status.success());
    }
    fixture["typo"] = json!(0);
    fs::write(&input, fixture.to_string()).unwrap();
    let invalid = migrate("catalog/history");
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    assert_eq!(fs::read_to_string(&input).unwrap(), fixture.to_string());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn external_body_binding_matches_legacy_export_and_records_the_consumed_bytes() {
    use sha2::{Digest, Sha256};

    let root = scratch("external");
    let mesh = root.join("private-body.obj");
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../reachin-body/assets/mannequins/cc0_female_lower.obj"
        ),
        &mesh,
    )
    .unwrap();
    let path = mesh.to_str().unwrap();
    let mut recipe = Recipe::from_json(BLACK).unwrap();
    recipe.body_mesh_required = true;
    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: BodyInputUnits::M,
    });
    let input = root.join("input.json");
    let doc = root.join("product.json");
    fs::write(&input, recipe.to_json_pretty().unwrap()).unwrap();
    let legacy = root.join("legacy");
    require_success(export(
        "export",
        &input,
        &legacy,
        &["--body", path, "--resolution", "256"],
    ));

    for authored in [false, true] {
        if authored {
            // Same path and geometry, different source bytes.
            let mut bytes = fs::read(&mesh).unwrap();
            bytes.extend_from_slice(b"\n# revised source\n");
            fs::write(&mesh, bytes).unwrap();
            recipe.body_mesh_path = Some(path.into());
        }
        let document = ProductDocument::from_recipe("fixture", recipe.clone()).unwrap();
        let encoded = document.to_json_pretty().unwrap();
        fs::write(&doc, &encoded).unwrap();
        let out = root.join(format!("product-{authored}"));
        let receipt = report(export(
            "export-product",
            &doc,
            &out,
            &["--external-body", path, "--resolution", "256"],
        ));
        assert_eq!(receipt["route"], "legacy_recipe_external_body");
        assert_eq!(
            receipt["compiler_input"]["solver_input"],
            "requires_external_body"
        );
        let digest: String = Sha256::digest(fs::read(&mesh).unwrap())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(receipt["external_body_sha256"], digest);
        assert!(!receipt.to_string().contains("private-body.obj"));
        assert_eq!(fs::read_to_string(&doc).unwrap(), encoded);
        identical_packages(&legacy, &out);
        let manifest: Value =
            serde_json::from_slice(&fs::read(out.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["body_mesh_source"], "external");
        let packaged =
            Recipe::from_json(&fs::read_to_string(out.join("recipe.rsk.json")).unwrap()).unwrap();
        assert_eq!(packaged.body_input, recipe.body_input);
        assert!(packaged.body_mesh_required && packaged.body_mesh_path.is_none());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn external_body_cannot_override_identity_or_bypass_validation() {
    let root = scratch("external-reject");
    let doc = root.join("product.json");
    let out = root.join("out");
    let mesh = root.join("bad.obj");
    let path = mesh.to_str().unwrap();
    let reject = |document: &ProductDocument, flags: &[&str], reason: &str| {
        fs::write(&doc, document.to_json_pretty().unwrap()).unwrap();
        let result = export("export-product", &doc, &out, flags);
        assert!(!result.status.success());
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(reason), "{stderr}");
        assert!(!out.exists());
    };
    let mut document = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    let flags = ["--external-body", path];
    reject(&document, &flags, "cannot replace a bundled body");
    document.body.data.mesh_path = Some("different.obj".into());
    reject(&document, &flags, "must match");
    document.body.data.mesh_path = Some(path.into());
    reject(&document, &flags, "existing file");
    reject(
        &document,
        &["--external-body", path, "--external-body", path],
        "Duplicate",
    );
    fs::write(&mesh, "no mesh").unwrap();
    reject(&document, &flags, "no vertices");
    document.product.data.garment_class = GarmentClass::Sleeve;
    reject(&document, &flags, "no supported legacy export route");
    fs::remove_dir_all(root).unwrap();
}
