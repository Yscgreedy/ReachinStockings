use std::{fs, path::PathBuf, process::Command};

use serde_json::Value;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "reachin_adaptive_refinement_cli_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
}

#[test]
fn default_4x_contact_reconstruct_writes_valid_reports() {
    let out = temp_dir("default_4x");
    let output = cli()
        .args([
            "adaptive-refinement",
            "--out",
            out.to_str().unwrap(),
            "--budget",
            "4x",
            "--max-level",
            "2",
            "--contact-reconstruct",
        ])
        .output()
        .expect("run reachin-cli adaptive-refinement");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report_path = out.join("comparison_report.json");
    let map_path = out.join("error_map.json");
    assert!(report_path.exists(), "missing comparison_report.json");
    assert!(map_path.exists(), "missing error_map.json");

    let report: Value = serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    let error_map: Value = serde_json::from_str(&fs::read_to_string(&map_path).unwrap()).unwrap();

    assert_eq!(error_map["used_contact_input"], true);
    assert_eq!(error_map["used_strain_input"], true);
    assert!(error_map["face_count"].as_u64().unwrap() > 0);
    assert_eq!(
        error_map["faces"].as_array().unwrap().len(),
        error_map["face_count"].as_u64().unwrap() as usize
    );

    let variants = report["variants"].as_array().unwrap();
    let uniform = variants
        .iter()
        .find(|v| v["name"] == "uniform_linear")
        .expect("uniform_linear variant");
    let adaptive = variants
        .iter()
        .find(|v| v["name"] == "adaptive_contact_reconstruct")
        .expect("adaptive_contact_reconstruct variant");

    assert!(
        adaptive["triangles"].as_u64().unwrap() <= uniform["triangles"].as_u64().unwrap(),
        "adaptive {} > uniform {}",
        adaptive["triangles"],
        uniform["triangles"]
    );
    assert_eq!(adaptive["nonmanifold_edges"], 0);
    assert_eq!(adaptive["t_junction_count"], 0);
    assert_eq!(uniform["t_junction_count"], 0);
    assert!(
        adaptive["budget_report"]["level_face_counts"][2]
            .as_u64()
            .unwrap()
            > 0,
        "expected non-uniform level 2 faces at 4x budget: {}",
        adaptive["budget_report"]
    );
    assert!(
        adaptive["budget_report"]["green_transition_faces"]
            .as_u64()
            .unwrap()
            > 0,
        "expected red/green transition faces at 4x budget: {}",
        adaptive["budget_report"]
    );
    assert!(!adaptive["regions"].as_array().unwrap().is_empty());

    // Re-running against an existing --out directory must fail closed.
    let rerun = cli()
        .args(["adaptive-refinement", "--out", out.to_str().unwrap()])
        .output()
        .expect("rerun reachin-cli adaptive-refinement");
    assert!(!rerun.status.success());

    let _ = fs::remove_dir_all(&out);
}

#[test]
fn geometry_only_disables_strain_input() {
    let out = temp_dir("geom_only");
    let output = cli()
        .args([
            "adaptive-refinement",
            "--out",
            out.to_str().unwrap(),
            "--geometry-only",
            "--budget",
            "4x",
        ])
        .output()
        .expect("run reachin-cli adaptive-refinement --geometry-only");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let error_map: Value =
        serde_json::from_str(&fs::read_to_string(out.join("error_map.json")).unwrap()).unwrap();
    assert_eq!(error_map["used_strain_input"], false);
    assert_eq!(error_map["weights"]["strain"], 0.0);

    let _ = fs::remove_dir_all(&out);
}

#[test]
fn negative_controls_fail_closed() {
    let out = temp_dir("neg");

    let missing_out = cli()
        .args(["adaptive-refinement", "--budget", "4x"])
        .output()
        .unwrap();
    assert!(!missing_out.status.success());

    let unknown_flag = cli()
        .args([
            "adaptive-refinement",
            "--out",
            out.to_str().unwrap(),
            "--bogus-flag",
        ])
        .output()
        .unwrap();
    assert!(!unknown_flag.status.success());

    let neg_weight = cli()
        .args([
            "adaptive-refinement",
            "--out",
            out.to_str().unwrap(),
            "--curvature-weight",
            "-0.5",
        ])
        .output()
        .unwrap();
    assert!(!neg_weight.status.success());

    let nan_weight = cli()
        .args([
            "adaptive-refinement",
            "--out",
            out.to_str().unwrap(),
            "--contact-weight",
            "NaN",
        ])
        .output()
        .unwrap();
    assert!(!nan_weight.status.success());

    let bad_budget = cli()
        .args([
            "adaptive-refinement",
            "--out",
            out.to_str().unwrap(),
            "--budget",
            "3x",
        ])
        .output()
        .unwrap();
    assert!(!bad_budget.status.success());

    let bad_level = cli()
        .args([
            "adaptive-refinement",
            "--out",
            out.to_str().unwrap(),
            "--max-level",
            "4",
        ])
        .output()
        .unwrap();
    assert!(!bad_level.status.success());

    assert!(!out.exists(), "failed runs must not create --out");
}
