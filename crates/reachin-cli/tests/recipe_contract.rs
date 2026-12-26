use std::{
    fs,
    path::{Path, PathBuf},
    process::{self, Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

use reachin_core::{
    GarmentClass, PRESETS, PatternType, PresetCutDefaults, Recipe, SCHEMA_VERSION,
    create_design, find_preset,
};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
}

fn export_recipe(recipe: &Path, out: &Path) -> Output {
    cli()
        .args(["export", "--recipe"])
        .arg(recipe)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap()
}

fn relative_files(dir: &Path, root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(relative_files(&path, root));
        } else {
            files.push(path.strip_prefix(root).unwrap().to_path_buf());
        }
    }
    files.sort_unstable();
    files
}

#[test]
fn weighted_gltf_sheen_opt_in_replays_and_legacy_resets_without_writes_on_invalid_input() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let root = temp.join(format!("reachin-cli-sheen-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.optics_v1 = true;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let legacy_json = recipe.to_json_pretty().unwrap();
    assert!(!legacy_json.contains("gltf_weighted_sheen"));
    let input = root.join("input.rsk.json");
    fs::write(&input, &legacy_json).unwrap();
    let legacy = root.join("legacy");
    assert!(export_recipe(&input, &legacy).status.success());
    let explicit_false = legacy_json.replace(
        "\"export\": {",
        "\"export\": {\n    \"gltf_weighted_sheen\": false,",
    );
    assert_ne!(explicit_false, legacy_json);
    fs::write(&input, explicit_false).unwrap();
    let legacy_again = root.join("legacy-explicit");
    assert!(export_recipe(&input, &legacy_again).status.success());

    let weighted = root.join("weighted");
    let result = cli()
        .args(["export", "--recipe"])
        .arg(&input)
        .args(["--gltf-sheen", "weighted", "--out"])
        .arg(&weighted)
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let saved = weighted.join("recipe.rsk.json");
    let decoded = Recipe::from_json(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert!(decoded.export.gltf_weighted_sheen && decoded.export.optics_v1);
    let replay = root.join("weighted-replay");
    assert!(export_recipe(&saved, &replay).status.success());

    let reset = root.join("reset");
    let result = cli()
        .args(["export", "--recipe"])
        .arg(&saved)
        .args(["--gltf-sheen", "legacy", "--out"])
        .arg(&reset)
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));

    for (a, b) in [
        (&legacy, &legacy_again),
        (&weighted, &replay),
        (&legacy, &reset),
    ] {
        let files = relative_files(a, a);
        assert_eq!(files, relative_files(b, b));
        for file in files {
            assert_eq!(fs::read(a.join(&file)).unwrap(), fs::read(b.join(&file)).unwrap());
        }
    }

    let missing = root.join("missing");
    let existing = root.join("existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("keep"), b"unchanged").unwrap();
    for bad in ["1", "null", "\"weighted\""] {
        let invalid = legacy_json.replace(
            "\"export\": {",
            &format!("\"export\": {{\n    \"gltf_weighted_sheen\": {bad},"),
        );
        fs::write(&input, invalid).unwrap();
        for out in [&missing, &existing] {
            let result = export_recipe(&input, out);
            assert!(!result.status.success(), "invalid weighted sheen accepted");
            assert!(String::from_utf8_lossy(&result.stderr).contains("invalid type"));
        }
        assert!(!missing.exists());
        assert_eq!(fs::read(existing.join("keep")).unwrap(), b"unchanged");
        assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);
    }
    let result = cli()
        .args(["export", "--gltf-sheen", "invalid", "--out"])
        .arg(&missing)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!missing.exists());

    let resolved = root.canonicalize().unwrap();
    assert_eq!(resolved.parent(), Some(temp.as_path()));
    fs::remove_dir_all(resolved).unwrap();
}

