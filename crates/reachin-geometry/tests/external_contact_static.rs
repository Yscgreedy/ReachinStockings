//! Integration tests for the bilateral static external contact solver (#244).
//!
//! All shoe plates, liners, seats, and tight-garment obstacles here are
//! **nominal/synthetic fixtures**. Distances are purely geometric clearance
//! metrics and do **NOT** claim physical shoe pressure or comfort.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use reachin_core::external_contact::{
    ColliderCapability, ColliderSurface, EXTERNAL_CONTACT_SCHEMA_VERSION, ExternalCollider,
    ExternalColliderSet, FrictionSpec, LengthUnit, ObstacleCategory, RigidTransform, SdfGrid,
    SdfInterpolation, ThicknessAllocation, from_nominal_shoe_panel, validate_collider_set,
};
use reachin_core::fabric::Source;
use reachin_core::thickness::ThicknessProfile;
use reachin_geometry::envelope::{Offsets, Policy};
use reachin_geometry::external_contact::static_solver::{
    AnalyticPlane, BilateralStaticRequest, BodyObstacle, Feasibility, SockMesh, SolverSettings,
    offsets_from_profile, solve_bilateral_static, solve_bilateral_static_raw,
};
use serde::Deserialize;

fn default_policy() -> Policy {
    Policy {
        inner_fraction: 0.5,
        buffer_m: 1e-4,
        air_m: 0.0,
    }
}

fn nominal_offsets(caliper_index: usize) -> Offsets {
    let coupons = ThicknessProfile::coupons(true);
    offsets_from_profile(&coupons[caliper_index], [1.0, 1.0], default_policy())
        .expect("coupon offsets")
}

fn flat_sock_patch(x0: f64, x1: f64, z0: f64, z1: f64, y: f64) -> SockMesh {
    SockMesh {
        vertices: vec![
            [x0, y, z0],
            [x1, y, z0],
            [x1, y, z1],
            [x0, y, z1],
        ],
        triangles: vec![[0, 2, 1], [0, 3, 2]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 4]),
        pinned: vec![false; 4],
    }
}

fn plane_collider(
    id: &str,
    category: ObstacleCategory,
    origin: [f64; 3],
    normal: [f64; 3],
    bounds: Option<[[f64; 3]; 2]>,
) -> ExternalCollider {
    ExternalCollider {
        collider_id: id.into(),
        category,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::AnalyticPlane {
            origin,
            normal,
            valid_domain_bounds: bounds,
        },
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.001,
            obstacle_thickness_m: 0.0,
            sock_fraction: 1.0,
            source: Source::Nominal,
        },
        friction: FrictionSpec {
            mu_static: 0.4,
            mu_kinetic: 0.3,
            source: Source::Nominal,
        },
    }
}

fn collider_set(colliders: Vec<ExternalCollider>) -> ExternalColliderSet {
    ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders,
    }
}

#[test]
fn opposing_planes_adequate_exact_and_under_thickness() {
    let offsets = nominal_offsets(1); // plain cotton ~0.6 mm nominal
    let hard_thickness = offsets.inner_m + offsets.outer_m;
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let sock = flat_sock_patch(-0.02, 0.02, -0.02, 0.02, 0.0);

    // 1a. Adequate gap (2x hard thickness) -> Feasible, analytic residual <= 1e-5 m
    let adequate_gap = 2.0 * hard_thickness;
    let adequate_set = validate_collider_set(&collider_set(vec![plane_collider(
        "top_plate",
        ObstacleCategory::ExternalObstacle,
        [0.0, adequate_gap, 0.0],
        [0.0, -1.0, 0.0],
        None,
    )]))
    .unwrap();
    let report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &adequate_set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(report.feasibility, Feasibility::Feasible);
    assert!(report.residual_m <= 1e-5, "residual={}", report.residual_m);
    assert!((report.local_thickness_m - hard_thickness).abs() < 1e-12);
    assert_eq!(report.sock_to_skin.penetration_area_m2, 0.0);
    assert_eq!(report.sock_to_obstacle.penetration_area_m2, 0.0);
    assert!(report.bare_skin_to_obstacle.min_distance_m.unwrap() > hard_thickness);

    // 1b. Critical exact-thickness gap -> Feasible boundary
    let exact_set = validate_collider_set(&collider_set(vec![plane_collider(
        "exact_plate",
        ObstacleCategory::ExternalObstacle,
        [0.0, hard_thickness, 0.0],
        [0.0, -1.0, 0.0],
        None,
    )]))
    .unwrap();
    let exact_report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &exact_set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(exact_report.feasibility, Feasibility::Feasible);
    assert!(exact_report.residual_m <= 1e-5);
    for p in &exact_report.positions {
        assert!((p[1] - offsets.inner_m).abs() <= 1e-6);
    }

    // 1c. Under-thickness gap -> Infeasible without fallback, PreservedLastFeasible with fallback
    let tight_gap = 0.5 * hard_thickness;
    let tight_set = validate_collider_set(&collider_set(vec![plane_collider(
        "tight_plate",
        ObstacleCategory::ExternalObstacle,
        [0.0, tight_gap, 0.0],
        [0.0, -1.0, 0.0],
        None,
    )]))
    .unwrap();

    let infeasible = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &tight_set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(infeasible.feasibility, Feasibility::Infeasible { .. }));
    // Must NEVER thin fabric below hard thickness.
    assert!((infeasible.local_thickness_m - hard_thickness).abs() < 1e-12);
    assert!(infeasible.residual_m >= (hard_thickness - tight_gap) - 1e-9);

    let preserved = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &tight_set,
        offsets,
        last_feasible_positions: Some(&report.positions),
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        preserved.feasibility,
        Feasibility::PreservedLastFeasible { .. }
    ));
    assert_eq!(preserved.positions, report.positions);
    assert!((preserved.local_thickness_m - hard_thickness).abs() < 1e-12);
}

