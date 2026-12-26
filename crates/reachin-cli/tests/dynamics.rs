use std::{fs, path::PathBuf, process::Command};

#[test]
fn dynamic_experiment_cli_emits_report_csv_and_keyframes() {
    let out = std::env::temp_dir().join(format!("reachin_dynamic_cli_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out);
    let spec = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/tension-v1.json");
    let status = Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .args([
            "dynamic-experiment",
            "--spec",
            spec.to_str().unwrap(),
            "--region",
            "ankle",
            "--dt",
            "0.0625",
            "--out",
            out.to_str().unwrap(),
        ])
        .status()
        .expect("run reachin-cli dynamic-experiment");
    assert!(status.success());

    for rel in [
        "report.json",
        "markers.csv",
        "keyframes/extend_stocking.obj",
        "keyframes/flex_peak_stocking.obj",
        "keyframes/hold_end_stocking.obj",
        "keyframes/return_end_stocking.obj",
        "keyframes/flex_peak_body.obj",
        "keyframes/flex_peak_kinematic_stocking.obj",
    ] {
        assert!(out.join(rel).exists(), "missing output {rel}");
    }

    let report = fs::read_to_string(out.join("report.json")).unwrap();
    assert!(report.contains("\"version\": 1"));
    assert!(report.contains("\"region\": \"ankle\""));
    assert!(report.contains("\"enabled\": false"));
    assert!(report.contains("\"kinematic_baseline\""));
    let parsed: reachin_core::dynamics::DynamicExperimentReport =
        serde_json::from_str(&report).unwrap();
    assert!(parsed.history_runs.is_empty());
    assert!(parsed.history_comparison.is_empty());
    assert!(!report.contains("history_comparison"));
    assert!(parsed.primary.enabled);
    assert!(parsed.primary.peak_max_slip_mm > 0.);
    for run in [&parsed.primary, &parsed.baseline] {
        assert_eq!(run.frames, 32);
        assert_eq!(run.keyframes.last().unwrap().time_sec, 2.);
        for keyframe in &run.keyframes {
            let contact = keyframe.surface_contact.expect("audited keyframe");
            for group in [contact.active_band, contact.transition, contact.pinned] {
                assert!(group.triangles > 0);
                assert!(group.body_surface_contacts <= group.triangles);
            }
        }
    }
    for (dynamic, baseline) in parsed
        .primary
        .keyframes
        .iter()
        .zip(&parsed.baseline.keyframes)
    {
        assert_eq!(dynamic.time_sec, baseline.time_sec);
        let dynamic = dynamic.surface_contact.unwrap();
        let baseline = baseline.surface_contact.unwrap();
        assert_eq!(
            dynamic.pinned, baseline.pinned,
            "pinned faces only follow skinning"
        );
        assert_eq!(dynamic.active_band.triangles, baseline.active_band.triangles);
        assert_eq!(dynamic.transition.triangles, baseline.transition.triangles);
    }
    let csv = fs::read_to_string(out.join("markers.csv")).unwrap();
    assert!(csv.starts_with("time_sec,phase,marker,slip_mm,"));
    assert!(csv.lines().count() > 20);

    let _ = fs::remove_dir_all(&out);
}

#[test]
fn dynamic_experiment_recipe_rejects_uncovered_region_without_outputs() {
    let root = std::env::temp_dir().join(format!(
        "reachin_dynamic_recipe_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir(&root).unwrap();

    let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
    recipe.silhouette.set_coverage_end(0.26);
    let input = root.join("short.rsk.json");
    fs::write(&input, recipe.to_json_pretty().unwrap()).unwrap();
    let out = root.join("experiment");
    let run = |region: &str| {
        Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
            .args(["dynamic-experiment", "--recipe"])
            .arg(&input)
            .args(["--region", region, "--dt", "0.0625", "--out"])
            .arg(&out)
            .output()
            .expect("run reachin-cli dynamic-experiment")
    };
    let unsupported = run("knee");
    assert!(!unsupported.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported.stderr)
            .contains("knee region has no free garment vertices"),
        "{}",
        String::from_utf8_lossy(&unsupported.stderr)
    );
    assert!(!out.exists());

    let supported = run("ankle");
    assert!(
        supported.status.success(),
        "{}",
        String::from_utf8_lossy(&supported.stderr)
    );
    let report: reachin_core::dynamics::DynamicExperimentReport =
        serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    assert!(report.primary.active_free_vertices > 0);
    assert!(
        report.primary.keyframes.iter().all(|frame| frame.surface_contact.is_some())
    );

    let _ = fs::remove_dir_all(&root);
}
