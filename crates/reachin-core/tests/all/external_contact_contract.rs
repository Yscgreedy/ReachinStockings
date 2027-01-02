use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use reachin_core::external_contact::{
    ColliderCapability, ColliderSurface, EXTERNAL_CONTACT_SCHEMA_VERSION, ExternalCollider,
    ExternalColliderSet, ExternalContactError, FrictionSpec, LengthUnit, ObstacleCategory,
    RigidTransform, SdfGrid, SdfInterpolation, SignedStatus, ThicknessAllocation,
    from_nominal_shoe_panel, query_point, query_points, query_sdf_estimate, validate_collider_set,
    validate_rotation_matrix3, validate_snapshot_timestamps, validate_transform_matrix4,
};
use reachin_core::fabric::Source;
use serde::Deserialize;

#[derive(Deserialize)]
struct ShoeFixture {
    schema: u32,
    cases: BTreeMap<String, ShoePanelCase>,
}

#[derive(Deserialize)]
struct ShoePanelCase {
    panel_bounds_m: [f64; 4],
    authored_interference_m: f64,
}

fn default_thickness() -> ThicknessAllocation {
    ThicknessAllocation {
        sock_thickness_m: 0.0005,
        obstacle_thickness_m: 0.002,
        sock_fraction: 0.5,
        source: Source::Nominal,
    }
}

fn default_friction() -> FrictionSpec {
    FrictionSpec {
        mu_static: 0.45,
        mu_kinetic: 0.35,
        source: Source::Nominal,
    }
}

fn unit_box_mesh(half: f64, inward: bool) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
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
    // Outward-wound right-handed cube triangles.
    let mut triangles = vec![
        [0, 2, 1],
        [0, 3, 2], // -Z
        [4, 5, 6],
        [4, 6, 7], // +Z
        [0, 4, 7],
        [0, 7, 3], // -X
        [1, 2, 6],
        [1, 6, 5], // +X
        [0, 1, 5],
        [0, 5, 4], // -Y
        [3, 7, 6],
        [3, 6, 2], // +Y
    ];
    if inward {
        for tri in &mut triangles {
            tri.swap(1, 2);
        }
    }
    (vertices, triangles)
}

fn make_collider(id: &str, surface: ColliderSurface) -> ExternalCollider {
    ExternalCollider {
        collider_id: id.to_string(),
        category: ObstacleCategory::ExternalObstacle,
        units: LengthUnit::Meters,
        transform: RigidTransform::identity(),
        reference_time_s: 0.0,
        surface,
        sdf: None,
        thickness_allocation: default_thickness(),
        friction: default_friction(),
    }
}

#[test]
fn loads_and_validates_all_12_nominal_shoe_panels() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/fixtures/shoe_contact_reference_v1.json");
    let raw = fs::read_to_string(&path).expect("fixture JSON should be readable");
    let fixture: ShoeFixture = serde_json::from_str(&raw).expect("fixture JSON should parse");
    assert_eq!(fixture.schema, 1);
    assert_eq!(fixture.cases.len(), 12);

    let colliders: Vec<ExternalCollider> = fixture
        .cases
        .iter()
        .map(|(id, c)| {
            from_nominal_shoe_panel(id, c.panel_bounds_m, c.authored_interference_m, 0.0)
        })
        .collect();

    let set = ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders,
    };
    let validated = validate_collider_set(&set).expect("all 12 nominal panels must validate");
    assert_eq!(validated.len(), 12);
    assert_eq!(validated.warnings.len(), 12);

    for (id, case) in &fixture.cases {
        let col = validated.get(id).expect("collider must be present");
        assert_eq!(col.capability, ColliderCapability::DiagnosticOnly);
        assert_eq!(col.warnings[0].code, "open_mesh_side_not_certified");
        assert_eq!(col.category, ObstacleCategory::ShoeLiner);

        let [x0, x1, z0, z1] = case.panel_bounds_m;
        let cx = 0.5 * (x0 + x1);
        let cz = 0.5 * (z0 + z1);

        let q_above = query_point(col, [cx, 0.005, cz]);
        assert_eq!(q_above.sign, SignedStatus::Outside);
        assert!((q_above.min_distance_m - 0.005).abs() < 1e-9);
        assert_eq!(q_above.unknown_coverage, 0.0);

        let q_below = query_point(col, [cx, -0.002, cz]);
        assert_eq!(q_below.sign, SignedStatus::Inside);
        assert!((q_below.min_distance_m + 0.002).abs() < 1e-9);

        let q_outside_xz = query_point(col, [x1 + 0.05, 0.005, cz]);
        assert_eq!(q_outside_xz.sign, SignedStatus::Unknown);
        assert_eq!(q_outside_xz.unknown_coverage, 1.0);
    }
}