#[derive(Deserialize)]
struct ShoeFixture {
    cases: BTreeMap<String, ShoeCase>,
}

#[derive(Deserialize)]
struct ShoeCase {
    panel_bounds_m: [f64; 4],
    authored_interference_m: f64,
}

#[test]
fn twelve_nominal_shoe_plates_and_high_heel_pose() {
    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/fixtures/shoe_contact_reference_v1.json");
    let raw = fs::read_to_string(&fixture_path).expect("read shoe fixture");
    let fixture: ShoeFixture = serde_json::from_str(&raw).expect("parse shoe fixture");
    assert_eq!(fixture.cases.len(), 12, "expected all 12 nominal shoe plates");

    let offsets = nominal_offsets(0); // silk ~0.15 mm nominal
    let hard_thickness = offsets.inner_m + offsets.outer_m;

    for (name, case) in &fixture.cases {
        let [x0, x1, z0, z1] = case.panel_bounds_m;
        // Inset slightly so all sock vertices stay inside panel valid_domain_bounds.
        let mx = 0.1 * (x1 - x0);
        let mz = 0.1 * (z1 - z0);
        let plate_y = 0.0;
        let sock_y = hard_thickness + case.authored_interference_m.max(0.0005);
        let body_y = sock_y + hard_thickness + 0.001;

        // Shoe liner lies below the foot (+Y normal), body sole lies above (-Y normal).
        let collider = from_nominal_shoe_panel(
            name,
            case.panel_bounds_m,
            case.authored_interference_m,
            0.0,
        );
        let set = validate_collider_set(&collider_set(vec![collider])).unwrap();
        let body = BodyObstacle::Plane(AnalyticPlane {
            origin: [0.0, body_y, 0.0],
            normal: [0.0, -1.0, 0.0],
        });
        let sock = SockMesh {
            vertices: vec![
                [x0 + mx, sock_y, z0 + mz],
                [x1 - mx, sock_y, z0 + mz],
                [x1 - mx, sock_y, z1 - mz],
                [x0 + mx, sock_y, z1 - mz],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            normals: Some(vec![[0.0, -1.0, 0.0]; 4]),
            pinned: vec![false; 4],
        };

        let report = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert_eq!(
            report.feasibility,
            Feasibility::Feasible,
            "case {name} failed: {:?}",
            report.feasibility
        );
        assert_eq!(report.sock_to_obstacle.unknown_fraction, 0.0);
        assert!(report.sock_to_obstacle.min_distance_m.unwrap() >= plate_y - 1e-6);
        assert_eq!(report.material_budget.flipped_faces, 0);
    }

    // Synthetic high-heel tilted sole pose (#122 style geometry): 25° pitch.
    let pitch = 25.0_f64.to_radians();
    let (s, c) = pitch.sin_cos();
    let heel_normal = [0.0, c, s]; // tilted upward & forward
    let heel_plate = plane_collider(
        "synthetic_high_heel_insole",
        ObstacleCategory::ShoeLiner,
        [0.0, 0.0, 0.0],
        heel_normal,
        None,
    );
    let set = validate_collider_set(&collider_set(vec![heel_plate])).unwrap();
    let gap = hard_thickness + 0.002;
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, gap * c, gap * s],
        normal: [0.0, -c, -s],
    });
    let mid = 0.5 * gap;
    let sock = SockMesh {
        vertices: vec![
            [-0.015, mid * c, mid * s],
            [0.015, mid * c, mid * s],
            [0.015, (mid * c) - 0.02 * s, (mid * s) + 0.02 * c],
            [-0.015, (mid * c) - 0.02 * s, (mid * s) + 0.02 * c],
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        normals: Some(vec![[0.0, -c, -s]; 4]),
        pinned: vec![false; 4],
    };
    let report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(report.feasibility, Feasibility::Feasible);
    assert!(report.residual_m <= 1e-5);
}

