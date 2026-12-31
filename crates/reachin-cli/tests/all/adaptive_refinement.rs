use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};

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

fn variant_names(report: &Value) -> Vec<&str> {
    report["variants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| variant["name"].as_str().unwrap())
        .collect()
}

fn assert_linear_variants(report: &Value) {
    assert_eq!(
        variant_names(report),
        [
            "coarse_1x",
            "uniform_linear",
            "adaptive_linear",
            "adaptive_geometry_only"
        ]
    );
    for variant in report["variants"].as_array().unwrap() {
        assert_eq!(variant["reconstruct_ms"], 0.0, "{variant}");
    }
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

    assert_eq!(
        variant_names(&report),
        [
            "coarse_1x",
            "uniform_linear",
            "uniform_contact_reconstruct",
            "adaptive_linear",
            "adaptive_contact_reconstruct",
            "adaptive_geometry_only"
        ]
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

    // These comparisons use the same coarse face positions and weights even
    // though the variants emit different triangles.
    let coarse = &variants[0]["common_source"];
    let coarse_triangles = report["coarse_triangles"].as_u64().unwrap();
    assert_eq!(coarse["probe_count"], 3 * coarse_triangles);
    let base_rms = coarse["body_distance_rms_mm"].as_f64().unwrap();
    for variant in variants {
        let common = &variant["common_source"];
        assert_eq!(common["probe_count"], coarse["probe_count"]);
        assert_eq!(common["source_area_m2"], coarse["source_area_m2"]);
        assert!(common["body_distance_rms_mm"].as_f64().unwrap().is_finite());
        assert!(
            common["body_normal_probe_count"].as_u64().unwrap() <= 3 * coarse_triangles
        );
        assert!(
            common["local_side_probe_count"].as_u64().unwrap() <= 3 * coarse_triangles
        );
        if variant["reconstruct_ms"] == 0.0 {
            assert!(
                (common["body_distance_rms_mm"].as_f64().unwrap() - base_rms).abs() < 0.001
            );
            assert!(common["source_displacement_rms_mm"].as_f64().unwrap() < 0.001);
        }
    }

    // Re-running against an existing --out directory must fail closed.
    let original_report = fs::read(&report_path).unwrap();
    let original_error_map = fs::read(&map_path).unwrap();
    let rerun = cli()
        .args(["adaptive-refinement", "--out", out.to_str().unwrap()])
        .output()
        .expect("rerun reachin-cli adaptive-refinement");
    assert!(!rerun.status.success());
    assert!(String::from_utf8_lossy(&rerun.stderr).contains("already exists"));
    assert_eq!(fs::read(&report_path).unwrap(), original_report);
    assert_eq!(fs::read(&map_path).unwrap(), original_error_map);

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
    let report: Value =
        serde_json::from_str(&fs::read_to_string(out.join("comparison_report.json")).unwrap())
            .unwrap();
    assert_linear_variants(&report);
    assert!(report["cross_frame_check"].is_null());

    let _ = fs::remove_dir_all(&out);
}

#[test]
fn simultaneous_runs_reserve_one_output_and_omit_unrequested_reconstruction() {
    let parent = temp_dir("simultaneous");
    let out = parent.join("nested").join("reports");
    let start = |weight: &str| {
        cli()
            .args([
                "adaptive-refinement",
                "--out",
                out.to_str().unwrap(),
                "--budget",
                "8000",
                "--max-level",
                "1",
                "--curvature-weight",
                weight,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = start("0.125");
    let second = start("0.75");
    let first = first.wait_with_output().unwrap();
    let second = second.wait_with_output().unwrap();
    let (winner, rejected, expected_weight) = match (first.status.success(), second.status.success()) {
        (true, false) => (first, second, 0.125),
        (false, true) => (second, first, 0.75),
        _ => panic!(
            "expected exactly one successful --out writer: {} / {}",
            String::from_utf8_lossy(&first.stderr),
            String::from_utf8_lossy(&second.stderr)
        ),
    };
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("already exists"));
    assert!(String::from_utf8_lossy(&winner.stdout).contains("wrote="));

    let report: Value =
        serde_json::from_slice(&fs::read(out.join("comparison_report.json")).unwrap()).unwrap();
    let error_map: Value =
        serde_json::from_slice(&fs::read(out.join("error_map.json")).unwrap()).unwrap();
    assert_linear_variants(&report);
    assert_eq!(report["cross_frame_check"]["poses_checked"], 2);
    assert_eq!(error_map["weights"]["curvature"], expected_weight);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 2);

    let _ = fs::remove_dir_all(&parent);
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