#[test]
fn analytic_plane_and_box_unit_equivalence_and_rigid_invariance() {
    let angle = 0.73_f64;
    let rot_y = [
        [angle.cos(), 0.0, angle.sin()],
        [0.0, 1.0, 0.0],
        [-angle.sin(), 0.0, angle.cos()],
    ];
    let translation_m = [0.12, -0.05, 0.34];
    let transform_m = RigidTransform::from_matrix3(rot_y, translation_m).unwrap();

    let units = [
        (LengthUnit::Meters, 1.0),
        (LengthUnit::Centimeters, 100.0),
        (LengthUnit::Millimeters, 1000.0),
    ];

    let local_plane_pt = [0.02, 0.015, -0.01];
    let world_plane_pt = transform_m.transform_point(local_plane_pt);

    let mut plane_dists = Vec::new();
    let mut box_dists = Vec::new();

    for (unit, factor) in units {
        let mut t_unit = transform_m;
        t_unit.translation = t_unit.translation.map(|v| v * factor);

        let plane_set = ExternalColliderSet {
            schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
            reference_time_s: 0.0,
            colliders: vec![ExternalCollider {
                collider_id: "plane".into(),
                category: ObstacleCategory::Seat,
                units: unit,
                transform: t_unit,
                reference_time_s: 0.0,
                surface: ColliderSurface::AnalyticPlane {
                    origin: [0.0, 0.0, 0.0],
                    normal: [0.0, 2.5, 0.0], // non-unit normal normalized on validate
                    valid_domain_bounds: None,
                },
                sdf: None,
                thickness_allocation: default_thickness(),
                friction: default_friction(),
            }],
        };
        let v_plane = validate_collider_set(&plane_set).unwrap();
        let qp = query_point(&v_plane.colliders[0], world_plane_pt);
        assert_eq!(qp.sign, SignedStatus::Outside);
        plane_dists.push(qp.min_distance_m);

        let box_set = ExternalColliderSet {
            schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
            reference_time_s: 0.0,
            colliders: vec![ExternalCollider {
                collider_id: "box".into(),
                category: ObstacleCategory::ExternalObstacle,
                units: unit,
                transform: t_unit,
                reference_time_s: 0.0,
                surface: ColliderSurface::AnalyticBox {
                    min: [-0.05 * factor, -0.04 * factor, -0.06 * factor],
                    max: [0.05 * factor, 0.04 * factor, 0.06 * factor],
                    interior_allowed: false,
                },
                sdf: None,
                thickness_allocation: default_thickness(),
                friction: default_friction(),
            }],
        };
        let v_box = validate_collider_set(&box_set).unwrap();
        let qb_out = query_point(
            &v_box.colliders[0],
            transform_m.transform_point([0.08, 0.0, 0.0]),
        );
        let qb_in = query_point(
            &v_box.colliders[0],
            transform_m.transform_point([0.02, 0.0, 0.0]),
        );
        assert_eq!(qb_out.sign, SignedStatus::Outside);
        assert_eq!(qb_in.sign, SignedStatus::Inside);
        box_dists.push((qb_out.min_distance_m, qb_in.min_distance_m));
    }

    for &d in &plane_dists {
        assert!((d - local_plane_pt[1]).abs() <= 1e-5, "plane dist={d}");
    }
    for &(d_out, d_in) in &box_dists {
        assert!((d_out - 0.03).abs() <= 1e-5, "box out={d_out}");
        assert!((d_in + 0.03).abs() <= 1e-5, "box in={d_in}");
    }
}

