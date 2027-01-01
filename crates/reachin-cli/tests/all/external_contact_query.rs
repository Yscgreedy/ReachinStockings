use reachin_core::external_contact::{
    ColliderSurface, ExternalCollider, ExternalColliderSet, FrictionSpec, LengthUnit,
    ObstacleCategory, RigidTransform, SdfGrid, SdfInterpolation, ThicknessAllocation,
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
            "reachin-external-contact-query-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, bytes).unwrap();
        Self(path)
    }
    fn invoke(&self) -> Output {
        Command::new(env!("CARGO_BIN_EXE_reachin-cli"))
            .args(["external-contact-query", "--input"])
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

fn request() -> Value {
    let mut set = ExternalColliderSet::empty(0.0);
    set.colliders.push(ExternalCollider {
        collider_id: "shoe_liner_test".into(),
        category: ObstacleCategory::ShoeLiner,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::AnalyticPlane {
            origin: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            valid_domain_bounds: Some([[0.0; 3], [0.1; 3]]),
        },
        sdf: Some(SdfGrid {
            origin: [0.0; 3],
            voxel_size_m: 0.1,
            dims: [2; 3],
            values: vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7],
            interpolation: SdfInterpolation::Trilinear,
            error_bound_m: Some(0.001),
        }),
        friction: FrictionSpec {
            mu_static: 0.45,
            mu_kinetic: 0.35,
            source: Source::Nominal,
        },
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.0005,
            obstacle_thickness_m: 0.002,
            sock_fraction: 0.5,
            source: Source::Nominal,
        },
    });
    json!({
        "schema_version": 1,
        "collider_set": set,
        "queries": [
            {"collider_id":"shoe_liner_test","point_m":[0.05,0.05,0.05]},
            {"collider_id":"shoe_liner_test","point_m":[0.2,0.05,0.05]},
        ],
    })
}

#[test]
fn binary_emits_deterministic_validated_query_and_source_receipt() {
    let raw = serde_json::to_vec(&request()).unwrap();
    let input = Input::new(&raw);
    let first = input.invoke();
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    let second = input.invoke();
    assert!(second.status.success());
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(fs::read(&input.0).unwrap(), raw);
    let receipt: Value = serde_json::from_slice(&first.stdout).unwrap();
    let digest: String = Sha256::digest(&raw).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(receipt["input_sha256"], digest);
    assert_eq!(receipt["schema_version"], 1);
    assert_eq!(receipt["collider_set_schema_version"], 1);
    assert_eq!(receipt["colliders"][0]["capability"], "diagnostic_only");
    assert_eq!(receipt["colliders"][0]["warnings"][0]["code"], "sdf_bound_not_certified");
    assert_eq!(receipt["queries"][0]["authored_surface"]["sign"], "outside");
    let distance = receipt["queries"][0]["authored_surface"]["min_distance_m"].as_f64().unwrap();
    let estimate = receipt["queries"][0]["sdf_estimate_m"].as_f64().unwrap();
    assert!((distance - 0.05).abs() < 1e-12);
    assert!((estimate - 0.35).abs() < 1e-12);
    assert_eq!(receipt["queries"][0]["authored_sdf_error_bound_m"], 0.001);
    assert_eq!(receipt["queries"][1]["authored_surface"]["sign"], "unknown");
    assert!(receipt["queries"][1]["sdf_estimate_m"].is_null());

    let mut validation_only = request();
    validation_only.as_object_mut().unwrap().remove("queries");
    let raw = serde_json::to_vec(&validation_only).unwrap();
    let output = Input::new(&raw).invoke();
    assert!(output.status.success());
    let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["queries"].as_array().unwrap().len(), 0);
    assert_eq!(receipt["colliders"].as_array().unwrap().len(), 1);
}

#[test]
fn binary_refuses_invalid_requests_without_any_stdout() {
    let mut wrong_version = request();
    wrong_version["schema_version"] = json!(2);
    let mut bad_collider = request();
    bad_collider["queries"][1]["collider_id"] = json!("unknown");
    let mut invalid_surface = request();
    invalid_surface["collider_set"]["colliders"][0]["surface"] = json!({"kind":"exterior_shell_only"});
    let mut bad_transform = request();
    bad_transform["collider_set"]["colliders"][0]["transform"]["rotation_quat"] = json!([0,0,0,0]);
    let mut extra = request();
    extra["unexpected"] = json!(true);
    let mut too_many = request();
    let repeated = too_many["queries"][0].clone();
    too_many["queries"] = Value::Array(vec![repeated; 4097]);
    for invalid in [wrong_version, bad_collider, invalid_surface, bad_transform, extra, too_many] {
        let raw = serde_json::to_vec(&invalid).unwrap();
        let output = Input::new(&raw).invoke();
        assert!(!output.status.success(), "{invalid}");
        assert!(output.stdout.is_empty(), "invalid request emitted stdout: {invalid}");
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn binary_open_mesh_side_is_bounded_and_invalid_extremes_refuse_output() {
    let mut valid = request();
    let collider = &mut valid["collider_set"]["colliders"][0];
    collider["sdf"] = Value::Null;
    collider["surface"] = json!({
        "kind":"open_single_sided",
        "vertices":[[0.0,0.0,0.0],[1.0,0.0,0.0],[0.0,0.0,1.0]],
        "triangles":[[0,2,1]], "contact_normal_sign":1.0,
        "valid_domain_bounds":[[-1.0,-1.0,-1.0],[1.0,1.0,1.0]],
    });
    let receipt = Input::new(&serde_json::to_vec(&valid).unwrap()).invoke();
    assert!(receipt.status.success(), "{}", String::from_utf8_lossy(&receipt.stderr));
    let result: Value = serde_json::from_slice(&receipt.stdout).unwrap();
    assert_eq!(result["colliders"][0]["capability"], "diagnostic_only");
    assert_eq!(result["colliders"][0]["warnings"][0]["code"], "open_mesh_side_not_certified");
    assert_eq!(result["queries"][0]["authored_surface"]["sign"], "outside");

    let mut conflict = valid;
    for triangles in [json!([[0,2,1],[0,1,2]]), json!([[0,1,2],[0,2,1]])] {
        conflict["collider_set"]["colliders"][0]["surface"]["triangles"] = triangles;
        let output = Input::new(&serde_json::to_vec(&conflict).unwrap()).invoke();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }

    let mut extreme = request();
    let collider = &mut extreme["collider_set"]["colliders"][0];
    collider["surface"] = json!({"kind":"analytic_box","min":[-1,-1,-1],"max":[1,1,1],"interior_allowed":false});
    collider["transform"]["translation"] = json!([-1e308,0.0,0.0]);
    extreme["queries"][0]["point_m"] = json!([1e308,0.0,0.0]);
    let output = Input::new(&serde_json::to_vec(&extreme).unwrap()).invoke();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}
