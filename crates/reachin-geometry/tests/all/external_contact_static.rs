//! Integration tests for the hardened bilateral static external-contact solver (#244).
//!
//! All tests use **nominal/synthetic fixtures**. Distances are purely geometric
//! clearance metrics and do **NOT** claim physical shoe pressure or comfort.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use reachin_core::external_contact::{
    ColliderCapability, ColliderSurface, EXTERNAL_CONTACT_SCHEMA_VERSION, ExternalCollider,
    ExternalColliderSet, FrictionSpec, LengthUnit, ObstacleCategory, RigidTransform, SdfGrid,
    SdfInterpolation, ThicknessAllocation, from_nominal_shoe_panel, validate_collider_set,
};
use reachin_core::fabric::Source;
use reachin_core::thickness::{Receipt, ThicknessProfile};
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

fn explicit_offsets(inner_m: f64, outer_m: f64) -> Offsets {
    Offsets {
        material: Receipt {
            thickness_m: inner_m + outer_m,
            ..Receipt::default()
        },
        inner_m,
        outer_m,
        soft_inner_m: inner_m,
        soft_outer_m: outer_m,
        air_m: 0.0,
    }
}

fn flat_sock_patch(x0: f64, x1: f64, z0: f64, z1: f64, y: f64) -> SockMesh {
    SockMesh {
        vertices: vec![[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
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

fn thin_sheet_collider(
    id: &str,
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    half_thickness_m: f64,
    bounds: [[f64; 3]; 2],
) -> ExternalCollider {
    ExternalCollider {
        collider_id: id.into(),
        category: ObstacleCategory::ShoeLiner,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::ThinSheet {
            vertices,
            triangles,
            half_thickness_m,
            valid_domain_bounds: bounds,
        },
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.0002,
            obstacle_thickness_m: half_thickness_m * 2.0,
            sock_fraction: 0.5,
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

fn cube_mesh(half: f64, inward: bool) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let s = half;
    let vertices = vec![
        [-s, -s, -s],
        [s, -s, -s],
        [s, s, -s],
        [-s, s, -s],
        [-s, -s, s],
        [s, -s, s],
        [s, s, s],
        [-s, s, s],
    ];
    let mut triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
    ];
    if inward {
        for tri in &mut triangles {
            tri.swap(1, 2);
        }
    }
    (vertices, triangles)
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

    // 1c. Under-thickness gap -> Infeasible, even with a formerly clear pose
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
    assert!(matches!(
        infeasible.feasibility,
        Feasibility::Infeasible { .. }
    ));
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
        Feasibility::Infeasible { .. }
    ));
    assert_eq!(preserved.positions, sock.vertices);
    assert!((preserved.local_thickness_m - hard_thickness).abs() < 1e-12);
}

#[test]
fn twelve_nominal_shoe_plates_and_high_heel_pose() {
    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/fixtures/shoe_contact_reference_v1.json");
    let raw = fs::read_to_string(&fixture_path).expect("read shoe fixture");
    let fixture: ShoeFixture = serde_json::from_str(&raw).expect("parse shoe fixture");
    assert_eq!(
        fixture.cases.len(),
        12,
        "expected all 12 nominal shoe plates"
    );

    let offsets = nominal_offsets(0); // silk ~0.15 mm nominal
    let hard_thickness = offsets.inner_m + offsets.outer_m;

    for (name, case) in &fixture.cases {
        let [x0, x1, z0, z1] = case.panel_bounds_m;
        let mx = 0.1 * (x1 - x0);
        let mz = 0.1 * (z1 - z0);
        let sock_y = hard_thickness + case.authored_interference_m.max(0.0005);
        let body_y = sock_y + hard_thickness + 0.001;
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

        // 1. PR #476 contract: from_nominal_shoe_panel is OpenSingleSided -> DiagnosticOnly, refused.
        let open_panel =
            from_nominal_shoe_panel(name, case.panel_bounds_m, case.authored_interference_m, 0.0);
        let open_set = validate_collider_set(&collider_set(vec![open_panel])).unwrap();
        assert_eq!(
            open_set.colliders[0].capability,
            ColliderCapability::DiagnosticOnly
        );
        let diag_report = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &open_set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert!(matches!(
            diag_report.feasibility,
            Feasibility::Infeasible { .. }
        ));
        assert!(diag_report.sock_to_obstacle.min_distance_m.is_some());

        // 2. Bounded AnalyticPlane (ConstraintGrade) -> Feasible inside bounds, refused outside.
        let plane_set = validate_collider_set(&collider_set(vec![plane_collider(
            name,
            ObstacleCategory::ShoeLiner,
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            Some([[x0, -1.0, z0], [x1, 1.0, z1]]),
        )]))
        .unwrap();
        assert_eq!(
            plane_set.colliders[0].capability,
            ColliderCapability::ConstraintGrade
        );
        let plane_report = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &plane_set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert_eq!(
            plane_report.feasibility,
            Feasibility::Feasible,
            "bounded plane {name} failed: {:?}",
            plane_report.feasibility
        );
        assert!(plane_report.residual_m <= 1e-5);
        assert_eq!(plane_report.sock_to_obstacle.unknown_fraction, 0.0);
        assert_eq!(plane_report.material_budget.flipped_faces, 0);

        let outside_sock = SockMesh {
            vertices: vec![
                [x1 + 0.01, sock_y, z0 + mz],
                [x1 + 0.02, sock_y, z0 + mz],
                [x1 + 0.02, sock_y, z1 - mz],
                [x1 + 0.01, sock_y, z1 - mz],
            ],
            ..sock.clone()
        };
        let oob_report = solve_bilateral_static(&BilateralStaticRequest {
            sock: &outside_sock,
            body: &body,
            colliders: &plane_set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert!(matches!(
            oob_report.feasibility,
            Feasibility::Infeasible { .. }
        ));
        assert!(oob_report.sock_to_obstacle.unknown_fraction > 0.0);

        // 3. ThinSheet (ConstraintGrade) -> Feasible inside bounds.
        let sheet_verts = vec![[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]];
        let sheet_tris = vec![[0, 2, 1], [0, 3, 2]];
        let sheet_set = validate_collider_set(&collider_set(vec![thin_sheet_collider(
            name,
            sheet_verts,
            sheet_tris,
            0.0001,
            [[x0, -1.0, z0], [x1, 1.0, z1]],
        )]))
        .unwrap();
        assert_eq!(
            sheet_set.colliders[0].capability,
            ColliderCapability::ConstraintGrade
        );
        let sheet_report = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &sheet_set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert_eq!(
            sheet_report.feasibility,
            Feasibility::Feasible,
            "thin sheet {name} failed: {:?}",
            sheet_report.feasibility
        );
        assert!(sheet_report.residual_m <= 1e-5);
        assert_eq!(sheet_report.material_budget.flipped_faces, 0);
    }

    // Synthetic high-heel tilted sole pose (#122 style geometry): 25° pitch.
    let pitch = 25.0_f64.to_radians();
    let (s, c) = pitch.sin_cos();
    let heel_normal = [0.0, c, s];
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
    assert!((coupons[3].caliper_mm - 2.0).abs() < 1e-12);

    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let sock = flat_sock_patch(-0.02, 0.02, -0.02, 0.02, 0.001);

    for (idx, profile) in coupons.iter().enumerate() {
        let offsets = offsets_from_profile(profile, [1.0, 1.0], default_policy()).unwrap();
        let h = offsets.inner_m + offsets.outer_m;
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
    let sock = SockMesh {
        vertices: vec![[-0.10, 0.0, -0.10], [0.10, 0.0, -0.10], [0.0, 0.0, 0.10]],
        triangles: vec![[0, 1, 2]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 3]),
        pinned: vec![true; 3],
    };

    let spike = thin_sheet_collider(
        "thin_spike",
        vec![
            [0.0, -0.02, -0.01],
            [0.002, 0.02, 0.0],
            [-0.002, -0.02, 0.01],
        ],
        vec![[0, 1, 2]],
        0.0002,
        [[-0.2, -0.2, -0.2], [0.2, 0.2, 0.2]],
    );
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

    // SDF without and with error_bound_m, ClosedSolid, and OpenSingleSided are all DiagnosticOnly.
    let mut sdf_no_bound = plane_collider(
        "sdf_no_bound",
        ObstacleCategory::ShoeLiner,
        [0.0, 0.02, 0.0],
        [0.0, -1.0, 0.0],
        None,
    );
    sdf_no_bound.sdf = Some(SdfGrid {
        origin: [0.0, 0.0, 0.0],
        voxel_size_m: 0.01,
        dims: [2, 2, 2],
        values: vec![0.01; 8],
        interpolation: SdfInterpolation::Nearest,
        error_bound_m: None,
    });
    let mut sdf_with_bound = sdf_no_bound.clone();
    sdf_with_bound.collider_id = "sdf_with_bound".into();
    sdf_with_bound.sdf.as_mut().unwrap().error_bound_m = Some(0.001);

    let (box_v, box_t) = cube_mesh(0.01, false);
    let closed_solid = ExternalCollider {
        collider_id: "closed_solid".into(),
        category: ObstacleCategory::ExternalObstacle,
        units: LengthUnit::Meters,
        transform: RigidTransform {
            translation: [0.0, 0.05, 0.0],
            rotation_quat: [0.0, 0.0, 0.0, 1.0],
        },
        reference_time_s: 0.0,
        surface: ColliderSurface::ClosedSolid {
            vertices: box_v,
            triangles: box_t,
            expected_inward: false,
        },
        sdf: None,
        thickness_allocation: sdf_no_bound.thickness_allocation,
        friction: sdf_no_bound.friction,
    };
    let open_panel = from_nominal_shoe_panel("open_panel", [-0.05, 0.05, -0.05, 0.05], 0.0005, 0.0);

    for col in [sdf_no_bound, sdf_with_bound, closed_solid, open_panel] {
        let diag_set = validate_collider_set(&collider_set(vec![col])).unwrap();
        assert_eq!(
            diag_set.colliders[0].capability,
            ColliderCapability::DiagnosticOnly
        );
        let inf = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &diag_set,
            offsets,
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        });
        assert!(matches!(inf.feasibility, Feasibility::Infeasible { .. }));

        let pres = solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &diag_set,
            offsets,
            last_feasible_positions: Some(&last_feasible),
            settings: SolverSettings::default(),
        });
        assert!(matches!(pres.feasibility, Feasibility::Infeasible { .. }));
        assert_eq!(pres.positions, sock.vertices);
    }

    // Unknown coverage outside valid_domain_bounds.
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

#[test]
fn flipped_or_collapsed_face_refuses_feasible_and_preserves_last_feasible() {
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, -0.10, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let obstacle = validate_collider_set(&collider_set(vec![plane_collider(
        "ceiling",
        ObstacleCategory::ExternalObstacle,
        [0.0, 0.01, 0.0],
        [0.0, -1.0, 0.0],
        None,
    )]))
    .unwrap();
    let last_feasible = vec![[-0.02, 0.005, 0.0], [0.02, 0.005, 0.0], [0.0, 0.008, 0.0]];

    // 1. Collapsed zero-area face: v0, v1 pinned on y=0.01, v2 pushed down to y=0.01.
    let collapsed_sock = SockMesh {
        vertices: vec![[-0.02, 0.01, 0.0], [0.02, 0.01, 0.0], [0.0, 0.025, 0.0]],
        triangles: vec![[0, 1, 2]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        pinned: vec![true, true, false],
    };
    let collapsed_inf = solve_bilateral_static(&BilateralStaticRequest {
        sock: &collapsed_sock,
        body: &body,
        colliders: &obstacle,
        offsets: explicit_offsets(0.0001, 0.0001),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        collapsed_inf.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(collapsed_inf.residual_m <= 1e-6);

    // 2. Inverted face (dot(ref_n, solved_n) == -1.0): v2 pushed past edge v0-v1 to y=0.005.
    let inverted_sock = SockMesh {
        vertices: vec![[-0.02, 0.01, 0.0], [0.02, 0.01, 0.0], [0.0, 0.011, 0.0]],
        triangles: vec![[0, 1, 2]],
        normals: Some(vec![[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]]),
        pinned: vec![true, true, false],
    };
    let inverted_inf = solve_bilateral_static(&BilateralStaticRequest {
        sock: &inverted_sock,
        body: &body,
        colliders: &obstacle,
        offsets: explicit_offsets(0.0001, 0.005),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        inverted_inf.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(inverted_inf.residual_m <= 1e-6);

    let inverted_pres = solve_bilateral_static(&BilateralStaticRequest {
        sock: &inverted_sock,
        body: &body,
        colliders: &obstacle,
        offsets: explicit_offsets(0.0001, 0.005),
        last_feasible_positions: Some(&last_feasible),
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        inverted_pres.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert_eq!(inverted_pres.positions, inverted_sock.vertices);
}

#[test]
fn exact_interior_piercing_without_sampling_blind_spot() {
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, -0.05, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let large_sock = SockMesh {
        vertices: vec![[-0.10, 0.0, -0.10], [0.10, 0.0, -0.10], [0.0, 0.0, 0.10]],
        triangles: vec![[0, 1, 2]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 3]),
        pinned: vec![true; 3],
    };

    // 1. Narrow AnalyticBox piercing strictly between all face_sample_steps=4 grid points.
    let narrow_box = validate_collider_set(&collider_set(vec![ExternalCollider {
        collider_id: "narrow_box".into(),
        category: ObstacleCategory::ExternalObstacle,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::AnalyticBox {
            min: [0.011, -0.02, -0.031],
            max: [0.014, 0.02, -0.028],
            interior_allowed: false,
        },
        sdf: None,
        thickness_allocation: ThicknessAllocation {
            sock_thickness_m: 0.0005,
            obstacle_thickness_m: 0.001,
            sock_fraction: 0.5,
            source: Source::Nominal,
        },
        friction: FrictionSpec {
            mu_static: 0.4,
            mu_kinetic: 0.3,
            source: Source::Nominal,
        },
    }]))
    .unwrap();
    let box_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &large_sock,
        body: &body,
        colliders: &narrow_box,
        offsets: explicit_offsets(0.0001, 0.0001),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        box_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(box_rep.sock_to_obstacle.interior_piercing_count > 0);
    assert!(box_rep.sock_to_obstacle.penetration_area_m2 > 0.0);

    // 2. ThinSheet missing zero-thickness plane intersection and all steps=4 samples,
    //    but overlapping outer_tri within half_thickness_m.
    let thick_sheet = validate_collider_set(&collider_set(vec![thin_sheet_collider(
        "near_sheet",
        vec![
            [0.011, 0.002, -0.031],
            [0.014, 0.002, -0.031],
            [0.012, 0.002, -0.028],
        ],
        vec![[0, 1, 2]],
        0.003,
        [[-0.2, -0.2, -0.2], [0.2, 0.2, 0.2]],
    )]))
    .unwrap();
    let near_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &large_sock,
        body: &body,
        colliders: &thick_sheet,
        offsets: explicit_offsets(0.0001, 0.0001),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        near_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(near_rep.sock_to_obstacle.interior_piercing_count > 0);

    // 3. ThinSheet trapped strictly inside the [inner_m, outer_m] sock thickness slab.
    let slab_sock = SockMesh {
        vertices: vec![
            [-0.10, 0.002, -0.10],
            [0.10, 0.002, -0.10],
            [0.0, 0.002, 0.10],
        ],
        ..large_sock.clone()
    };
    let slab_sheet = validate_collider_set(&collider_set(vec![thin_sheet_collider(
        "slab_sheet",
        vec![
            [0.011, 0.002, -0.031],
            [0.014, 0.002, -0.031],
            [0.012, 0.002, -0.028],
        ],
        vec![[0, 1, 2]],
        0.0001,
        [[-0.2, -0.2, -0.2], [0.2, 0.2, 0.2]],
    )]))
    .unwrap();
    let slab_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &slab_sock,
        body: &body,
        colliders: &slab_sheet,
        offsets: explicit_offsets(0.001, 0.001),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        slab_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(slab_rep.sock_to_obstacle.interior_piercing_count > 0);

    // 4. AnalyticBox with interior_allowed = true (cavity liner).
    let cavity = validate_collider_set(&collider_set(vec![ExternalCollider {
        collider_id: "shoe_cavity".into(),
        category: ObstacleCategory::ShoeLiner,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface: ColliderSurface::AnalyticBox {
            min: [-0.05, -0.01, -0.05],
            max: [0.05, 0.02, 0.05],
            interior_allowed: true,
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
    }]))
    .unwrap();
    let cavity_body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let poking_sock = flat_sock_patch(-0.02, 0.02, -0.02, 0.02, 0.025);
    let cavity_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &poking_sock,
        body: &cavity_body,
        colliders: &cavity,
        offsets: explicit_offsets(0.001, 0.001),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(cavity_rep.feasibility, Feasibility::Feasible);
    assert!(cavity_rep.positions.iter().all(|p| p[1] <= 0.019 + 1e-6));

    // Over-tight cavity refuses rather than shrinking sock thickness.
    let tight_cavity_body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0195, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let tight_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &poking_sock,
        body: &tight_cavity_body,
        colliders: &cavity,
        offsets: explicit_offsets(0.001, 0.001),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        tight_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));
}

#[test]
fn body_mesh_closed_certified_vs_uncertified_refusal() {
    let offsets = explicit_offsets(0.0005, 0.0005);
    let empty = validate_collider_set(&ExternalColliderSet::empty(0.0)).unwrap();
    let (cube_v, cube_t) = cube_mesh(0.02, false);
    let valid_body = BodyObstacle::Mesh {
        vertices: cube_v.clone(),
        triangles: cube_t.clone(),
    };

    // Valid closed outward cube with clear sock above -> Feasible.
    let clear_sock = flat_sock_patch(-0.01, 0.01, -0.01, 0.01, 0.03);
    let clear_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &clear_sock,
        body: &valid_body,
        colliders: &empty,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert_eq!(clear_rep.feasibility, Feasibility::Feasible);

    // Sock inside the closed cube -> Infeasible (detected by solid angle).
    let inside_sock = flat_sock_patch(-0.005, 0.005, -0.005, 0.005, 0.0);
    let inside_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &inside_sock,
        body: &valid_body,
        colliders: &empty,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        inside_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));

    // Open single-triangle patch -> uncertified, refused.
    let open_body = BodyObstacle::Mesh {
        vertices: vec![[-0.02, 0.0, -0.02], [0.02, 0.0, -0.02], [0.0, 0.0, 0.02]],
        triangles: vec![[0, 2, 1]],
    };
    let open_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &clear_sock,
        body: &open_body,
        colliders: &empty,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        open_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert_eq!(open_rep.max_displacement_m, 0.0);

    // Inverted cube -> uncertified, refused.
    let (inv_v, inv_t) = cube_mesh(0.02, true);
    let inv_body = BodyObstacle::Mesh {
        vertices: inv_v,
        triangles: inv_t,
    };
    let inv_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &clear_sock,
        body: &inv_body,
        colliders: &empty,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        inv_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));

    // Self-intersecting double cube -> uncertified, refused.
    let mut self_v = cube_v.clone();
    let base = self_v.len() as u32;
    self_v.extend(cube_v.iter().map(|p| [p[0] + 0.01, p[1], p[2]]));
    let mut self_t = cube_t.clone();
    self_t.extend(
        cube_t
            .iter()
            .map(|t| [t[0] + base, t[1] + base, t[2] + base]),
    );
    let self_body = BodyObstacle::Mesh {
        vertices: self_v,
        triangles: self_t,
    };
    let self_rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &clear_sock,
        body: &self_body,
        colliders: &empty,
        offsets,
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(
        self_rep.feasibility,
        Feasibility::Infeasible { .. }
    ));
}

#[test]
fn pinned_boundary_vertices_stay_fixed_and_violation_refuses() {
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let obstacle = validate_collider_set(&collider_set(vec![plane_collider(
        "ceiling",
        ObstacleCategory::ShoeLiner,
        [0.0, 0.01, 0.0],
        [0.0, -1.0, 0.0],
        None,
    )]))
    .unwrap();
    let sock = SockMesh {
        vertices: vec![
            [-0.02, 0.015, -0.02],
            [0.02, 0.015, -0.02],
            [0.02, 0.005, 0.02],
            [-0.02, 0.005, 0.02],
        ],
        triangles: vec![[0, 2, 1], [0, 3, 2]],
        normals: Some(vec![[0.0, 1.0, 0.0]; 4]),
        pinned: vec![true, true, false, false],
    };
    let rep = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &obstacle,
        offsets: explicit_offsets(0.0005, 0.0005),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(rep.feasibility, Feasibility::Infeasible { .. }));
    assert_eq!(rep.positions[0], sock.vertices[0]);
    assert_eq!(rep.positions[1], sock.vertices[1]);
}