#[test]
fn open_surface_and_thin_sheet_domain_unknown_coverage() {
    let verts = vec![
        [-0.05, 0.0, -0.05],
        [0.05, 0.0, -0.05],
        [0.05, 0.0, 0.05],
        [-0.05, 0.0, 0.05],
    ];
    let tris = vec![[0, 2, 1], [0, 3, 2]];
    let bounds = [[-0.05, -0.1, -0.05], [0.05, 0.1, 0.05]];

    let set = ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders: vec![
            make_collider(
                "open",
                ColliderSurface::OpenSingleSided {
                    vertices: verts.clone(),
                    triangles: tris.clone(),
                    contact_normal_sign: 1.0,
                    valid_domain_bounds: bounds,
                },
            ),
            make_collider(
                "sheet",
                ColliderSurface::ThinSheet {
                    vertices: verts,
                    triangles: tris,
                    half_thickness_m: 0.002,
                    valid_domain_bounds: bounds,
                },
            ),
        ],
    };
    let validated = validate_collider_set(&set).unwrap();

    let open_col = validated.get("open").unwrap();
    let open_batch = query_points(
        open_col,
        &[[0.0, 0.01, 0.0], [0.0, -0.01, 0.0], [0.2, 0.01, 0.0]],
    );
    assert_eq!(open_batch.queries[0].sign, SignedStatus::Outside);
    assert_eq!(open_batch.queries[1].sign, SignedStatus::Inside);
    assert_eq!(open_batch.queries[2].sign, SignedStatus::Unknown);
    assert!((open_batch.unknown_coverage - (1.0 / 3.0)).abs() < 1e-12);

    let sheet_col = validated.get("sheet").unwrap();
    let sheet_batch = query_points(
        sheet_col,
        &[
            [0.0, 0.01, 0.0],   // outside (+0.008)
            [0.0, -0.01, 0.0],  // also outside (+0.008, two-sided!)
            [0.0, 0.0005, 0.0], // inside sheet thickness (-0.0015)
            [0.2, 0.01, 0.0],   // outside valid domain -> Unknown
        ],
    );
    assert_eq!(sheet_batch.queries[0].sign, SignedStatus::Outside);
    assert_eq!(sheet_batch.queries[1].sign, SignedStatus::Outside);
    assert_eq!(sheet_batch.queries[2].sign, SignedStatus::Inside);
    assert_eq!(sheet_batch.queries[3].sign, SignedStatus::Unknown);
    assert!((sheet_batch.unknown_coverage - 0.25).abs() < 1e-12);
}

#[test]
fn closed_solid_valid_outward_and_inward() {
    let (v_out, t_out) = unit_box_mesh(0.05, false);
    let (v_in, t_in) = unit_box_mesh(0.05, true);
    let set = ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders: vec![
            make_collider(
                "solid_out",
                ColliderSurface::ClosedSolid {
                    vertices: v_out,
                    triangles: t_out,
                    expected_inward: false,
                },
            ),
            make_collider(
                "solid_in",
                ColliderSurface::ClosedSolid {
                    vertices: v_in,
                    triangles: t_in,
                    expected_inward: true,
                },
            ),
        ],
    };
    let validated = validate_collider_set(&set).unwrap();

    let out_col = validated.get("solid_out").unwrap();
    assert_eq!(query_point(out_col, [0.0, 0.0, 0.0]).sign, SignedStatus::Inside);
    assert_eq!(query_point(out_col, [0.1, 0.0, 0.0]).sign, SignedStatus::Outside);

    let in_col = validated.get("solid_in").unwrap();
    assert_eq!(query_point(in_col, [0.0, 0.0, 0.0]).sign, SignedStatus::Inside);
    assert_eq!(query_point(in_col, [0.1, 0.0, 0.0]).sign, SignedStatus::Outside);
}

