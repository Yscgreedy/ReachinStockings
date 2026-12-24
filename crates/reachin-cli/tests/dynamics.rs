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
    assert!(parsed.primary.enabled);
    assert!(parsed.primary.peak_max_slip_mm > 0.);
    for run in [&parsed.primary, &parsed.baseline] {
        assert_eq!(run.frames, 32);
        assert_eq!(run.keyframes.last().unwrap().time_sec, 2.);
    }
    let csv = fs::read_to_string(out.join("markers.csv")).unwrap();
    assert!(csv.starts_with("time_sec,phase,marker,slip_mm,"));
    assert!(csv.lines().count() > 20);

    let _ = fs::remove_dir_all(&out);
}