#[test]
fn specular_roughness_flag_roundtrips_and_reset_restores_default_package() {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("reachin-cli-roughness-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.optics_v1 = true;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let input = root.join("input.rsk.json");
    fs::write(&input, recipe.to_json_pretty().unwrap()).unwrap();
    let auto = root.join("auto");
    assert!(export_recipe(&input, &auto).status.success());

    let export_with_roughness = |input: &Path, out: &Path, value: &str| {
        cli()
            .args(["export", "--recipe"]).arg(input)
            .args(["--specular-roughness", value, "--out"]).arg(out)
            .output().unwrap()
    };
    let manual = root.join("manual");
    let output = export_with_roughness(&input, &manual, "0");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let saved = manual.join("recipe.rsk.json");
    let effective = Recipe::from_json(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(effective.textile.specular_roughness_override, Some(0.0));
    let orm = Path::new("textures/ORM.png");
    assert_ne!(fs::read(auto.join(orm)).unwrap(), fs::read(manual.join(orm)).unwrap());

    let replay = root.join("replay");
    assert!(export_recipe(&saved, &replay).status.success());
    let reset = root.join("reset");
    assert!(export_with_roughness(&saved, &reset, "auto").status.success());
    for (a, b) in [(&auto, &reset), (&manual, &replay)] {
        let files = relative_files(a, a);
        assert_eq!(files, relative_files(b, b));
        for path in files {
            assert!(fs::read(a.join(&path)).unwrap() == fs::read(b.join(&path)).unwrap(), "{path:?}");
        }
    }

    let missing = root.join("missing");
    for bad in ["-0.01", "1.01", "1e999", "NaN", "inf", "bad"] {
        let output = export_with_roughness(&input, &missing, bad);
        assert!(!output.status.success(), "{bad}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("--specular-roughness"));
        assert!(!missing.exists());
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn independent_specular_weight_cli_keeps_other_saved_controls() {
    let root = std::env::temp_dir().join(format!("reachin-cli-spec-weight-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    recipe.textile.specular_roughness_override = Some(0.55);
    recipe.textile.coat_weight_override = Some(0.3);
    let input = root.join("input.rsk.json");
    fs::write(&input, recipe.to_json_pretty().unwrap()).unwrap();
    let auto = root.join("auto");
    assert!(export_recipe(&input, &auto).status.success());
    let manual = root.join("manual");
    let with_weight = |source: &Path, out: &Path, weight: &str| {
        cli().args(["export", "--recipe"]).arg(source)
            .args(["--specular-weight", weight, "--out"]).arg(out)
            .output().unwrap()
    };
    let result = with_weight(&input, &manual, "0");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let saved = manual.join("recipe.rsk.json");
    let mut loaded = Recipe::from_json(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(loaded.textile.specular_weight_override.take(), Some(0.0));
    assert_eq!(loaded, Recipe::from_json(&fs::read_to_string(auto.join("recipe.rsk.json")).unwrap()).unwrap());
    let reset = root.join("reset");
    assert!(with_weight(&saved, &reset, "auto").status.success());
    for file in relative_files(&auto, &auto) {
        assert!(fs::read(auto.join(&file)).unwrap() == fs::read(reset.join(&file)).unwrap(), "{file:?}");
    }
    let missing = root.join("missing");
    for invalid in ["-0.1", "1.1", "NaN", "Inf", "1e999"] {
        assert!(!with_weight(&input, &missing, invalid).status.success());
        assert!(!missing.exists());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn independent_coat_roughness_cli_keeps_other_saved_controls() {
    let root = std::env::temp_dir().join(format!("reachin-cli-coat-roughness-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    recipe.textile.specular_roughness_override = Some(0.55);
    recipe.textile.specular_weight_override = Some(0.4);
    recipe.textile.coat_weight_override = Some(0.3);
    let input = root.join("input.rsk.json");
    fs::write(&input, recipe.to_json_pretty().unwrap()).unwrap();
    let auto = root.join("auto");
    assert!(export_recipe(&input, &auto).status.success());
    let manual = root.join("manual");
    let with_roughness = |source: &Path, out: &Path, roughness: &str| {
        cli().args(["export", "--recipe"]).arg(source)
            .args(["--coat-roughness", roughness, "--out"]).arg(out)
            .output().unwrap()
    };
    let result = with_roughness(&input, &manual, "0");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let saved = manual.join("recipe.rsk.json");
    let mut loaded = Recipe::from_json(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(loaded.textile.coat_roughness_override.take(), Some(0.0));
    assert_eq!(loaded, Recipe::from_json(&fs::read_to_string(auto.join("recipe.rsk.json")).unwrap()).unwrap());
    let reset = root.join("reset");
    assert!(with_roughness(&saved, &reset, "auto").status.success());
    for file in relative_files(&auto, &auto) {
        assert!(fs::read(auto.join(&file)).unwrap() == fs::read(reset.join(&file)).unwrap(), "{file:?}");
    }
    let missing = root.join("missing");
    for invalid in ["-0.1", "1.1", "NaN", "Inf", "1e999"] {
        assert!(!with_roughness(&input, &missing, invalid).status.success());
        assert!(!missing.exists());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn independent_specular_anisotropy_cli_keeps_other_saved_controls() {
    let root = std::env::temp_dir().join(format!("reachin-cli-specular-anisotropy-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.export.optics_v1 = true;
    recipe.textile.specular_roughness_override = Some(0.55);
    recipe.textile.specular_weight_override = Some(0.4);
    recipe.textile.coat_weight_override = Some(0.3);
    recipe.textile.coat_roughness_override = Some(0.4);
    let input = root.join("input.rsk.json");
    fs::write(&input, recipe.to_json_pretty().unwrap()).unwrap();
    let auto = root.join("auto");
    assert!(export_recipe(&input, &auto).status.success());
    let manual = root.join("manual");
    let with_strength = |source: &Path, out: &Path, strength: &str| {
        cli().args(["export", "--recipe"]).arg(source)
            .args(["--specular-anisotropy", strength, "--out"]).arg(out)
            .output().unwrap()
    };
    let result = with_strength(&input, &manual, "0");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let saved = manual.join("recipe.rsk.json");
    let mut loaded = Recipe::from_json(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(loaded.textile.specular_anisotropy_override.take(), Some(0.0));
    assert_eq!(loaded, Recipe::from_json(&fs::read_to_string(auto.join("recipe.rsk.json")).unwrap()).unwrap());
    let reset = root.join("reset");
    assert!(with_strength(&saved, &reset, "auto").status.success());
    for file in relative_files(&auto, &auto) {
        assert!(fs::read(auto.join(&file)).unwrap() == fs::read(reset.join(&file)).unwrap(), "{file:?}");
    }
    let missing = root.join("missing");
    for invalid in ["-0.1", "1.1", "NaN", "Inf", "1e999"] {
        assert!(!with_strength(&input, &missing, invalid).status.success());
        assert!(!missing.exists());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn base_coat_override_roundtrips_and_resets_without_writes_on_invalid_input() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("reachin-cli-coat-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();

    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.export.optics_v1 = true;
    recipe.export.gltf_weighted_sheen = true;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let legacy_json = recipe.to_json_pretty().unwrap();
    let input = root.join("input.rsk.json");
    let auto = root.join("auto");
    fs::write(&input, &legacy_json).unwrap();
    assert!(export_recipe(&input, &auto).status.success());

    let with_coat = |value: &str| {
        legacy_json.replace(
            "\"textile\": {",
            &format!("\"textile\": {{\n    \"coat_weight_override\": {value},"),
        )
    };
    fs::write(&input, with_coat("null")).unwrap();
    let explicit_auto = root.join("explicit-auto");
    assert!(export_recipe(&input, &explicit_auto).status.success());

    let with_flag = |recipe: &Path, out: &Path, val: &str| {
        cli().args(["export", "--recipe"]).arg(recipe)
            .args(["--coat-weight", val, "--out"]).arg(out).output().unwrap()
    };
    let manual = root.join("manual");
    let output = with_flag(&input, &manual, "0");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let saved = manual.join("recipe.rsk.json");
    let loaded = Recipe::from_json(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(loaded.textile.coat_weight_override, Some(0.0));
    assert!(loaded.export.gltf_weighted_sheen && loaded.export.optics_v1);

    let replay = root.join("replay");
    assert!(export_recipe(&saved, &replay).status.success());
    let reset = root.join("reset");
    assert!(with_flag(&saved, &reset, "auto").status.success());
    for (a, b) in [(&auto, &explicit_auto), (&auto, &reset), (&manual, &replay)] {
        let files = relative_files(a, a);
        assert_eq!(files, relative_files(b, b));
        for path in files {
            assert_eq!(fs::read(a.join(&path)).unwrap(), fs::read(b.join(&path)).unwrap());
        }
    }

    let missing = root.join("missing");
    let existing = root.join("existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("keep"), b"unchanged").unwrap();
    for bad in ["-0.01", "1.01", "1e999", "\"0.5\"", "false", "[]"] {
        fs::write(&input, with_coat(bad)).unwrap();
        for out in [&missing, &existing] {
            assert!(!export_recipe(&input, out).status.success(), "{bad}");
        }
    }
    for bad in ["-0.01", "1.01", "NaN", "inf", "-inf", "1e999", "bad"] {
        for out in [&missing, &existing] {
            for action in ["export", "export-all"] {
                let result = cli().args([action, "--coat-weight", bad, "--out"])
                    .arg(out).output().unwrap();
                assert!(!result.status.success(), "{bad}");
                assert!(String::from_utf8_lossy(&result.stderr).contains("--coat-weight"));
            }
        }
    }
    assert!(!missing.exists());
    assert_eq!(fs::read(existing.join("keep")).unwrap(), b"unchanged");
    assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn fresh_bundled_presets_and_default_export_with_strict_topology() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let root = temp.join(format!("reachin-cli-bundled-defaults-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();

    let all = root.join("all");
    let result = cli()
        .args(["export-all", "--resolution", "256", "--strict-topology", "--out"])
        .arg(&all)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let default = root.join("default");
    let result = cli()
        .args(["export", "--resolution", "256", "--strict-topology", "--out"])
        .arg(&default)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    for (package, expected) in PRESETS
        .map(|preset| (
            all.join(preset.id),
            create_design(Some(preset.id), PresetCutDefaults::BundledCc0).unwrap()
        ))
        .into_iter()
        .chain(std::iter::once((
            default,
            create_design(None, PresetCutDefaults::BundledCc0).unwrap()
        )))
    {
        let saved = Recipe::from_json(
            &fs::read_to_string(package.join("recipe.rsk.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.silhouette, expected.silhouette);
        assert_eq!(saved.textile, expected.textile);
        assert_eq!(saved.industrial, expected.industrial);
        assert!(saved.export.require_style_topology);
        for lod in 0..3 {
            assert!(package.join(format!("stocking_lod{lod}.glb")).is_file());
        }
    }

    let resolved = root.canonicalize().unwrap();
    assert_eq!(resolved.parent(), Some(temp.as_path()));
    fs::remove_dir_all(resolved).unwrap();
}

#[test]
fn optics_v1_cli_snapshot_replays_without_a_flag() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let root = temp.join(format!("reachin-cli-optics-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();
    let original = root.join("with-flag");
    let output = cli()
        .args([
            "export",
            "--preset",
            "sheer_20d_black",
            "--resolution",
            "256",
            "--optics-v1",
            "--out",
        ])
        .arg(&original)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let recipe_path = original.join("recipe.rsk.json");
    let mut recipe = Recipe::from_json(&fs::read_to_string(&recipe_path).unwrap()).unwrap();
    assert!(recipe.export.optics_v1);
    // Exercise the exact recipe fields changed by the Studio controls, its
    // serialized recipe, and shared export entry point, without constructing a UI.
    let mut studio_selection = create_design(
        Some("sheer_20d_black"),
        PresetCutDefaults::BundledCc0,
    ).unwrap();
    assert!(!studio_selection.export.optics_v1);
    studio_selection.export.macro_resolution = 256;
    studio_selection.export.optics_v1 = true;
    studio_selection.sanitize();
    assert_eq!(studio_selection, recipe);
    let studio_saved = root.join("studio-selected.rsk.json");
    fs::write(&studio_saved, studio_selection.to_json_pretty().unwrap()).unwrap();
    let studio_loaded =
        Recipe::from_json(&fs::read_to_string(&studio_saved).unwrap()).unwrap();
    assert_eq!(studio_loaded, studio_selection);
    let shared_export = root.join("studio-export-path");
    reachin_export::export_package(&studio_loaded, &shared_export).unwrap();
    let replay_dir = root.join("without-flag");
    let replay = export_recipe(&studio_saved, &replay_dir);
    assert!(
        replay.status.success(),
        "{}",
        String::from_utf8_lossy(&replay.stderr)
    );
    let files = relative_files(&original, &original);
    assert!(files.contains(&Path::new("textures").join("OpticsV1.png")));
    assert_eq!(files, relative_files(&replay_dir, &replay_dir));
    assert_eq!(files, relative_files(&shared_export, &shared_export));
    for file in files {
        let expected = fs::read(original.join(&file)).unwrap();
        assert_eq!(
            expected,
            fs::read(replay_dir.join(&file)).unwrap(),
            "{file:?} changed on optics replay",
        );
        assert_eq!(
            expected,
            fs::read(shared_export.join(&file)).unwrap(),
            "{file:?} differs through Studio's shared export path",
        );
    }

    recipe.export.macro_resolution = 1025;
    let oversized = root.join("oversize");
    let oversized_recipe = root.join("oversize.rsk.json");
    fs::write(&oversized_recipe, recipe.to_json_pretty().unwrap()).unwrap();
    let invalid = export_recipe(&oversized_recipe, &oversized);
    assert!(!invalid.status.success() && !oversized.exists());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("1024"));

    let resolved = root.canonicalize().unwrap();
    assert_eq!(resolved.parent(), Some(temp.as_path()));
    fs::remove_dir_all(resolved).unwrap();
}

#[test]
fn recipe_replay_exports_only_supported_contracts() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let root = temp.join(format!("reachin-cli-replay-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();
    let preset_dir = root.join("preset");
    let valid = cli()
        .args([
            "export",
            "--preset",
            "sheer_20d_black",
            "--resolution",
            "256",
            "--out",
        ])
        .arg(&preset_dir)
        .output()
        .unwrap();
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    let replay_dir = root.join("replay");
    let recipe_path = preset_dir.join("recipe.rsk.json");
    let replay = export_recipe(&recipe_path, &replay_dir);
    assert!(
        replay.status.success(),
        "{}",
        String::from_utf8_lossy(&replay.stderr)
    );
    let files = relative_files(&preset_dir, &preset_dir);
    assert!(files.contains(&PathBuf::from("stocking_lod0.glb")));
    assert_eq!(files, relative_files(&replay_dir, &replay_dir));
    for file in files {
        assert_eq!(
            fs::read(preset_dir.join(&file)).unwrap(),
            fs::read(replay_dir.join(&file)).unwrap(),
            "{file:?} changed on replay",
        );
    }

    let recipe = Recipe::from_json(&fs::read_to_string(recipe_path).unwrap()).unwrap();
    let invalid_path = root.join("invalid.rsk.json");
    let missing_out = root.join("missing");
    let existing_out = root.join("existing");
    fs::create_dir_all(existing_out.join("textures")).unwrap();
    let sentinels: [(&str, &[u8]); 3] = [
        ("keep.txt", b"keep me"),
        ("manifest.json", b"previous manifest"),
        ("textures/BaseColor.png", b"previous texture"),
    ];
    for (path, bytes) in sentinels {
        fs::write(existing_out.join(path), bytes).unwrap();
    }
    let existing_files = relative_files(&existing_out, &existing_out);
    let assert_rejected = |invalid: &Recipe, expected: &[&str]| {
        fs::write(&invalid_path, invalid.to_json_pretty().unwrap()).unwrap();
        for out in [&missing_out, &existing_out] {
            let rejected = export_recipe(&invalid_path, out);
            let error = String::from_utf8_lossy(&rejected.stderr);
            assert!(!rejected.status.success(), "{error}");
            for &phrase in expected {
                assert!(error.contains(phrase), "missing {phrase:?} in {error}");
            }
        }
        assert!(!missing_out.exists());
        assert_eq!(existing_files, relative_files(&existing_out, &existing_out));
        for (path, bytes) in sentinels {
            assert_eq!(fs::read(existing_out.join(path)).unwrap(), bytes);
        }
    };

    let mut wrong_schema = recipe.clone();
    wrong_schema.schema_version = "99.0.0".into();
    assert_rejected(&wrong_schema, &["schema_version", "99.0.0", SCHEMA_VERSION]);

    for garment in [
        GarmentClass::Sleeve,
        GarmentClass::Glove,
        GarmentClass::Bodysuit,
        GarmentClass::Strap,
    ] {
        let mut unsupported = recipe.clone();
        unsupported.garment_class = garment;
        assert_rejected(
            &unsupported,
            &["garment_class", &format!("{garment:?}"), "stocking"],
        );
    }
    let resolved = root.canonicalize().unwrap();
    assert_eq!(resolved.parent(), Some(temp.as_path()));
    fs::remove_dir_all(resolved).unwrap();
}

#[test]
fn fit_style_optics_flags_compose_and_replay_without_overwriting_on_error() {
    use reachin_core::{ExportFitBasis, find_preset};

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let root = temp.join(format!("reachin-cli-joint-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();

    let mut design = find_preset("sheer_20d_black").unwrap();
    design.silhouette.s_end = 0.62;
    design.export.macro_resolution = 256;
    design.export.micro_resolution = 64;
    let design_path = root.join("design.rsk.json");
    fs::write(&design_path, design.to_json_pretty().unwrap()).unwrap();

    let target = root.join("target");
    let output = cli()
        .args(["export", "--recipe"])
        .arg(&design_path)
        .args([
            "--fit-basis",
            "target-neutral",
            "--strict-topology",
            "--optics-v1",
            "--out",
        ])
        .arg(&target)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let target_recipe = target.join("recipe.rsk.json");
    let saved = Recipe::from_json(&fs::read_to_string(&target_recipe).unwrap()).unwrap();
    assert_eq!(saved.export.fit_basis, ExportFitBasis::TargetNeutral);
    assert!(saved.export.require_style_topology && saved.export.optics_v1);
    assert_eq!(
        saved.silhouette.thigh_squish,
        design.silhouette.thigh_squish
    );

    let expected_files = relative_files(&target, &target);
    assert!(expected_files.contains(&Path::new("textures").join("OpticsV1.png")));
    let assert_same_package = |other: &Path, include_snapshots: bool| {
        assert_eq!(expected_files, relative_files(other, other));
        for file in &expected_files {
            if !include_snapshots
                && (file == Path::new("manifest.json") || file == Path::new("recipe.rsk.json"))
            {
                continue;
            }
            assert_eq!(
                fs::read(target.join(file)).unwrap(),
                fs::read(other.join(file)).unwrap(),
                "{file:?}"
            );
        }
    };
    let replay = root.join("replay");
    let output = export_recipe(&target_recipe, &replay);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_same_package(&replay, true);

    let mut manual_zero = saved.clone();
    manual_zero.export.fit_basis = ExportFitBasis::PreviewShape;
    manual_zero.silhouette.thigh_squish = 0.0;
    let manual_path = root.join("manual.rsk.json");
    fs::write(&manual_path, manual_zero.to_json_pretty().unwrap()).unwrap();
    let manual = root.join("manual");
    let output = export_recipe(&manual_path, &manual);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_same_package(&manual, false);

    let invalid_path = root.join("invalid.rsk.json");
    let missing = root.join("missing");
    let mut bad_cut = saved.clone();
    bad_cut.silhouette.s_end = 0.78;
    for (invalid, message) in [
        (bad_cut, "Style topology mismatch"),
        (
            {
                let mut oversized = saved;
                oversized.export.macro_resolution = 2048;
                oversized
            },
            "Optics V1",
        ),
    ] {
        fs::write(&invalid_path, invalid.to_json_pretty().unwrap()).unwrap();
        for out in [&missing, &target] {
            let rejected = export_recipe(&invalid_path, out);
            let error = String::from_utf8_lossy(&rejected.stderr);
            assert!(
                !rejected.status.success() && error.contains(message),
                "{error}"
            );
        }
        assert!(!missing.exists());
        assert_same_package(&replay, true);
    }

    let resolved = root.canonicalize().unwrap();
    assert_eq!(resolved.parent(), Some(temp.as_path()));
    fs::remove_dir_all(resolved).unwrap();
}

#[test]
fn explicit_legacy_decoration_survives_cli_export_and_replay() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let root = temp.join(format!("reachin-cli-legacy-{}-{nonce}", process::id()));
    fs::create_dir(&root).unwrap();

    let fixture = include_str!("fixtures/explicit-legacy-decoration.rsk.json");
    let original_recipe = Recipe::from_json(fixture).unwrap();
    assert!(original_recipe.silhouette.lace_welt);
    assert!(original_recipe.silhouette.back_seam);
    assert_eq!(original_recipe.textile.pattern, PatternType::TopStripes);
    assert_eq!(original_recipe.textile.pattern_color, Some([0.8, 0.3, 0.1]));
    assert_eq!(original_recipe.textile.damage_runs, 0.42);

    let input = root.join("legacy.rsk.json");
    fs::write(&input, fixture).unwrap();
    let decorated_dir = root.join("decorated");
    let decorated = export_recipe(&input, &decorated_dir);
    assert!(
        decorated.status.success(),
        "{}",
        String::from_utf8_lossy(&decorated.stderr)
    );
    let saved = decorated_dir.join("recipe.rsk.json");
    let exported = Recipe::from_json(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(original_recipe, exported);

    let replay_dir = root.join("replay");
    let replay = export_recipe(&saved, &replay_dir);
    assert!(
        replay.status.success(),
        "{}",
        String::from_utf8_lossy(&replay.stderr)
    );
    let files = relative_files(&decorated_dir, &decorated_dir);
    assert_eq!(files, relative_files(&replay_dir, &replay_dir));
    for file in files {
        assert_eq!(
            fs::read(decorated_dir.join(&file)).unwrap(),
            fs::read(replay_dir.join(&file)).unwrap(),
            "{file:?} changed on legacy decoration replay",
        );
    }

    let mut neutral = exported;
    neutral.clear_legacy_decoration();
    let neutral_path = root.join("neutral.rsk.json");
    fs::write(&neutral_path, neutral.to_json_pretty().unwrap()).unwrap();
    let neutral_dir = root.join("neutral");
    let stripped = export_recipe(&neutral_path, &neutral_dir);
    assert!(
        stripped.status.success(),
        "{}",
        String::from_utf8_lossy(&stripped.stderr)
    );
    assert_eq!(
        fs::read(decorated_dir.join("stocking_subd.obj")).unwrap(),
        fs::read(neutral_dir.join("stocking_subd.obj")).unwrap(),
        "clearing decoration changed the mesh",
    );
    for texture in ["BaseColor.png", "DenierStretchAlpha.png"] {
        assert_ne!(
            fs::read(decorated_dir.join("textures").join(texture)).unwrap(),
            fs::read(neutral_dir.join("textures").join(texture)).unwrap(),
            "legacy decoration did not affect {texture}",
        );
    }

    let resolved = root.canonicalize().unwrap();
    assert_eq!(resolved.parent(), Some(temp.as_path()));
    fs::remove_dir_all(resolved).unwrap();
}