#[test]
fn negative_controls_reject_invalid_inputs() {
    let (verts, tris) = unit_box_mesh(0.05, false);

    // Duplicate collider_id
    let dup = ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders: vec![
            make_collider("dup", ColliderSurface::AnalyticBox {
                min: [-1.0, -1.0, -1.0],
                max: [1.0, 1.0, 1.0],
                interior_allowed: false,
            }),
            make_collider("dup", ColliderSurface::AnalyticBox {
                min: [-1.0, -1.0, -1.0],
                max: [1.0, 1.0, 1.0],
                interior_allowed: false,
            }),
        ],
    };
    assert!(matches!(
        validate_collider_set(&dup),
        Err(ExternalContactError::DuplicateColliderId { .. })
    ));

    // Open mesh claiming ClosedSolid
    let open_as_closed = ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders: vec![make_collider(
            "open_closed",
            ColliderSurface::ClosedSolid {
                vertices: verts.clone(),
                triangles: tris[..10].to_vec(), // drop 2 triangles
                expected_inward: false,
            },
        )],
    };
    assert!(matches!(
        validate_collider_set(&open_as_closed),
        Err(ExternalContactError::InvalidMesh { .. })
    ));

    // Flipped closed mesh claiming outward ClosedSolid
    let (_, flipped_tris) = unit_box_mesh(0.05, true);
    let flipped = ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders: vec![make_collider(
            "flipped",
            ColliderSurface::ClosedSolid {
                vertices: verts,
                triangles: flipped_tris,
                expected_inward: false,
            },
        )],
    };
    assert!(matches!(
        validate_collider_set(&flipped),
        Err(ExternalContactError::InvalidMesh { .. })
    ));

    // ExteriorShellOnly rejected
    let exterior = ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders: vec![make_collider("ext", ColliderSurface::ExteriorShellOnly)],
    };
    assert!(matches!(
        validate_collider_set(&exterior),
        Err(ExternalContactError::ExteriorShellOnlyRejected { .. })
    ));

    // Non-uniform scale, non-orthogonal, reflection, and projective 4x4
    assert!(validate_rotation_matrix3([[1.0, 0.0, 0.0], [0.0, 1.5, 0.0], [0.0, 0.0, 1.0]]).is_err());
    assert!(validate_rotation_matrix3([[1.0, 0.2, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).is_err());
    assert!(validate_rotation_matrix3([[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).is_err());
    assert!(
        validate_transform_matrix4([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.1, 1.0],
        ])
        .is_err()
    );

    // NaN / Inf in transform
    let mut nan_col = make_collider(
        "nan",
        ColliderSurface::AnalyticBox {
            min: [-1.0, -1.0, -1.0],
            max: [1.0, 1.0, 1.0],
            interior_allowed: false,
        },
    );
    nan_col.transform.translation[0] = f64::NAN;
    assert!(matches!(
        validate_collider_set(&ExternalColliderSet {
            schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
            reference_time_s: 0.0,
            colliders: vec![nan_col],
        }),
        Err(ExternalContactError::NonFiniteValue { .. })
    ));

    let mut inf_col = make_collider(
        "inf",
        ColliderSurface::AnalyticBox {
            min: [-1.0, -1.0, -1.0],
            max: [1.0, 1.0, 1.0],
            interior_allowed: false,
        },
    );
    inf_col.reference_time_s = f64::INFINITY;
    assert!(matches!(
        validate_collider_set(&ExternalColliderSet {
            schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
            reference_time_s: 0.0,
            colliders: vec![inf_col],
        }),
        Err(ExternalContactError::NonFiniteValue { .. })
    ));

    // Time reversal
    assert!(validate_snapshot_timestamps(&[0.0, 0.016, 0.032, 0.032]).is_ok());
    assert!(matches!(
        validate_snapshot_timestamps(&[0.0, 0.032, 0.016]),
        Err(ExternalContactError::TimeReversal { .. })
    ));

    // Missing SDF error_bound_m -> DiagnosticOnly downgrade with warning
    let mut sdf_col = make_collider(
        "sdf_no_err",
        ColliderSurface::AnalyticBox {
            min: [-0.05, -0.05, -0.05],
            max: [0.05, 0.05, 0.05],
            interior_allowed: false,
        },
    );
    sdf_col.sdf = Some(SdfGrid {
        origin: [-0.05, -0.05, -0.05],
        voxel_size_m: 0.1,
        dims: [2, 2, 2],
        values: vec![0.0; 8],
        interpolation: SdfInterpolation::Trilinear,
        error_bound_m: None,
    });
    let validated_sdf = validate_collider_set(&ExternalColliderSet {
        schema_version: EXTERNAL_CONTACT_SCHEMA_VERSION,
        reference_time_s: 0.0,
        colliders: vec![sdf_col],
    })
    .unwrap();
    assert_eq!(
        validated_sdf.colliders[0].capability,
        ColliderCapability::DiagnosticOnly
    );
    assert_eq!(validated_sdf.warnings.len(), 1);
    assert_eq!(validated_sdf.warnings[0].code, "missing_sdf_error_bound");
    assert_eq!(
        query_point(&validated_sdf.colliders[0], [0.0, 0.0, 0.0]).capability,
        ColliderCapability::DiagnosticOnly
    );
}

#[test]
fn empty_collider_set_is_zero_op_no_obstacle() {
    let empty = ExternalColliderSet::empty(0.0);
    let json = serde_json::to_string(&empty).unwrap();
    let decoded: ExternalColliderSet = serde_json::from_str(&json).unwrap();
    assert_eq!(empty, decoded);

    let validated = validate_collider_set(&decoded).unwrap();
    assert!(validated.is_empty());
    assert_eq!(validated.len(), 0);
    assert!(validated.warnings.is_empty());
    assert!(validated.get("missing").is_none());
}

#[test]
fn bounded_sdf_estimate_is_explicitly_diagnostic_and_does_not_replace_surface() {
    let mut collider = make_collider(
        "sdf",
        ColliderSurface::AnalyticPlane {
            origin: [0.0, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            valid_domain_bounds: None,
        },
    );
    collider.sdf = Some(SdfGrid {
        origin: [0.0; 3],
        voxel_size_m: 0.1,
        dims: [2; 3],
        values: vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7],
        interpolation: SdfInterpolation::Trilinear,
        error_bound_m: Some(0.001),
    });
    let mut set = ExternalColliderSet::empty(0.0);
    set.colliders.push(collider);
    let validated = validate_collider_set(&set).unwrap();
    let col = validated.get("sdf").unwrap();
    assert_eq!(col.capability, ColliderCapability::DiagnosticOnly);
    assert!(col.warnings.iter().any(|w| w.code == "sdf_bound_not_certified"));
    let point = [0.05; 3];
    assert!((query_sdf_estimate(col, point).unwrap() - 0.35).abs() < 1e-12);
    assert!((query_point(col, point).min_distance_m - 0.05).abs() < 1e-12);
    assert!(query_sdf_estimate(col, [0.2; 3]).is_none());
    assert!(query_sdf_estimate(col, [f64::NAN, 0.0, 0.0]).is_none());
}

#[test]
fn mesh_orientation_validation_does_not_certify_global_signed_distance() {
    let (vertices, triangles) = unit_box_mesh(0.05, false);
    let mut set = ExternalColliderSet::empty(0.0);
    set.colliders.push(make_collider(
        "closed",
        ColliderSurface::ClosedSolid {
            vertices,
            triangles,
            expected_inward: false,
        },
    ));
    let validated = validate_collider_set(&set).unwrap();
    let col = validated.get("closed").unwrap();
    assert_eq!(col.capability, ColliderCapability::DiagnosticOnly);
    assert!(col.warnings.iter().any(|w| w.code == "closed_mesh_geometry_not_certified"));
    assert_eq!(query_point(col, [0.0; 3]).capability, ColliderCapability::DiagnosticOnly);
}

fn open_patch(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> ExternalColliderSet {
    let mut set = ExternalColliderSet::empty(0.0);
    set.colliders.push(make_collider(
        "patch",
        ColliderSurface::OpenSingleSided {
            vertices,
            triangles,
            contact_normal_sign: 1.0,
            valid_domain_bounds: [[-3.0; 3], [3.0; 3]],
        },
    ));
    set
}

#[test]
fn conflicting_open_face_winding_is_rejected_in_both_row_orders() {
    let vertices = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        // Exact coincident geometry under distinct indices.
        [0.0, -0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    for mut triangles in [vec![[0, 2, 1], [4, 5, 6]], vec![[0, 2, 1], [3, 2, 1]]] {
        assert!(matches!(
            validate_collider_set(&open_patch(vertices.clone(), triangles.clone())),
            Err(ExternalContactError::InvalidMesh { .. })
        ));
        triangles.reverse();
        assert!(matches!(
            validate_collider_set(&open_patch(vertices.clone(), triangles)),
            Err(ExternalContactError::InvalidMesh { .. })
        ));
    }
    let valid = validate_collider_set(&open_patch(vertices, vec![[0, 2, 1], [1, 2, 3]])).unwrap();
    let col = valid.get("patch").unwrap();
    assert_eq!(col.capability, ColliderCapability::DiagnosticOnly);
    let q = query_point(col, [0.25, 0.1, 0.25]);
    assert_eq!(q.sign, SignedStatus::Outside);
    assert!((q.min_distance_m - 0.1).abs() < 1e-12);
}

#[test]
fn conflicting_nearest_faces_or_zero_edge_normal_are_unknown_in_both_orders() {
    let separated = vec![
        [0.0, -0.01, 0.0], [1.0, -0.01, 0.0], [0.0, -0.01, 1.0],
        [0.0, 0.01, 0.0], [1.0, 0.01, 0.0], [0.0, 0.01, 1.0],
    ];
    let folded = vec![
        [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 2.0],
    ];
    for (vertices, mut triangles, point) in [
        (separated, vec![[0, 2, 1], [3, 4, 5]], [0.25, 0.0, 0.25]),
        (folded, vec![[0, 2, 1], [0, 1, 3]], [0.25, 0.01, -0.01]),
    ] {
        for _ in 0..2 {
            let validated = validate_collider_set(&open_patch(vertices.clone(), triangles.clone())).unwrap();
            let q = query_point(validated.get("patch").unwrap(), point);
            assert_eq!(q.sign, SignedStatus::Unknown);
            assert_eq!(q.unknown_coverage, 1.0);
            assert!(q.source_triangle.is_none());
            assert!(q.min_distance_m.is_finite() && q.min_distance_m > 0.0);
            triangles.reverse();
        }
    }
}

#[test]
fn finite_extreme_values_do_not_turn_overflow_into_surface_contact() {
    let mut c = make_collider(
        "overflow",
        ColliderSurface::AnalyticBox {
            min: [-1.0; 3],
            max: [1.0; 3],
            interior_allowed: false,
        },
    );
    c.transform.translation[0] = -1e308;
    let mut set = ExternalColliderSet::empty(0.0);
    set.colliders.push(c);
    let validated = validate_collider_set(&set).unwrap();
    let q = query_point(validated.get("overflow").unwrap(), [1e308, 0.0, 0.0]);
    assert_eq!(q.sign, SignedStatus::Unknown);
    assert!(!q.min_distance_m.is_finite());

    let vertices = vec![[0.0; 3], [1e308, 0.0, 0.0], [0.0, 1e308, 0.0]];
    assert!(matches!(
        validate_collider_set(&open_patch(vertices, vec![[0, 1, 2]])),
        Err(ExternalContactError::InvalidMesh { .. })
    ));
}
