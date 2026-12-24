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