#[test]
fn entire_offset_volume_is_checked_on_both_sides_with_tangency_control() {
    let sock = SockMesh {
        vertices: vec![[0., 0., 0.], [0., 0., 0.1], [0.1, 0., 0.]],
        triangles: vec![[0, 1, 2]],
        normals: Some(vec![[0., 1., 0.]; 3]),
        pinned: vec![true; 3],
    };
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0., -0.01, 0.],
        normal: [0., 1., 0.],
    });
    let solve = |sock: &SockMesh, col| {
        let set = validate_collider_set(&collider_set(vec![col])).unwrap();
        solve_bilateral_static(&BilateralStaticRequest {
            sock,
            body: &body,
            colliders: &set,
            offsets: explicit_offsets(0.0004, 0.0001),
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        })
    };
    let plane = |y| {
        plane_collider(
            "plane",
            ObstacleCategory::ExternalObstacle,
            [0., y, 0.],
            [0., 1., 0.],
            None,
        )
    };
    let box_at = |y| ExternalCollider {
        surface: ColliderSurface::AnalyticBox {
            min: [0.024, y, 0.024],
            max: [0.026, y + 0.00005, 0.026],
            interior_allowed: false,
        },
        ..plane(0.)
    };
    let sheet_at = |y| {
        thin_sheet_collider(
            "sheet",
            vec![[0.024, y, 0.024], [0.024, y, 0.026], [0.026, y, 0.024]],
            vec![[0, 1, 2]],
            0.00001,
            [[-0.2, -0.2, -0.2], [0.2, 0.2, 0.2]],
        )
    };
    let container = ExternalCollider {
        surface: ColliderSurface::AnalyticBox {
            min: [-0.01, -0.0002, -0.01],
            max: [0.11, 0.01, 0.11],
            interior_allowed: true,
        },
        ..plane(0.)
    };
    for obstacle in [
        plane(-0.0002),
        box_at(-0.0002),
        sheet_at(-0.00025),
        container,
    ] {
        let report = solve(&sock, obstacle);
        assert!(matches!(report.feasibility, Feasibility::Infeasible { .. }));
        assert!(report.sock_to_obstacle.penetration_area_m2 > 0.);
    }
    for obstacle in [plane(-0.0004), box_at(-0.00045), sheet_at(-0.00041)] {
        assert_eq!(solve(&sock, obstacle).feasibility, Feasibility::Feasible);
    }
    let tangential = SockMesh {
        normals: Some(vec![[1., 0., 0.]; 3]),
        ..sock.clone()
    };
    assert!(matches!(
        solve(&tangential, plane(-0.00002)).feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(matches!(
        solve(&sock, plane(-0.00002)).feasibility,
        Feasibility::Infeasible { .. }
    ));
}

#[test]
fn fallback_is_certified_against_the_same_pins_and_obstacles() {
    let mut sock = flat_sock_patch(0., 0.02, 0., 0.02, 0.005);
    sock.pinned[0] = true;
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0., 0., 0.],
        normal: [0., 1., 0.],
    });
    let set = validate_collider_set(&collider_set(vec![plane_collider(
        "ceiling",
        ObstacleCategory::ExternalObstacle,
        [0., 0.007, 0.],
        [0., -1., 0.],
        None,
    )]))
    .unwrap();
    // No projection iterations: first prove fallback can legitimately be certified
    // when only the unpinned vertices were above the ceiling.
    let clear = sock.vertices.clone();
    for p in &mut sock.vertices[1..] {
        p[1] = 0.009;
    }
    let settings = SolverSettings {
        max_iterations: 0,
        ..SolverSettings::default()
    };
    let solve = |last: &[[f64; 3]]| {
        solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &set,
            offsets: explicit_offsets(0.0001, 0.0001),
            last_feasible_positions: Some(last),
            settings,
        })
    };
    let ok = solve(&clear);
    assert!(matches!(
        ok.feasibility,
        Feasibility::PreservedLastFeasible { .. }
    ));
    assert_eq!(ok.positions, clear);
    assert_eq!(ok.sock_to_obstacle.penetration_area_m2, 0.0);
    let mut moved_pin = clear;
    moved_pin[0][1] += 0.0005;
    let refusal = solve(&moved_pin);
    assert!(matches!(
        refusal.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert_eq!(refusal.positions, sock.vertices);
}

#[test]
fn finite_coordinates_that_erase_hard_thickness_fail_closed() {
    let y = 1e15;
    let sock = flat_sock_patch(0.0, 0.01, 0.0, 0.01, y);
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, y, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let colliders = validate_collider_set(&collider_set(vec![plane_collider(
        "ceiling",
        ObstacleCategory::ShoeLiner,
        [0.0, y, 0.0],
        [0.0, -1.0, 0.0],
        None,
    )]))
    .unwrap();
    let report = solve_bilateral_static(&BilateralStaticRequest {
        sock: &sock,
        body: &body,
        colliders: &colliders,
        offsets: explicit_offsets(0.0001, 0.0001),
        last_feasible_positions: None,
        settings: SolverSettings::default(),
    });
    assert!(matches!(report.feasibility, Feasibility::Infeasible { .. }));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|note| note.contains("numeric domain"))
    );
}

