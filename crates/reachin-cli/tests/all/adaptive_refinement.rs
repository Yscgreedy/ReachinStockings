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

#[derive(Default)]
struct TriangleObj {
    positions: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    normal_count: usize,
    triangles: Vec<[usize; 3]>,
}

fn obj_components<'a, const N: usize>(fields: impl Iterator<Item = &'a str>) -> [f32; N] {
    let values: Vec<f32> = fields.map(|x| x.parse().unwrap()).collect();
    assert!(values.iter().all(|x| x.is_finite()));
    values.try_into().unwrap()
}

fn hex_sha256(raw: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(raw).iter().map(|b| format!("{b:02x}")).collect()
}

fn read_obj(out: &std::path::Path, receipt: &Value) -> TriangleObj {
    let raw = fs::read_to_string(out.join(receipt["file"].as_str().unwrap())).unwrap();
    assert_eq!(receipt["sha256"], hex_sha256(raw.as_bytes()));
    let mut obj = TriangleObj::default();
    for line in raw.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("v") => obj.positions.push(obj_components(fields)),
            Some("vt") => obj.uv.push(obj_components(fields)),
            Some("vn") => {
                let n: [f32; 3] = obj_components(fields);
                assert!(n.iter().any(|&x| x != 0.0));
                obj.normal_count += 1;
            }
            Some("f") => {
                let indices: Vec<_> = fields
                    .map(|field| {
                        let ids: Vec<usize> = field
                            .split('/')
                            .map(|x| x.parse::<usize>().unwrap().checked_sub(1).unwrap())
                            .collect();
                        assert_eq!(ids, vec![ids[0]; 3]);
                        assert!(ids[0] < obj.positions.len());
                        ids[0]
                    })
                    .collect();
                obj.triangles.push(indices.try_into().unwrap());
            }
            Some("#" | "o") | None => {}
            directive => panic!("unexpected OBJ directive {directive:?}"),
        }
    }
    assert_eq!(obj.positions.len(), obj.uv.len());
    assert_eq!(obj.positions.len(), obj.normal_count);
    assert_eq!(obj.positions.len(), receipt["vertices"].as_u64().unwrap() as usize);
    assert_eq!(obj.triangles.len(), receipt["triangles"].as_u64().unwrap() as usize);
    obj
}

fn check_obj_lineage(source: &TriangleObj, derived: &TriangleObj, receipt: &Value) -> Vec<usize> {
    let d = receipt["denominator"].as_u64().unwrap();
    let witnesses = receipt["faces"].as_array().unwrap();
    assert_eq!(witnesses.len(), derived.triangles.len());
    let mut counts = vec![0usize; source.triangles.len()];
    let mut areas = vec![0i64; counts.len()];
    for (triangle, witness) in derived.triangles.iter().zip(witnesses) {
        let parent = witness["source_face"].as_u64().unwrap() as usize;
        counts[parent] += 1;
        let parent_corners = source.triangles[parent];
        let bary: [[u64; 3]; 3] = serde_json::from_value(witness["barycentric_num"].clone()).unwrap();
        for (&v, b) in triangle.iter().zip(bary) {
            assert_eq!(b.iter().sum::<u64>(), d);
            let interp = |samples: [f32; 3]| {
                (samples.iter().zip(b).map(|(&x, n)| f64::from(x) * n as f64).sum::<f64>()
                    / d as f64) as f32
            };
            for j in 0..3 {
                assert_eq!(derived.positions[v][j], interp(parent_corners.map(|i| source.positions[i][j])));
            }
            for j in 0..2 {
                assert_eq!(derived.uv[v][j], interp(parent_corners.map(|i| source.uv[i][j])));
            }
        }
        let [a, b, c] = bary.map(|b| b.map(|n| n as i64));
        let area = (b[1] - a[1]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[1] - a[1]);
        assert!(area > 0);
        areas[parent] += area;
    }
    assert!(areas.iter().all(|&area| area == (d * d) as i64));
    counts
}

