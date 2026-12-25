use reachin_core::{Recipe, industrial::IndustrialSpec};
use std::{fs, process::Command};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
}

#[test]
fn industrial_package_replay_and_invalid_input_before_write() {
    let root = std::env::temp_dir().join(format!(
        "reachin-spec-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let sample = include_str!("../../../docs/industrial-v1.json");
    let path = root.join("spec.json");
    let out = root.join("package");
    let export = || {
        cli()
            .args([
                "export",
                "--preset",
                "sheer_20d_black",
                "--resolution",
                "256",
                "--industrial",
            ])
            .arg(&path)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap()
    };
    fs::write(
        &path,
        sample.replace("\"filaments\": 24", "\"filaments\": 0"),
    )
    .unwrap();
    let invalid = export();
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("filaments"));
    assert!(!out.exists());
    fs::write(&path, sample).unwrap();
    let result = export();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let package = out.join("recipe.rsk.json");
    let manifest = fs::read_to_string(out.join("manifest.json")).unwrap();
    assert!(manifest.contains("lod0_rest_fit"));
    assert!(manifest.contains("finished_reference_denier"));
    let r = Recipe::from_json(&fs::read_to_string(&package).unwrap()).unwrap();
    assert_eq!(r.industrial, Some(IndustrialSpec::parse(sample).unwrap()));
    assert_eq!(
        r.textile,
        reachin_core::find_preset("sheer_20d_black")
            .unwrap()
            .textile
    );
    let validate = |flag, file: &std::path::Path| {
        cli()
            .args(["validate-industrial", flag])
            .arg(file)
            .output()
            .unwrap()
    };
    let saved = validate("--recipe", &package);
    let input = validate("--spec", &path);
    assert!(saved.status.success() && input.status.success());
    assert_eq!(saved.stdout, input.stdout);
    assert!(String::from_utf8_lossy(&saved.stdout).contains("0.83 DPF"));
    fs::remove_dir_all(root).unwrap();
}


#[test]
fn fresh_generation_is_reversible_without_rewriting_saved_recipes() {
    use std::path::{Path, PathBuf};
    let root = std::env::temp_dir().join(format!(
        "reachin-generation-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let export = |args: &[&str], out: &Path| {
        cli().args(args).arg("--out").arg(out).output().unwrap()
    };
    let saved = |path: &Path| {
        Recipe::from_json(&fs::read_to_string(path.join("recipe.rsk.json")).unwrap()).unwrap()
    };
    let files = |path: &Path| {
        let mut list = Vec::<PathBuf>::new();
        let mut pending = vec![path.to_owned()];
        while let Some(dir) = pending.pop() {
            for item in fs::read_dir(dir).unwrap() {
                let p = item.unwrap().path();
                if p.is_dir() { pending.push(p); } else { list.push(p.strip_prefix(path).unwrap().to_owned()); }
            }
        }
        list.sort();
        list.into_iter().map(|p| {
            let bytes = fs::read(path.join(&p)).unwrap();
            (p, bytes)
        }).collect::<Vec<_>>()
    };
    let check = |out: std::process::Output| {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let fresh = root.join("fresh");
    let legacy = root.join("legacy");
    check(export(&["export", "--preset", "sheer_20d_black", "--resolution", "256"], &fresh));
    check(export(&["export", "--preset", "sheer_20d_black", "--resolution", "256",
        "--preset-generation", "legacy"], &legacy));
    assert!(saved(&fresh).industrial.is_some());
    assert!(saved(&legacy).industrial.is_none());

    let mut old = saved(&fresh);
    old.industrial = None;
    assert_eq!(old, saved(&legacy));
    let old_path = root.join("old.rsk.json");
    fs::write(&old_path, old.to_json_pretty().unwrap()).unwrap();
    let replay = root.join("old-replay");
    check(export(&["export", "--recipe", old_path.to_str().unwrap()], &replay));
    assert_eq!(files(&legacy), files(&replay));

    let explicit = root.join("industrial");
    check(export(&["export", "--preset", "sheer_20d_black", "--resolution", "256",
        "--preset-generation", "industrial"], &explicit));
    assert_eq!(files(&fresh), files(&explicit));
    let fresh_recipe = fresh.join("recipe.rsk.json");
    let fresh_replay = root.join("fresh-replay");
    check(export(&["export", "--recipe", fresh_recipe.to_str().unwrap()], &fresh_replay));
    assert_eq!(files(&fresh), files(&fresh_replay));

    let spec = root.join("explicit-spec.json");
    fs::write(&spec, include_str!("../../../docs/industrial-v1.json")).unwrap();
    let override_dir = root.join("explicit-override");
    check(export(&["export", "--recipe", old_path.to_str().unwrap(), "--industrial", spec.to_str().unwrap()], &override_dir));
    assert_eq!(saved(&override_dir).industrial, Some(IndustrialSpec::parse(
        include_str!("../../../docs/industrial-v1.json")
    ).unwrap()));

    let existing = root.join("existing");
    let missing = root.join("missing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("keep"), b"unchanged").unwrap();
    for args in [
        vec!["export", "--recipe", old_path.to_str().unwrap(), "--preset-generation", "industrial"],
        vec!["export", "--industrial", spec.to_str().unwrap(), "--preset-generation", "legacy"],
        vec!["export", "--preset-generation", "bad"],
        vec!["export-all", "--preset-generation", "bad"],
        vec!["export", "--preset-generation", "industrial", "--preset-generation", "legacy"],
    ] {
        for out in [&existing, &missing] {
            assert!(!export(&args, out).status.success());
        }
    }
    assert!(!missing.exists());
    assert_eq!(fs::read(existing.join("keep")).unwrap(), b"unchanged");
    assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);

    let batch = root.join("legacy-all");
    check(export(&["export-all", "--resolution", "256", "--preset-generation", "legacy"], &batch));
    for preset in reachin_core::PRESETS {
        assert!(saved(&batch.join(preset.id)).industrial.is_none());
    }
    fs::remove_dir_all(root).unwrap();
}
