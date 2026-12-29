mod library;

use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use reachin_core::{
    product::ProductDocument,
    product_compiler::{Capability, Compilation, compile_product},
};
use reachin_export::{
    DisplayCamera, export_new_external_package, export_package_with_camera, validate_optics_v1_resolution,
};
use serde_json::json;

use super::{ExportOverrides, parse_common_flag};

pub(super) fn run(command: &str, args: &[String]) -> Result<(), String> {
    match command {
        "product-library" => library::run(args),
        "migrate-product" => migrate(args),
        "export-product" => export(args),
        _ => unreachable!("only product commands are dispatched here"),
    }
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn write_json(encoded: &str) -> Result<(), String> {
    writeln!(io::stdout().lock(), "{encoded}").map_err(|error| format!("write JSON: {error}"))
}

fn migrate(args: &[String]) -> Result<(), String> {
    let (mut path, mut namespace) = (None, None);
    for pair in args.chunks(2) {
        let [key, value] = pair else {
            return Err("Missing migrate-product argument value".into());
        };
        if value.starts_with("--") {
            return Err(format!("Missing value for {key}"));
        }
        match key.as_str() {
            "--recipe" if path.is_none() => path = Some(PathBuf::from(value)),
            "--namespace" if namespace.is_none() => namespace = Some(value),
            _ => return Err(format!("Unknown or duplicate migrate-product option {key}")),
        }
    }
    let path = path.ok_or("Missing --recipe <path.rsk.json>")?;
    let namespace = namespace.ok_or("Missing --namespace <id>")?;
    let document = ProductDocument::migrate_json(namespace, &read_text(&path)?)?;
    write_json(&document.to_json_pretty()?)
}

fn export(args: &[String]) -> Result<(), String> {
    let (mut path, mut out) = (None, None);
    let mut external_body = None;
    let mut overrides = ExportOverrides::default();
    let mut seen = HashSet::new();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        if !seen.insert(flag) {
            return Err(format!("Duplicate export-product option {flag}"));
        }
        match flag {
            "--document" | "--out" | "--external-body" => {
                let value = args
                    .get(i + 1)
                    .filter(|value| !value.starts_with("--"))
                    .ok_or_else(|| format!("Missing value for {flag}"))?;
                if flag == "--document" {
                    path = Some(PathBuf::from(value));
                } else if flag == "--external-body" {
                    external_body = Some(value);
                } else {
                    out = Some(PathBuf::from(value));
                }
                i += 2;
            }
            "--body" | "--body-axes" | "--body-units" => {
                return Err(format!("{flag} is not supported by export-product; use the ProductDocument body binding"));
            }
            _ if parse_common_flag(args, &mut i, &mut overrides)? => {}
            _ => return Err(format!("Unknown export-product option {flag}")),
        }
    }
    if overrides.accessory_kit.is_some() && overrides.accessories_file.is_some() {
        return Err("Use only one of --accessory-kit and --accessories".into());
    }

    let path = path.ok_or("Missing --document <product.json>")?;
    let out = out.ok_or("Missing --out <new-dir>")?;
    let document = ProductDocument::from_json(&read_text(&path)?)
        .map_err(|error| format!("Invalid ProductDocument: {error}"))?;
    let (mut recipe, compiler_input) = match compile_product(&document)? {
        Compilation::Legacy { recipe, report } => {
            if external_body.is_some() {
                return Err("--external-body cannot replace a bundled body".into());
            }
            (recipe, report)
        }
        Compilation::Unsupported(report)
            if report.solver_input == Capability::RequiresExternalBody && external_body.is_some() =>
        {
            // Only the missing external resource may be resolved here.
            // Keep the original compiler diagnostics and dependency domains.
            (Box::new(document.into_recipe()?), report)
        }
        Compilation::Unsupported(report) => {
            // Unsupported is valid authored data, not a fallback legacy export.
            write_json(&serde_json::to_string_pretty(&json!({
                "report_version": 1,
                "status": "unsupported",
                "compiler_input": report,
            })).map_err(|error| error.to_string())?)?;
            return Err("ProductDocument has no supported legacy export route".into());
        }
    };

    let original = recipe.clone();
    if let Some(path) = external_body {
        if recipe.body_mesh_path.as_ref().is_some_and(|authored| authored != path) {
            return Err("--external-body must match the ProductDocument mesh_path".into());
        }
        recipe.body_mesh_path = Some(path.clone());
    }
    overrides.apply(&mut recipe)?;
    validate_optics_v1_resolution(&recipe.export)?;
    let recipe_changed = recipe != original;
    let camera = overrides.display_camera.unwrap_or_default();

    // Reserve exactly one new directory. A file, symlink, or even empty
    // directory already at this path must not be used as an export destination.
    // Do not create unrelated missing parents or remove a failed export.
    let (report, body_digest) = if external_body.is_some() {
        let (report, digest) = export_new_external_package(&recipe, &out, camera)?;
        (report, Some(digest))
    } else {
        fs::create_dir(&out).map_err(|error| format!("Cannot reserve new output directory {}: {error}", out.display()))?;
        let report = export_package_with_camera(&recipe, &out, camera)
            .map_err(|error| format!("Export failed in newly reserved {}: {error}", out.display()))?;
        (report, None)
    };

    for warning in &report.topology_warnings {
        eprintln!("Topology warning: {warning}");
    }
    for warning in &report.tangent_warnings {
        eprintln!("Tangent warning: {warning}");
    }
    // Keep the compiler fingerprints attached to the authored input rather than
    // claiming they identify a normalized or overridden output. The unchanged
    // legacy package already contains the effective Recipe and display sidecar.
    let display_camera = recipe.export.display_scene.then(|| {
        let DisplayCamera { eye_m, target_m } = camera;
        json!({"eye_m": eye_m, "target_m": target_m})
    });
    let mut result = json!({
        "report_version": 1,
        "status": "exported",
        "route": "legacy_recipe",
        "compiler_input": compiler_input,
        "effective_recipe": "recipe.rsk.json",
        "effective_recipe_changed": recipe_changed,
        "display_camera": display_camera,
        "file_count": report.files.len(),
        "lod0_tris": report.lod0_tris,
        "lod0_quads": report.lod0_quads,
        "lod1_tris": report.lod1_tris,
        "lod2_tris": report.lod2_tris,
        "topology_warnings": report.topology_warnings,
        "tangent_warnings": report.tangent_warnings,
    });
    if let Some(digest) = body_digest {
        result["route"] = json!("legacy_recipe_external_body");
        result["external_body_sha256"] = json!(digest);
    }
    write_json(&serde_json::to_string_pretty(&result).map_err(|error| error.to_string())?)
}
