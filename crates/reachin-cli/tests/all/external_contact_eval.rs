use reachin_core::external_contact::{
    ColliderSurface, ExternalCollider, ExternalColliderSet, FrictionSpec, LengthUnit,
    ObstacleCategory, RigidTransform, ThicknessAllocation, from_nominal_shoe_panel,
};
use reachin_core::fabric::Source;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Input(PathBuf);
impl Input {
    fn new(bytes: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!(
            "reachin-external-contact-eval-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, bytes).unwrap();
        Self(path)
    }
    fn invoke(&self, subcommand: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
            .args([subcommand, "--input"])
            .arg(&self.0)
            .output()
            .unwrap()
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn sha256_hex(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn static_plane_request() -> Value {
    let mut set = ExternalColliderSet::empty(0.0);
    set.colliders.push(ExternalCollider {
        collider_id: "top_plane".into(),
        category: ObstacleCategory::ShoeLiner,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::AnalyticPlane {
            origin: [0.0, 0.002, 0.0],
            normal: [0.0, -1.0, 0.0],
            valid_domain_bounds: None,
        },
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.0005,
            obstacle_thickness_m: 0.0,
            sock_fraction: 1.0,
            source: Source::Nominal,
        },
        friction: FrictionSpec {
            mu_static: 0.4,
            mu_kinetic: 0.3,
            source: Source::Nominal,
        },
    });
    json!({
        "schema_version": 1,
        "sock": {
            "vertices": [
                [-0.02, 0.001, -0.02],
                [0.02, 0.001, -0.02],
                [0.02, 0.001, 0.02],
                [-0.02, 0.001, 0.02]
            ],
            "triangles": [[0, 2, 1], [0, 3, 2]],
            "normals": [[0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            "pinned": [false, false, false, false]
        },
        "body": {
            "kind": "plane",
            "origin": [0.0, 0.0, 0.0],
            "normal": [0.0, 1.0, 0.0]
        },
        "collider_set": set,
        "thickness": {
            "mode": "explicit",
            "inner_m": 0.0003,
            "outer_m": 0.0003
        }
    })
}

fn replay_crossing_request(crossing: bool) -> Value {
    let sock_end_y = if crossing { -0.02 } else { 0.03 };
    let obs_end_y = if crossing { 0.02 } else { -0.02 };
    json!({
        "schema_version": 1,
        "baseline_sock_vertices": [[-0.02, 0.02, -0.02], [0.02, 0.02, -0.02], [0.0, 0.02, 0.02]],
        "sock_triangles": [[0, 1, 2]],
        "sock_frames": [
            {
                "timestamp_s": 0.0,
                "vertices": [[-0.02, 0.02, -0.02], [0.02, 0.02, -0.02], [0.0, 0.02, 0.02]],
                "hard_radius_m": 0.001,
                "activation_radius_m": 0.005
            },
            {
                "timestamp_s": 0.05,
                "vertices": [[-0.02, sock_end_y, -0.02], [0.02, sock_end_y, -0.02], [0.0, sock_end_y, 0.02]],
                "hard_radius_m": 0.001,
                "activation_radius_m": 0.005
            }
        ],
        "obstacle_frames": [
            {
                "timestamp_s": 0.0,
                "colliders": [{
                    "collider_id": "plate",
                    "topology_revision": 1,
                    "active": true,
                    "surface_kind": "open_thin_sheet",
                    "base_vertices": [[-0.04, -0.02, -0.04], [0.04, -0.02, -0.04], [0.0, -0.02, 0.04]],
                    "triangles": [[0, 2, 1]],
                    "hard_radius_m": 0.001,
                    "activation_radius_m": 0.005,
                    "motion": { "kind": "rigid", "value": { "translation": [0.0, 0.0, 0.0], "rotation_quat": [0.0, 0.0, 0.0, 1.0] } }
                }]
            },
            {
                "timestamp_s": 0.05,
                "colliders": [{
                    "collider_id": "plate",
                    "topology_revision": 1,
                    "active": true,
                    "surface_kind": "open_thin_sheet",
                    "base_vertices": [[-0.04, obs_end_y, -0.04], [0.04, obs_end_y, -0.04], [0.0, obs_end_y, 0.04]],
                    "triangles": [[0, 2, 1]],
                    "hard_radius_m": 0.001,
                    "activation_radius_m": 0.005,
                    "motion": { "kind": "rigid", "value": { "translation": [0.0, 0.0, 0.0], "rotation_quat": [0.0, 0.0, 0.0, 1.0] } }
                }]
            }
        ]
    })
}

#[test]
fn static_cli_emits_deterministic_receipts_and_refuses_diagnostic_or_flipped_faces() {
    let raw = serde_json::to_vec(&static_plane_request()).unwrap();
    let input = Input::new(&raw);
    let first = input.invoke("external-contact-static");
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = input.invoke("external-contact-static");
    assert!(second.status.success());
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(fs::read(&input.0).unwrap(), raw);

    let receipt: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(receipt["schema_version"], 1);
    assert_eq!(receipt["input_sha256"], sha256_hex(&raw));
    assert_eq!(receipt["feasibility"]["status"], "feasible");
    assert_eq!(receipt["material_budget"]["flipped_faces"], 0);

    // DiagnosticOnly open panel is refused.
    let mut diag = static_plane_request();
    let mut set = ExternalColliderSet::empty(0.0);
    set.colliders.push(from_nominal_shoe_panel(
        "open_panel",
        [-0.05, 0.05, -0.05, 0.05],
        0.0005,
        0.0,
    ));
    diag["collider_set"] = serde_json::to_value(set).unwrap();
    let out = Input::new(&serde_json::to_vec(&diag).unwrap()).invoke("external-contact-static");
    assert!(out.status.success());
    let receipt: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(receipt["feasibility"]["status"], "infeasible");

    // Flipped/collapsed face is refused.
    let mut flipped = static_plane_request();
    flipped["sock"]["vertices"] = json!([[-0.02, 0.01, 0.0], [0.02, 0.01, 0.0], [0.0, 0.011, 0.0]]);
    flipped["sock"]["triangles"] = json!([[0, 1, 2]]);
    flipped["sock"]["normals"] = json!([[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]]);
    flipped["sock"]["pinned"] = json!([true, true, false]);
    flipped["body"]["origin"] = json!([0.0, -0.1, 0.0]);
    flipped["collider_set"]["colliders"][0]["surface"]["origin"] = json!([0.0, 0.01, 0.0]);
    flipped["thickness"] = json!({"mode": "explicit", "inner_m": 0.0001, "outer_m": 0.005});
    let out = Input::new(&serde_json::to_vec(&flipped).unwrap()).invoke("external-contact-static");
    assert!(out.status.success());
    let receipt: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(receipt["feasibility"]["status"], "infeasible");
}

#[test]
fn replay_cli_emits_deterministic_receipts_and_blocks_141_crossing() {
    let clear_raw = serde_json::to_vec(&replay_crossing_request(false)).unwrap();
    let clear_input = Input::new(&clear_raw);
    let r1 = clear_input.invoke("external-contact-replay");
    assert!(
        r1.status.success(),
        "{}",
        String::from_utf8_lossy(&r1.stderr)
    );
    let r2 = clear_input.invoke("external-contact-replay");
    assert!(r2.status.success());
    assert_eq!(r1.stdout, r2.stdout);
    let clear_receipt: Value = serde_json::from_slice(&r1.stdout).unwrap();
    assert_eq!(clear_receipt["schema_version"], 1);
    assert_eq!(clear_receipt["input_sha256"], sha256_hex(&clear_raw));
    assert_eq!(clear_receipt["total_rollbacks"], 0);

    let cross_raw = serde_json::to_vec(&replay_crossing_request(true)).unwrap();
    let cross_out = Input::new(&cross_raw).invoke("external-contact-replay");
    assert!(cross_out.status.success());
    let cross_receipt: Value = serde_json::from_slice(&cross_out.stdout).unwrap();
    assert_eq!(cross_receipt["total_rollbacks"], 1);
}

#[test]
fn static_and_replay_cli_reject_invalid_requests_without_stdout() {
    let mut bad_static_ver = static_plane_request();
    bad_static_ver["schema_version"] = json!(2);
    let mut bad_static_extra = static_plane_request();
    bad_static_extra["unexpected"] = json!(true);
    let mut bad_static_coupon = static_plane_request();
    bad_static_coupon["thickness"] = json!({"mode": "coupon", "coupon_index": 99});

    for invalid in [bad_static_ver, bad_static_extra, bad_static_coupon] {
        let out =
            Input::new(&serde_json::to_vec(&invalid).unwrap()).invoke("external-contact-static");
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }

    let mut bad_ts = replay_crossing_request(false);
    bad_ts["sock_frames"][1]["timestamp_s"] = json!(0.0);
    bad_ts["sock_frames"][0]["timestamp_s"] = json!(0.1);
    let mut bad_quat = replay_crossing_request(false);
    bad_quat["obstacle_frames"][0]["colliders"][0]["motion"]["value"]["rotation_quat"] =
        json!([0.0, 0.0, 0.0, 2.0]);
    let mut bad_extra = replay_crossing_request(false);
    bad_extra["extra"] = json!(1);

    let mut bad_motion_field = replay_crossing_request(false);
    bad_motion_field["obstacle_frames"][0]["colliders"][0]["motion"]["unexpected"] = json!(true);
    for invalid in [bad_ts, bad_quat, bad_extra, bad_motion_field] {
        let out =
            Input::new(&serde_json::to_vec(&invalid).unwrap()).invoke("external-contact-replay");
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn cli_refuses_obstacle_free_degeneracy_and_dense_same_piece_work() {
    let mut request = replay_crossing_request(false);
    for frame in request["obstacle_frames"].as_array_mut().unwrap() {
        frame["colliders"] = json!([]);
    }
    let mut invalid = request.clone();
    invalid["sock_frames"][1]["vertices"][2] = invalid["sock_frames"][1]["vertices"][1].clone();
    let failure =
        Input::new(&serde_json::to_vec(&invalid).unwrap()).invoke("external-contact-replay");
    assert!(!failure.status.success() && failure.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("degenerate"));
    request["sock_triangles"] = json!(vec![[0, 1, 2]; 1500]);
    let failure =
        Input::new(&serde_json::to_vec(&request).unwrap()).invoke("external-contact-replay");
    assert!(!failure.status.success() && failure.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("per-sweep budget"));
}

#[test]
fn cli_reports_whole_thickness_interference_and_unmeasured_bare_skin_area() {
    let mut request = static_plane_request();
    request["collider_set"]["colliders"][0]["surface"] = json!({
        "kind": "analytic_box", "min": [0.006, 0.00078, 0.003],
        "max": [0.008, 0.00082, 0.005], "interior_allowed": false,
    });
    let bytes = serde_json::to_vec(&request).unwrap();
    let input = Input::new(&bytes);
    let result = input.invoke("external-contact-static");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read(&input.0).unwrap(), bytes);
    let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(receipt["feasibility"]["status"], "infeasible");
    assert!(
        receipt["sock_to_obstacle"]["interior_piercing_count"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(receipt["bare_skin_to_obstacle"]["penetration_area_m2"].is_null());
    assert_eq!(
        result.stdout,
        input.invoke("external-contact-static").stdout
    );
}

#[test]
fn cli_rejects_static_projection_budget_for_many_primitive_queries() {
    let mut request = static_plane_request();
    let mut vertices = request["sock"]["vertices"].as_array().unwrap().clone();
    vertices.resize(10_000, json!([0.0, 0.001, 0.0]));
    request["sock"]["vertices"] = json!(vertices);
    request["sock"]["pinned"] = json!(vec![false; 10_000]);
    request["settings"] = json!({
        "max_iterations":512,"tolerance_m":1e-6,"face_sample_steps":4,"relaxation":0.5,
    });
    let failure =
        Input::new(&serde_json::to_vec(&request).unwrap()).invoke("external-contact-static");
    assert!(!failure.status.success() && failure.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("geometry query work"));
}

#[test]
fn cli_rejects_dense_body_certificate_before_pair_materialization() {
    let mut request = static_plane_request();
    request["body"] = json!({
        "kind":"mesh",
        "vertices": [[0.,0.,0.],[0.,0.,0.01],[0.01,0.,0.]],
        "triangles": vec![[0,1,2];1500],
    });
    // This arithmetic negative never reaches body validation or pair allocation.
    request["settings"] = json!({
        "max_iterations":0,"tolerance_m":1e-6,"face_sample_steps":4,"relaxation":1.0,
    });
    let failure =
        Input::new(&serde_json::to_vec(&request).unwrap()).invoke("external-contact-static");
    assert!(!failure.status.success() && failure.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&failure.stderr)
            .contains("body certificate candidate count exceeds per-sweep budget")
    );
}