#[test]
fn oversized_caller_tolerance_cannot_waive_the_hard_thickness_constraint() {
    let mut sock = flat_sock_patch(0.0, 0.01, 0.0, 0.01, 0.00005);
    sock.pinned.fill(true);
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let solve = |sock: &SockMesh, ymax, tolerance_m| {
        let set = validate_collider_set(&collider_set(vec![plane_collider(
            "ceiling",
            ObstacleCategory::ExternalObstacle,
            [0.0, ymax, 0.0],
            [0.0, -1.0, 0.0],
            None,
        )]))
        .unwrap();
        solve_bilateral_static(&BilateralStaticRequest {
            sock,
            body: &body,
            colliders: &set,
            offsets: explicit_offsets(0.00025, 0.00025),
            last_feasible_positions: None,
            settings: SolverSettings {
                max_iterations: 1,
                tolerance_m,
                ..SolverSettings::default()
            },
        })
    };
    let invalid = solve(&sock, 0.0001, 0.01);
    assert!(matches!(
        invalid.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(
        invalid
            .diagnostics
            .iter()
            .any(|note| note.contains("tolerance_m"))
    );
    let boundary = reachin_geometry::external_contact::static_solver::MAX_CERTIFICATION_TOLERANCE_M;
    assert!(matches!(
        solve(&sock, 0.0001, boundary).feasibility,
        Feasibility::Infeasible { .. }
    ));
    for p in &mut sock.vertices {
        p[1] = 0.0003;
    }
    assert_eq!(
        solve(&sock, 0.0007, boundary).feasibility,
        Feasibility::Feasible
    );
    assert_eq!(
        solve(&sock, 0.0007, SolverSettings::default().tolerance_m).feasibility,
        Feasibility::Feasible
    );
}

#[test]
fn huge_local_transform_cannot_cancel_a_real_clearance_violation() {
    let mut sock = flat_sock_patch(0.0, 0.01, 0.0, 0.01, 0.0002);
    sock.pinned.fill(true);
    let body = BodyObstacle::Plane(AnalyticPlane {
        origin: [0.0, 0.0, 0.0],
        normal: [0.0, 1.0, 0.0],
    });
    let solve = |origin, translation| {
        let mut obstacle = plane_collider(
            "ceiling",
            ObstacleCategory::ExternalObstacle,
            [0.0, origin, 0.0],
            [0.0, -1.0, 0.0],
            None,
        );
        obstacle.transform.translation = [0.0, translation, 0.0];
        let set = validate_collider_set(&collider_set(vec![obstacle])).unwrap();
        solve_bilateral_static(&BilateralStaticRequest {
            sock: &sock,
            body: &body,
            colliders: &set,
            offsets: explicit_offsets(0.0001, 0.0001),
            last_feasible_positions: None,
            settings: SolverSettings::default(),
        })
    };
    // The world ceiling is y=0; a 1e15 m frame previously erased the
    // submillimetre clearance before the local-plane query.
    let invalid = solve(-1e15, 1e15);
    assert!(matches!(
        invalid.feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert!(
        invalid
            .diagnostics
            .iter()
            .any(|note| note.contains("world/local numeric domain"))
    );
    assert!(matches!(
        solve(-0.04, 0.04).feasibility,
        Feasibility::Infeasible { .. }
    ));
    assert_eq!(solve(-0.04, 0.0404).feasibility, Feasibility::Feasible);
}
