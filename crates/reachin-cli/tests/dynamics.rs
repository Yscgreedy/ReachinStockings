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

#[test]
fn decoupled_dynamics_cli_emits_verified_report() {
    let out = std::env::temp_dir().join(format!("reachin_decoupled_cli_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out);
    let spec = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/tension-v1.json");
    let output = Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .args([
            "decoupled-dynamics",
            "--spec",
            spec.to_str().unwrap(),
            "--dt",
            "0.0625",
            "--max-level",
            "1",
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("run reachin-cli decoupled-dynamics");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report_path = out.join("decoupled_report.json");
    assert!(report_path.exists(), "missing decoupled_report.json");
    let report: reachin_core::dynamics::DecoupledDynamicsReport =
        serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report.version, 1);
    assert_eq!(report.scenarios.len(), 4);
    for scenario in &report.scenarios {
        assert!(scenario.trajectory_invariant_across_budgets);
        assert!(scenario.timestep_invariant_across_budgets);
        assert!(scenario.mid_sequence_switch_invariant);
        assert_eq!(scenario.budgets.len(), 2);
        assert!(scenario.budgets[0].same_mesh_path);
        assert!(!scenario.budgets[1].same_mesh_path);
        assert_eq!(scenario.budgets[0].budget_label, "1x");
        assert_eq!(scenario.budgets[1].budget_label, "4x");
        for b in &scenario.budgets {
            assert!(!b.fallback_triggered);
            assert!(b.fallback.is_none());
            assert_eq!(b.adjacent_topology_switches, 0);
            assert_eq!(b.adjacent_frame_samples, (scenario.frames - 1) * b.render_vertices);
            assert_eq!(b.contact_sampled_frames, 4);
            assert!(b.binding_memory_bytes > 0);
            assert!(b.max_seam_gap_mm < 1e-3);
        }
    }

    let invalid_out = out.join("invalid-level");
    let invalid = Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
        .args(["decoupled-dynamics", "--spec"])
        .arg(&spec)
        .args(["--max-level", "3", "--out"])
        .arg(&invalid_out)
        .output()
        .expect("run decoupled-dynamics with unsupported level");
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("max-level must be 0, 1, or 2"));
    assert!(!invalid_out.exists());

    let _ = fs::remove_dir_all(&out);
}