#[test]
fn synthetic_liners_and_host_obstacles() {
    let offsets = nominal_offsets(1);
    let h = offsets.inner_m + offsets.outer_m;
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let sock = flat_sock_patch(-0.02, 0.02, -0.02, 0.02, h);

    let scenarios = [
        ("flat_shoe_liner", ObstacleCategory::ShoeLiner, h + 0.001),
        ("boot_collar", ObstacleCategory::ShoeCollar, h + 0.0015),
        ("open_toe_strap", ObstacleCategory::ShoeLiner, h + 0.0005),
        ("host_seat", ObstacleCategory::Seat, h + 0.002),
        ("tight_garment", ObstacleCategory::TightGarment, h + 0.0008),
    ];

    for (id, category, clearance) in scenarios {
        let report = solve_bilateral_static_raw(
            &sock,
            &body,
            &collider_set(vec![plane_collider(
                id,
                category,
                [0.0, clearance, 0.0],
                [0.0, -1.0, 0.0],
                None,
            )]),
            offsets,
            None,
            SolverSettings::default(),
        )
        .expect("raw solve");
        assert_eq!(
            report.feasibility,
            Feasibility::Feasible,
            "scenario {id} failed: {:?}",
            report.feasibility
        );
        assert!(report.sock_to_obstacle.min_distance_m.unwrap() >= -1e-6);
    }
}

#[test]
fn thickness_tiers_and_full_terry_sample() {
    let coupons = ThicknessProfile::coupons(true);
    // Explicitly assert #175 full terry coupon is index 3 at 2.0 mm caliper.
    assert!((coupons[3].caliper_mm - 2.0).abs() < 1e-12);

    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let sock = flat_sock_patch(-0.02, 0.02, -0.02, 0.02, 0.001);

    for (idx, profile) in coupons.iter().enumerate() {
        let offsets = offsets_from_profile(profile, [1.0, 1.0], default_policy()).unwrap();
        let h = offsets.inner_m + offsets.outer_m;

        // Gap of 1.5 mm: feasible for silk (0.15 mm), cotton (0.6 mm), half terry (1.2 mm),
        // infeasible for full terry (2.0 mm)!
        let set = validate_collider_set(&collider_set(vec![plane_collider(
            "fixed_gap_1_5mm",
            ObstacleCategory::ShoeLiner,
            [0.0, 0.0015, 0.0],
            [0.0, -1.0, 0.0],
            None,
        )]))
        .unwrap();

        let report = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert!((report.local_thickness_m - h).abs() < 1e-12);
        if idx < 3 {
            assert_eq!(report.feasibility, Feasibility::Feasible, "coupon {idx}");
        } else {
            assert!(
                matches!(report.feasibility, Feasibility::Infeasible { .. }),
                "full terry (2.0 mm) must be infeasible in 1.5 mm gap"
            );
        }
    }
}