#[test]
fn opt_in_emits_real_adaptive_linear_obj_and_same_cap_control() {
    let out = temp_dir("linear_obj");
    let output = cli()
        .args([
            "adaptive-refinement",
            "--preset",
            "sheer_20d_black",
            "--geometry-only",
            "--write-linear-objs",
            "--budget",
            "4x",
            "--out",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(fs::read_dir(&out).unwrap().count(), 6);
    let receipt: Value =
        serde_json::from_slice(&fs::read(out.join("linear_obj_receipt.json")).unwrap()).unwrap();
    assert_eq!(receipt["schema_version"], 1);
    assert_eq!(receipt["kind"], "static_linear_lod0_geometry_comparison");
    assert_eq!(receipt["axes"], "right_handed_y_up");
    assert_eq!(receipt["units"], "m");
    let recipe = reachin_core::find_preset("sheer_20d_black").unwrap().to_json_pretty().unwrap();
    assert_eq!(receipt["recipe_sha256"], hex_sha256(recipe.as_bytes()));
    let report_raw = fs::read(out.join("comparison_report.json")).unwrap();
    assert_eq!(receipt["comparison_report_sha256"], hex_sha256(&report_raw));
    let map_raw = fs::read(out.join("error_map.json")).unwrap();
    assert_eq!(receipt["error_map_sha256"], hex_sha256(&map_raw));
    let report: Value = serde_json::from_slice(&report_raw).unwrap();
    assert_linear_variants(&report);
    assert_eq!(receipt["target_triangles"], report["target_triangles"]);
    let source = read_obj(&out, &receipt["source"]);
    let uniform = read_obj(&out, &receipt["uniform"]);
    let adaptive = read_obj(&out, &receipt["adaptive"]);
    assert_eq!(receipt["source"]["file"], "coarse_source.obj");
    assert_eq!(receipt["uniform"]["file"], "uniform_linear.obj");
    assert_eq!(receipt["adaptive"]["file"], "adaptive_linear.obj");
    assert_eq!(
        receipt["equal_actual_triangle_counts"],
        uniform.triangles.len() == adaptive.triangles.len()
    );
    for (index, obj) in [(0, &source), (1, &uniform), (2, &adaptive)] {
        assert_eq!(report["variants"][index]["triangles"], obj.triangles.len());
        assert_eq!(report["variants"][index]["t_junction_count"], 0);
        assert_eq!(report["variants"][index]["style_topology_matches"], true);
    }
    let uniform_counts = check_obj_lineage(&source, &uniform, &receipt["uniform"]);
    let adaptive_counts = check_obj_lineage(&source, &adaptive, &receipt["adaptive"]);
    assert!(uniform_counts.iter().all(|&count| count == 4));
    assert!(adaptive_counts.iter().any(|&count| count < 4));
    assert!(adaptive_counts.iter().any(|&count| count > 4));
    assert_ne!(uniform_counts, adaptive_counts, "must not emit the uniform control twice");

    let _ = fs::remove_dir_all(&out);
}

#[test]
fn opt_in_refuses_unsupported_inputs_before_creating_output() {
    let out = temp_dir("linear_obj_invalid");
    for (args, needle) in [
        (vec![], "requires --geometry-only"),
        (vec!["--geometry-only", "--max-level", "3"], "max-level 1 or 2"),
        (vec!["--geometry-only", "--contact-reconstruct"], "no --contact-reconstruct"),
        (vec!["--geometry-only", "--preset", "glossy_oil_15d"], "closed thigh-high"),
        (vec!["--geometry-only", "--body", "missing.obj"], "bundled Standard"),
    ] {
        let result = cli()
            .args(["adaptive-refinement", "--write-linear-objs", "--out", out.to_str().unwrap()])
            .args(args)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(needle),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!out.exists());
    }
}
