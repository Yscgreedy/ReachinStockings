use reachin_core::{Recipe, industrial::IndustrialSpec};
use reachin_export::glb_material::{MaterialDelivery, read_glb_materials};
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
    let sample = include_str!("../../../../docs/industrial-v1.json");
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
    // The sidecar holds the full authored specification; standalone GLB carries
    // the compiled material and a portable industrial summary, not a recipe.
    let glb = fs::read(out.join("stocking_lod0.glb")).unwrap();
    let materials = read_glb_materials(&glb).unwrap();
    let MaterialDelivery::Embedded(material) = &materials[0] else {
        panic!("expected embedded industrial material summary");
    };
    let embedded = &material.metadata["industrial"];
    assert_eq!(embedded["fabric_source"], "nominal");
    assert_eq!(embedded["covering"], "SCY");
    assert_eq!(embedded["wales_per_cm"], serde_json::json!(r.industrial.wales_per_cm));
    let derived = &embedded["derived"];
    for (field, expected) in [
        ("outer_dpf", f64::from(r.industrial.outer_dpf().unwrap())),
        ("machine_gauge", r.industrial.machine_gauge().unwrap()),
    ] {
        assert!((derived[field].as_f64().unwrap() - expected).abs() < 1e-12);
    }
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
fn industrial_validation_reports_authored_process_and_provenance() {
    use reachin_core::{
        WeaveType,
        covered::{DcyProcess, Hand},
        industrial::{Covering, Source, Unit},
    };

    let root = std::env::temp_dir().join(format!(
        "reachin-process-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let spec_path = root.join("input.json");
    let inspect = |spec: &IndustrialSpec| {
        let bytes = serde_json::to_vec(spec).unwrap();
        fs::write(&spec_path, &bytes).unwrap();
        let out = cli()
            .args(["validate-industrial", "--spec"])
            .arg(&spec_path)
            .output()
            .unwrap();
        assert_eq!(fs::read(&spec_path).unwrap(), bytes);
        out
    };
    let report = |spec: &IndustrialSpec| {
        let out = inspect(spec);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };

    let sample = IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap();
    let coarse = {
        let mut spec = sample.clone();
        spec.components[1].filaments = 7;
        spec.components[1].linear_density = Unit::D.convert(20.0, Unit::Dtex);
        spec.components[1].unit = Unit::Dtex;
        spec
    };
    let text = report(&coarse);
    assert!(text.contains("relaxed fabric source: Nominal"));
    assert!(text.contains("20.00 D · 22.22 dtex · 2.86 DPF"));
    assert!(text.contains("SCY Z, draft 3x, 1800 turns/m"));
    assert!(text.contains("Modeled layer 1 pitch at 1x: 0.5556 mm"));
    assert!(text.contains("Modeled finished density (estimate)"));
    assert!(text.contains("Machine needles: 400"));
    assert!(text.contains("Machine cylinder: 4 in"));
    assert!(text.contains("Machine gauge 31.83 needles/in"));

    let mut doubled = sample.clone();
    doubled.covering = Covering::DCY;
    doubled.fabric_source = Source::Measured; // Only a parser-label control, not a measured fixture.
    doubled.scy = None;
    doubled.components.push(sample.components[1].clone());
    doubled.dcy = Some(DcyProcess {
        draft: 3.0,
        inner_turns_per_m: 1200.0,
        inner_hand: Hand::S,
        outer_turns_per_m: 2000.0,
        outer_hand: Hand::Z,
        reference_mm: 5.0,
        core_kg_m3: 1200.0,
        inner_kg_m3: 1140.0,
        outer_kg_m3: 1140.0,
    });
    let text = report(&doubled);
    assert!(text.contains("relaxed fabric source: Measured"));
    assert!(text.contains("DCY inner S 1200 turns/m, outer Z 2000 turns/m"));
    assert!(text.contains("Modeled layer 1 pitch at 1x: 0.8333 mm"));
    assert!(text.contains("Modeled layer 2 pitch at 1x: 0.5000 mm"));
    assert!(!text.contains("SCY"));

    let air = IndustrialSpec::for_weave_default(WeaveType::OpaqueVelvet);
    let text = report(&air);
    assert!(text.contains("ACY 120 nips/m, entangle factor 0.55"));
    assert!(text.contains("Modeled finished density (estimate)"));
    assert!(!text.contains("SCY") && !text.contains("turns/m") && !text.contains("pitch"));

    let mut plain = IndustrialSpec::for_weave_default(WeaveType::MicroRib);
    plain.needle_count = Some(400);
    let text = report(&plain);
    assert!(text.contains("Industrial V1 · Plain"));
    assert!(text.contains("Machine needles: 400"));
    assert!(!text.contains("Machine gauge") && !text.contains("Model"));
    plain.needle_count = None;
    plain.cylinder_diameter_in = Some(4.5);
    let text = report(&plain);
    assert!(text.contains("Machine cylinder: 4.5 in"));
    assert!(!text.contains("Machine gauge") && !text.contains("Machine needles"));

    let mut absent = sample.clone();
    absent.scy = None;
    let text = report(&absent);
    assert!(text.contains("No authored SCY process; no bundle estimate."));
    assert!(!text.contains("Modeled"));

    doubled.scy = sample.scy;
    let invalid = inspect(&doubled);
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("scy requires SCY covering"));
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

    let batch = root.join("all");
    let (fresh_recipe, ()) = std::thread::scope(|scope| {
        let batch_handle = scope.spawn(|| {
            check(export(&["export-all", "--resolution", "256"], &batch));
        });
        let fresh = root.join("fresh");
        check(export(
            &["export", "--preset", "sheer_20d_black", "--resolution", "256"],
            &fresh,
        ));
        let fresh_recipe = saved(&fresh);
        assert!(fresh_recipe.industrial.tension.as_ref().is_some_and(|t| t.contact));
        assert!(reachin_core::strain::Reference::from_recipe(&fresh_recipe).is_some());

        let fresh_replay = root.join("fresh-replay");
        check(export(
            &["export", "--recipe", fresh.join("recipe.rsk.json").to_str().unwrap()],
            &fresh_replay,
        ));
        assert_eq!(files(&fresh), files(&fresh_replay));

        let spec = root.join("explicit-spec.json");
        fs::write(&spec, include_str!("../../../../docs/industrial-v1.json")).unwrap();
        let override_dir = root.join("explicit-override");
        check(export(
            &[
                "export",
                "--recipe",
                fresh.join("recipe.rsk.json").to_str().unwrap(),
                "--industrial",
                spec.to_str().unwrap(),
            ],
            &override_dir,
        ));
        assert_eq!(
            saved(&override_dir).industrial,
            IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap()
        );
        (fresh_recipe, batch_handle.join().unwrap())
    });
    let _ = fresh_recipe;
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
    let original = IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json")).unwrap();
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

    let mut recipe = Recipe {
        industrial: original,
        ..Recipe::default()
    };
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