#[test]
fn face_and_mid_edge_piercing_negative_control() {
    let offsets = nominal_offsets(0);
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, -0.05, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    // Large sock triangle floating at y = 0.0. All 3 vertices are far from x=0, z=0.
    let sock = SockMesh {
        vertices: vec![
            [-0.10, 0.0, -0.10],
            [0.10, 0.0, -0.10],
            [0.0, 0.0, 0.10],
        ],
        triangles: vec![[0, 1, 2]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 3]),
        pinned: vec![true; 3], // pinned so vertices stay strictly clear
    };

    // Thin vertical spike triangle poking strictly through the interior of the sock triangle
    // while keeping all 3 sock vertices completely Outside!
    let spike = ExternalCollider {
        collider_id: "thin_spike".into(),
        category: ObstacleCategory::ExternalObstacle,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::ThinSheet {
            vertices: vec![
                [0.0, -0.02, -0.01],
                [0.002, 0.02, 0.0],
                [-0.002, -0.02, 0.01],
            ],
            triangles: vec![[0, 1, 2]],
            half_thickness_m: 0.0002,
            valid_domain_bounds: [[-0.2, -0.2, -0.2], [0.2, 0.2, 0.2]],
        },
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.0002,
            obstacle_thickness_m: 0.0002,
            sock_fraction: 0.5,
            source: Source::Nominal,
        },
        friction: FrictionSpec {
            mu_static: 0.4,
            mu_kinetic: 0.3,
            source: Source::Nominal,
        },
    };
    let set = validate_collider_set(&collider_set(vec![spike])).unwrap();

    let report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(report.feasibility, Feasibility::Infeasible { .. }));
    assert!(report.sock_to_obstacle.interior_piercing_count > 0);
    assert!(report.sock_to_obstacle.penetration_area_m2 > 0.0);
    assert!(report.sock_to_obstacle.min_distance_m.unwrap() <= 0.0);
    assert!(report.sock_to_obstacle.provenance_triangles.contains(&0));
}

#[test]
fn removing_obstacles_restores_exact_baseline() {
    let offsets = nominal_offsets(1);
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let sock = flat_sock_patch(-0.02, 0.02, -0.02, 0.02, 0.005);

    let empty = validate_collider_set(&ExternalColliderSet::empty(0.0)).unwrap();
    let baseline = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &empty,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });

    assert_eq!(baseline.feasibility, Feasibility::Feasible);
    assert_eq!(baseline.max_displacement_m, 0.0);
    assert_eq!(baseline.residual_m, 0.0);
    assert_eq!(baseline.iterations, 0);
    assert_eq!(baseline.positions, sock.vertices);
    assert_eq!(baseline.sock_to_obstacle.min_distance_m, None);
    assert_eq!(baseline.bare_skin_to_obstacle.min_distance_m, None);
    assert_eq!(baseline.material_budget.area_margin_ratio, 0.0);
    assert_eq!(baseline.material_budget.flipped_faces, 0);

    let max_diff = baseline
        .positions
        .iter()
        .zip(&sock.vertices)
        .flat_map(|(a, b)| (0..3).map(move |k| (a[k] - b[k]).abs()))
        .fold(0.0, f64::max);
    assert_eq!(max_diff, 0.0);
}

#[test]
fn diagnostic_only_and_unknown_coverage_are_refused() {
    let offsets = nominal_offsets(1);
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let sock = flat_sock_patch(-0.02, 0.02, -0.02, 0.02, 0.005);
    let last_feasible = sock.vertices.clone();

    // 7a. SDF without error_bound_m -> downgraded to DiagnosticOnly by #243.
    let mut diag_collider = plane_collider(
        "sdf_no_bound",
        ObstacleCategory::ShoeLiner,
        [0.0, 0.02, 0.0],
        [0.0, -1.0, 0.0],
        None,
    );
    diag_collider.sdf = Some(SdfGrid {
        origin: [0.0, 0.0, 0.0],
        voxel_size_m: 0.01,
        dims: [2, 2, 2],
        values: vec![0.01; 8],
        interpolation: SdfInterpolation::Nearest,
        error_bound_m: None,
    });
    let diag_set = validate_collider_set(&collider_set(vec![diag_collider])).unwrap();
    assert_eq!(
        diag_set.colliders[0].capability,
        ColliderCapability::DiagnosticOnly
    );

    let diag_infeasible = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &diag_set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        diag_infeasible.feasibility,
        Feasibility::Infeasible { .. }
    ));

    let diag_preserved = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &diag_set,
        offsets,
        last_feasible_positions: Some(&last_feasible),
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        diag_preserved.feasibility,
        Feasibility::PreservedLastFeasible { .. }
    ));
    assert_eq!(diag_preserved.positions, last_feasible);

    // 7b. Unknown coverage outside valid_domain_bounds -> refused rather than silently passing.
    let bounded_set = validate_collider_set(&collider_set(vec![plane_collider(
        "small_patch",
        ObstacleCategory::ShoeLiner,
        [0.0, 0.02, 0.0],
        [0.0, -1.0, 0.0],
        Some([[-0.005, -1.0, -0.005], [0.005, 1.0, 0.005]]),
    )]))
    .unwrap();
    let unknown_report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &bounded_set,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        unknown_report.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(unknown_report.sock_to_obstacle.unknown_fraction > 0.0);
}
