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
    assert_eq!(r.industrial, IndustrialSpec::parse(sample).unwrap());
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
fn all_presets_export_and_replay_with_unified_industrial_model() {
    use std::path::{Path, PathBuf};
    let root = std::env::temp_dir().join(format!(
        "reachin-unified-{}-{}",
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
    check(export(&["export", "--preset", "sheer_20d_black", "--resolution", "256"], &fresh));
    let fresh_recipe = saved(&fresh);
    assert!(fresh_recipe.industrial.tension.as_ref().is_some_and(|t| t.contact));
    assert!(reachin_core::strain::Reference::from_recipe(&fresh_recipe).is_some());

    let fresh_replay = root.join("fresh-replay");
    check(export(&["export", "--recipe", fresh.join("recipe.rsk.json").to_str().unwrap()], &fresh_replay));
    assert_eq!(files(&fresh), files(&fresh_replay));

    let spec = root.join("explicit-spec.json");
    fs::write(&spec, include_str!("../../../docs/industrial-v1.json")).unwrap();
    let override_dir = root.join("explicit-override");
    check(export(&["export", "--recipe", fresh.join("recipe.rsk.json").to_str().unwrap(), "--industrial", spec.to_str().unwrap()], &override_dir));
    assert_eq!(
        saved(&override_dir).industrial,
        IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap()
    );

    let batch = root.join("all");
    check(export(&["export-all", "--resolution", "256"], &batch));
    for preset in reachin_core::PRESETS {
        let r = saved(&batch.join(preset.id));
        assert!(
            reachin_core::strain::Reference::from_recipe(&r).is_some(),
            "preset {} missing valid industrial strain reference",
            preset.id
        );
        assert!(
            r.industrial.tension.as_ref().is_some_and(|t| t.contact),
            "preset {} missing default tension + contact",
            preset.id
        );
    }

    let missing = root.join("missing");
    assert!(!export(&["export", "--preset-generation", "legacy"], &missing).status.success());
    assert!(!missing.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn industrial_coupon_matches_effective_profile_and_preserves_measured_controls() {
    use reachin_core::industrial::Source;

    let root = std::env::temp_dir().join(format!(
        "reachin-coupon-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let path = root.join("coupon.json");
    let original = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
    let mut dense = original.clone();
    dense.wales_per_cm *= 2.;
    let mut measured = dense.clone();
    measured.fabric_source = Source::Measured;

    let inspect = |spec: &IndustrialSpec| {
        let json = serde_json::to_vec(spec).unwrap();
        fs::write(&path, &json).unwrap();
        let mut command = cli();
        command.args(["validate-industrial", "--spec"]).arg(&path);
        let text = command.output().unwrap();
        assert!(text.status.success());
        let profile = spec.effective_tension_profile().unwrap();
        let [u, v] = profile.table().unwrap().loads([1.5; 2]);
        assert!(String::from_utf8_lossy(&text.stdout).contains(&format!("hoop {u:.2} N/m, axial {v:.2} N/m")));
        let out = command.arg("--coupon-json").output().unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, command.output().unwrap().stdout);
        assert_eq!(fs::read(&path).unwrap(), json);
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let nominal = inspect(&original);
    let denser = inspect(&dense);
    let measured = inspect(&measured);
    assert_eq!(nominal["kind"], "synthetic_constitutive_diagnostic");
    assert_eq!(measured["fabric_source_label"], "measured");
    assert_eq!(measured["effective_stiffness_scale"], measured["authored_stiffness_scale"]);
    let hoop_biaxial = |report: &serde_json::Value| {
        report["tabulated_cases"][3]["resultants_n_per_m"][0].as_f64().unwrap()
    };
    assert!(hoop_biaxial(&denser) > hoop_biaxial(&nominal));
    assert!(hoop_biaxial(&denser) > hoop_biaxial(&measured));
    let cases = measured["tabulated_cases"].as_array().unwrap();
    assert_eq!(cases[0]["resultants_n_per_m"], serde_json::json!([0., 0., 0.]));
    assert_eq!(cases[4]["resultants_n_per_m"], serde_json::json!([0., 0., 1.]));
    assert_eq!(cases[5]["resultants_n_per_m"], serde_json::json!([0., 0., -1.]));

    for (axis, factor) in [("hoop", 1.), ("axial", 1.5)] {
        let samples = measured["coupon_history"][axis]["samples"].as_array().unwrap();
        let force = |i: usize| samples[i]["force_n"].as_f64().unwrap();
        assert!((force(2) - 2.25 * factor).abs() < 1e-9);
        assert_eq!(force(3), force(2));
        assert!(force(4) < force(1));
        assert_eq!(force(5), 0.);
        assert_eq!(force(6), force(1));
        assert!((samples[2]["resultant_n_per_m"].as_f64().unwrap() - 45. * factor).abs() < 1e-9);
    }

    let mut recipe = Recipe::default();
    recipe.industrial = original;
    let recipe_path = root.join("test.rsk.json");
    fs::write(&recipe_path, recipe.to_json_pretty().unwrap()).unwrap();
    let out = cli().args(["validate-industrial", "--recipe"])
        .arg(&recipe_path).arg("--coupon-json").output().unwrap();
    assert!(out.status.success());
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap(), nominal);

    recipe.industrial.tension = None;
    fs::write(&recipe_path, recipe.to_json_pretty().unwrap()).unwrap();
    let invalid = cli().args(["validate-industrial", "--recipe"])
        .arg(&recipe_path).arg("--coupon-json").output().unwrap();
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("no tension profile"));
    fs::remove_dir_all(root).unwrap();
}
