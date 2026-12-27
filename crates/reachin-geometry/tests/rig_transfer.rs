use glam::{DMat4, DQuat, DVec3};
use reachin_body::host_rig::{
    HOST_RIG_VERSION, HostBindMesh, HostJoint, HostRigInput, HostRigOrigin, HostRigV1,
    HostShapeTarget, JointInfluence, JointSide, ShapeVertexDelta, compute_topology_sha256,
};
use reachin_body::semantic::NeutralAsset;
use reachin_geometry::render_subdivision::{LinearSubdivisionPlan, SubdivisionLimits};
use reachin_geometry::rig_transfer::{
    BridgeAnchor, BridgeRegionKind, HostQuantization, SeamAncestor, SeamAncestorKind,
    TransferPolicy, UnavailableReason, VertexBindingInput, VertexRigStatus,
    transfer_across_corner_split, transfer_across_subdivision, transfer_rig_to_lod0,
    transfer_to_retained_lod, verify_pose_side_and_readback,
};
use reachin_geometry::{FaceRetention, GarmentVertex, GeneratedMesh};

fn two_bone_bilateral_rig() -> HostRigV1 {
    let pelvis = DMat4::from_translation(DVec3::new(0.0, 0.9, 0.0));
    let thigh_l = DMat4::from_translation(DVec3::new(0.1, 0.5, 0.0));
    let thigh_r = DMat4::from_translation(DVec3::new(-0.1, 0.5, 0.0));
    let indices = vec![0, 1, 2, 3, 4, 5];
    HostRigV1::try_from(HostRigInput {
        version: HOST_RIG_VERSION,
        origin: HostRigOrigin::ExternalHost,
        source: NeutralAsset {
            mesh_id: "body_a".into(),
            mesh_revision: 1,
            neutral_pose_id: "bind".into(),
            neutral_pose_revision: 1,
        },
        rig_id: "external_bilateral_v1".into(),
        rig_revision: 1,
        joints: vec![
            HostJoint {
                id: "Custom_Pelvis".into(),
                parent_id: None,
                side: JointSide::Center,
                bind_world_matrix: pelvis.to_cols_array(),
                inverse_bind_matrix: pelvis.inverse().to_cols_array(),
            },
            HostJoint {
                id: "L_Thigh_Twist_Custom".into(),
                parent_id: Some("Custom_Pelvis".into()),
                side: JointSide::Left,
                bind_world_matrix: thigh_l.to_cols_array(),
                inverse_bind_matrix: thigh_l.inverse().to_cols_array(),
            },
            HostJoint {
                id: "R_Thigh_Twist_Custom".into(),
                parent_id: Some("Custom_Pelvis".into()),
                side: JointSide::Right,
                bind_world_matrix: thigh_r.to_cols_array(),
                inverse_bind_matrix: thigh_r.inverse().to_cols_array(),
            },
        ],
        bind_mesh: HostBindMesh {
            positions: vec![
                [0.10, 0.80, 0.0],
                [0.18, 0.50, 0.0],
                [0.08, 0.45, 0.0],
                [-0.10, 0.80, 0.0],
                [-0.18, 0.50, 0.0],
                [-0.08, 0.45, 0.0],
            ],
            indices: indices.clone(),
            vertex_sides: vec![
                JointSide::Left,
                JointSide::Left,
                JointSide::Left,
                JointSide::Right,
                JointSide::Right,
                JointSide::Right,
            ],
            topology_sha256: compute_topology_sha256(6, &indices),
        },
        vertex_influences: vec![
            vec![
                JointInfluence { joint_id: "Custom_Pelvis".into(), weight: 0.7 },
                JointInfluence { joint_id: "L_Thigh_Twist_Custom".into(), weight: 0.3 },
            ],
            vec![JointInfluence { joint_id: "L_Thigh_Twist_Custom".into(), weight: 1.0 }],
            vec![
                JointInfluence { joint_id: "Custom_Pelvis".into(), weight: 0.2 },
                JointInfluence { joint_id: "L_Thigh_Twist_Custom".into(), weight: 0.8 },
            ],
            vec![
                JointInfluence { joint_id: "Custom_Pelvis".into(), weight: 0.7 },
                JointInfluence { joint_id: "R_Thigh_Twist_Custom".into(), weight: 0.3 },
            ],
            vec![JointInfluence { joint_id: "R_Thigh_Twist_Custom".into(), weight: 1.0 }],
            vec![
                JointInfluence { joint_id: "Custom_Pelvis".into(), weight: 0.2 },
                JointInfluence { joint_id: "R_Thigh_Twist_Custom".into(), weight: 0.8 },
            ],
        ],
        shape_targets: vec![HostShapeTarget {
            id: "quad_bulge".into(),
            deltas: vec![
                ShapeVertexDelta { vertex: 1, position_delta: [0.0, 0.0, 0.01], normal_delta: None },
                ShapeVertexDelta { vertex: 4, position_delta: [0.0, 0.0, 0.02], normal_delta: None },
            ],
        }],
    })
    .unwrap()
}

fn make_vertex(pos: [f32; 3], uv: [f32; 2]) -> GarmentVertex {
    GarmentVertex {
        position: pos,
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
        stretch: 1.0,
        s_param: 0.5,
        joints: [0; 4],
        weights: [1.0, 0.0, 0.0, 0.0],
    }
}

#[test]
fn analytic_barycentric_lbs_shape_and_crossed_pose_preserve_sides() {
    let rig = two_bone_bilateral_rig();
    let mesh = &rig.as_input().bind_mesh;
    let bary = [0.25, 0.5, 0.25];
    let p_left = DVec3::from_array(mesh.positions[0]) * bary[0]
        + DVec3::from_array(mesh.positions[1]) * bary[1]
        + DVec3::from_array(mesh.positions[2]) * bary[2];
    let bindings = vec![
        VertexBindingInput::SourceTriangle {
            source_triangle: 0,
            source_vertices: [0, 1, 2],
            barycentric: bary,
            side: reachin_body::semantic::SemanticSide::Left,
            bind_position: p_left.to_array(),
            seam_ancestor: Some(SeamAncestor {
                kind: SeamAncestorKind::UvSeam,
                ancestor_id: 7,
            }),
        },
        VertexBindingInput::SourceTriangle {
            source_triangle: 1,
            source_vertices: [3, 4, 5],
            barycentric: bary,
            side: reachin_body::semantic::SemanticSide::Right,
            bind_position: (DVec3::from_array(mesh.positions[3]) * bary[0]
                + DVec3::from_array(mesh.positions[4]) * bary[1]
                + DVec3::from_array(mesh.positions[5]) * bary[2])
            .to_array(),
            seam_ancestor: None,
        },
    ];

    // Crossed-leg pose: left and right legs rotate toward each other and cross in space.
    let mut crossed = rig.bind_pose();
    crossed.joint_world_matrices.insert(
        "L_Thigh_Twist_Custom".into(),
        DMat4::from_rotation_translation(DQuat::from_rotation_z(-0.7), DVec3::new(-0.02, 0.5, 0.0))
            .to_cols_array(),
    );
    crossed.joint_world_matrices.insert(
        "R_Thigh_Twist_Custom".into(),
        DMat4::from_rotation_translation(DQuat::from_rotation_z(0.7), DVec3::new(0.02, 0.5, 0.02))
            .to_cols_array(),
    );
    crossed.shape_weights.insert("quad_bulge".into(), 0.75);

    let policy = TransferPolicy {
        fail_on_unavailable: true,
        ..TransferPolicy::default()
    };
    let transferred = transfer_rig_to_lod0(&rig, &bindings, &[crossed.clone()], &policy).unwrap();
    assert_eq!(transferred.bound_count, 2);
    assert!(transferred.max_weight_norm_error <= 1e-6);
    assert!(transferred.max_bind_readback_error_m <= 1e-5);

    let p_right = DVec3::from_array(mesh.positions[3]) * bary[0]
        + DVec3::from_array(mesh.positions[4]) * bary[1]
        + DVec3::from_array(mesh.positions[5]) * bary[2];
    // Compare against the exact single-point LBS + shape evaluation using the
    // analytically interpolated weights and deltas on the barycentric bind point.
    let exp0 = rig
        .evaluate_point(
            p_left.to_array(),
            &[
                JointInfluence {
                    joint_id: "Custom_Pelvis".into(),
                    weight: 0.7 * bary[0] + 0.2 * bary[2],
                },
                JointInfluence {
                    joint_id: "L_Thigh_Twist_Custom".into(),
                    weight: 0.3 * bary[0] + 1.0 * bary[1] + 0.8 * bary[2],
                },
            ],
            &[("quad_bulge", [0.0, 0.0, 0.01 * bary[1]])],
            &crossed,
        )
        .unwrap();
    let exp1 = rig
        .evaluate_point(
            p_right.to_array(),
            &[
                JointInfluence {
                    joint_id: "Custom_Pelvis".into(),
                    weight: 0.7 * bary[0] + 0.2 * bary[2],
                },
                JointInfluence {
                    joint_id: "R_Thigh_Twist_Custom".into(),
                    weight: 0.3 * bary[0] + 1.0 * bary[1] + 0.8 * bary[2],
                },
            ],
            &[("quad_bulge", [0.0, 0.0, 0.02 * bary[1]])],
            &crossed,
        )
        .unwrap();
    let bind_pts = [p_left.to_array(), p_right.to_array()];
    let report = verify_pose_side_and_readback(
        &rig,
        &transferred,
        &bind_pts,
        &crossed,
        Some(&[exp0, exp1]),
        1e-5,
    )
    .unwrap();
    assert_eq!(report.checked_vertices, 2);
    assert_eq!(report.cross_side_violations, 0);
}

#[test]
fn over_16_joints_quantization_and_truncation_budget() {
    let mut joints = Vec::new();
    for i in 0..24usize {
        let bind = DMat4::from_translation(DVec3::new(0.02 * i as f64, 0.0, 0.0));
        joints.push(HostJoint {
            id: format!("BONE_{i:02}_L"),
            parent_id: (i > 0).then(|| format!("BONE_{:02}_L", i - 1)),
            side: JointSide::Left,
            bind_world_matrix: bind.to_cols_array(),
            inverse_bind_matrix: bind.inverse().to_cols_array(),
        });
    }
    let indices = vec![0, 1, 2];
    let six_equal: Vec<JointInfluence> = (18..24)
        .map(|i| JointInfluence {
            joint_id: format!("BONE_{i:02}_L"),
            weight: 1.0 / 6.0,
        })
        .collect();
    let rig = HostRigV1::try_from(HostRigInput {
        version: HOST_RIG_VERSION,
        origin: HostRigOrigin::ExternalHost,
        source: NeutralAsset {
            mesh_id: "m".into(),
            mesh_revision: 1,
            neutral_pose_id: "p".into(),
            neutral_pose_revision: 1,
        },
        rig_id: "ext_24".into(),
        rig_revision: 1,
        joints,
        bind_mesh: HostBindMesh {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            indices: indices.clone(),
            vertex_sides: vec![JointSide::Left; 3],
            topology_sha256: compute_topology_sha256(3, &indices),
        },
        vertex_influences: vec![six_equal.clone(), six_equal.clone(), six_equal],
        shape_targets: vec![],
    })
    .unwrap();
    let bindings = vec![VertexBindingInput::SourceTriangle {
        source_triangle: 0,
        source_vertices: [0, 1, 2],
        barycentric: [1.0, 0.0, 0.0],
        side: reachin_body::semantic::SemanticSide::Left,
        bind_position: [0.0, 0.0, 0.0],
        seam_ancestor: None,
    }];
    let mut pose = rig.bind_pose();
    pose.joint_world_matrices.insert(
        "BONE_23_L".into(),
        DMat4::from_translation(DVec3::new(0.46 + 0.05, 0.0, 0.0)).to_cols_array(),
    );

    // Unlimited + Unorm8 records quantization error while preserving all 6 exact weights.
    let q_policy = TransferPolicy {
        max_influences: None,
        quantization: HostQuantization::Unorm8,
        fail_on_unavailable: true,
        ..TransferPolicy::default()
    };
    let ok = transfer_rig_to_lod0(&rig, &bindings, &[pose.clone()], &q_policy).unwrap();
    assert_eq!(ok.vertices[0].influences.len(), 6);
    assert_eq!(ok.vertices[0].dropped_weight, 0.0);
    let q = ok.vertices[0].quantization.as_ref().unwrap();
    assert!(q.max_weight_error > 0.0);
    assert!(q.max_position_error_m > 0.0);

    // Capping 6 equal weights to 4 drops 1/3 > 0.05 budget -> rejected!
    let cap_policy = TransferPolicy {
        max_influences: Some(4),
        max_truncation_loss: 0.05,
        fail_on_unavailable: true,
        ..TransferPolicy::default()
    };
    assert!(transfer_rig_to_lod0(&rig, &bindings, &[pose], &cap_policy).is_err());
}

#[test]
fn subdivision_retained_lod_corner_split_and_negative_controls() {
    let rig = two_bone_bilateral_rig();
    let m = &rig.as_input().bind_mesh;
    let bindings = vec![
        VertexBindingInput::SourceTriangle {
            source_triangle: 0,
            source_vertices: [0, 1, 2],
            barycentric: [1.0, 0.0, 0.0],
            side: reachin_body::semantic::SemanticSide::Left,
            bind_position: m.positions[0],
            seam_ancestor: Some(SeamAncestor { kind: SeamAncestorKind::UvSeam, ancestor_id: 1 }),
        },
        VertexBindingInput::SourceTriangle {
            source_triangle: 0,
            source_vertices: [0, 1, 2],
            barycentric: [0.0, 1.0, 0.0],
            side: reachin_body::semantic::SemanticSide::Left,
            bind_position: m.positions[1],
            seam_ancestor: None,
        },
        VertexBindingInput::SourceTriangle {
            source_triangle: 0,
            source_vertices: [0, 1, 2],
            barycentric: [0.0, 0.0, 1.0],
            side: reachin_body::semantic::SemanticSide::Left,
            bind_position: m.positions[2],
            seam_ancestor: None,
        },
        // Cross-toe bridge with valid same-side anchors (1 and 2).
        VertexBindingInput::ConstrainedBridge {
            region: BridgeRegionKind::CrossToeBridge,
            side: reachin_body::semantic::SemanticSide::Left,
            bind_position: [0.13, 0.47, 0.0],
            anchors: vec![
                BridgeAnchor { garment_vertex: 1, weight: 0.5 },
                BridgeAnchor { garment_vertex: 2, weight: 0.5 },
            ],
            seam_ancestor: Some(SeamAncestor { kind: SeamAncestorKind::ToeClosureRidge, ancestor_id: 9 }),
        },
    ];
    let policy = TransferPolicy {
        max_pose_prediction_spread_m: 0.02,
        ..TransferPolicy::default()
    };
    let lod0_rig = transfer_rig_to_lod0(&rig, &bindings, &[rig.bind_pose()], &policy).unwrap();
    assert_eq!(lod0_rig.bound_count, 4);

    // Subdivision (4x) on the first triangle.
    let sub_plan = LinearSubdivisionPlan::new(&[0, 1, 2], 3, 1, SubdivisionLimits::default()).unwrap();
    let coarse3 = transfer_rig_to_lod0(&rig, &bindings[..3], &[], &policy).unwrap();
    let sub_rig = transfer_across_subdivision(
        &rig,
        &coarse3,
        &m.positions[..3],
        &sub_plan,
        &policy,
        &[],
    )
    .unwrap();
    assert_eq!(sub_rig.bound_count, 6);

    // Retained LOD1: triangle 0 retained, extra vertex 3 lost -> Unavailable(LodSimplificationLost).
    let raw0 = GeneratedMesh {
        name: "raw0".into(),
        vertices: vec![
            make_vertex([0.10, 0.80, 0.0], [0.0, 0.0]),
            make_vertex([0.18, 0.50, 0.0], [1.0, 0.0]),
            make_vertex([0.08, 0.45, 0.0], [0.0, 1.0]),
            make_vertex([0.13, 0.47, 0.0], [0.5, 0.5]),
        ],
        indices: vec![0, 1, 2],
        quads: vec![],
        squish_morph_deltas: vec![],
    };
    let lod1 = GeneratedMesh {
        name: "lod1".into(),
        vertices: vec![
            raw0.vertices[0],
            raw0.vertices[1],
            raw0.vertices[2],
            make_vertex([0.5, 0.5, 0.5], [0.2, 0.2]),
        ],
        indices: vec![0, 1, 2],
        quads: vec![],
        squish_morph_deltas: vec![],
    };
    let lod1_rig = transfer_to_retained_lod(
        1,
        &raw0,
        &lod0_rig,
        &lod1,
        &[FaceRetention::Retained { output_triangle: 0 }],
        false,
    )
    .unwrap();
    assert_eq!(lod1_rig.bound_count, 3);
    assert_eq!(lod1_rig.unavailable_count, 1);
    assert!(matches!(
        lod1_rig.vertices[3].status,
        VertexRigStatus::Unavailable {
            reason: UnavailableReason::LodSimplificationLost { .. }
        }
    ));

    // Corner split preserves seam ancestor & identical weights across duplicated UV seam corners.
    let raw_seam = GeneratedMesh {
        name: "raw_seam".into(),
        vertices: vec![
            make_vertex([0.10, 0.80, 0.0], [0.0, 0.0]),
            make_vertex([0.18, 0.50, 0.0], [1.0, 0.0]),
            make_vertex([0.08, 0.45, 0.0], [0.0, 1.0]),
            make_vertex([0.13, 0.47, 0.0], [0.5, 0.5]),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        quads: vec![],
        squish_morph_deltas: vec![],
    };
    let split = GeneratedMesh {
        name: "split".into(),
        vertices: vec![
            raw_seam.vertices[0],
            raw_seam.vertices[1],
            raw_seam.vertices[2],
            raw_seam.vertices[3],
            raw_seam.vertices[0],
        ],
        indices: vec![0, 1, 2, 4, 2, 3],
        quads: vec![],
        squish_morph_deltas: vec![],
    };
    let split_rig = transfer_across_corner_split(&raw_seam, &lod0_rig, &split).unwrap();
    assert_eq!(split_rig.vertices[0].influences, split_rig.vertices[4].influences);
    assert_eq!(split_rig.vertices[0].seam_ancestor, split_rig.vertices[4].seam_ancestor);

    // Negative controls:
    // 1. Cross-side binding rejected / marked unavailable.
    let bad_side = vec![VertexBindingInput::SourceTriangle {
        source_triangle: 1,
        source_vertices: [3, 4, 5],
        barycentric: [1.0, 0.0, 0.0],
        side: reachin_body::semantic::SemanticSide::Left,
        bind_position: m.positions[3],
        seam_ancestor: None,
    }];
    let res = transfer_rig_to_lod0(&rig, &bad_side, &[], &policy).unwrap();
    assert!(matches!(
        res.vertices[0].status,
        VertexRigStatus::Unavailable {
            reason: UnavailableReason::CrossSideBinding { .. }
        }
    ));
    // 2. Topology change rejected.
    let bad_topo = vec![VertexBindingInput::SourceTriangle {
        source_triangle: 0,
        source_vertices: [0, 2, 1],
        barycentric: [1.0, 0.0, 0.0],
        side: reachin_body::semantic::SemanticSide::Left,
        bind_position: m.positions[0],
        seam_ancestor: None,
    }];
    let res = transfer_rig_to_lod0(&rig, &bad_topo, &[], &policy).unwrap();
    assert!(matches!(
        res.vertices[0].status,
        VertexRigStatus::Unavailable {
            reason: UnavailableReason::SourceTopologyChanged
        }
    ));
    // 3. Ambiguous bridge pose prediction rejected.
    let mut divergent = rig.bind_pose();
    divergent.joint_world_matrices.insert(
        "L_Thigh_Twist_Custom".into(),
        DMat4::from_translation(DVec3::new(0.1, 0.5 + 0.10, 0.0)).to_cols_array(),
    );
    let tight = TransferPolicy {
        max_pose_prediction_spread_m: 0.005,
        fail_on_unavailable: true,
        ..TransferPolicy::default()
    };
    assert!(transfer_rig_to_lod0(&rig, &bindings, &[divergent], &tight).is_err());

    // 4. ConstrainedBridge referencing a cross-side anchor fails closed / Unavailable.
    let cross_bridge = vec![
        VertexBindingInput::SourceTriangle {
            source_triangle: 1,
            source_vertices: [3, 4, 5],
            barycentric: [1.0, 0.0, 0.0],
            side: reachin_body::semantic::SemanticSide::Right,
            bind_position: m.positions[3],
            seam_ancestor: None,
        },
        VertexBindingInput::ConstrainedBridge {
            region: BridgeRegionKind::CrossToeBridge,
            side: reachin_body::semantic::SemanticSide::Left,
            bind_position: [0.0, 0.8, 0.0],
            anchors: vec![BridgeAnchor {
                garment_vertex: 0,
                weight: 1.0,
            }],
            seam_ancestor: None,
        },
    ];
    let res = transfer_rig_to_lod0(&rig, &cross_bridge, &[], &policy).unwrap();
    assert!(matches!(
        res.vertices[1].status,
        VertexRigStatus::Unavailable {
            reason: UnavailableReason::CrossSideBinding { .. }
        }
    ));
    assert!(transfer_rig_to_lod0(&rig, &cross_bridge, &[], &tight).is_err());

    // 5. Explicit Unbound reports MissingBinding and fails when fail_on_unavailable=true.
    let unbound = vec![VertexBindingInput::Unbound {
        side: reachin_body::semantic::SemanticSide::Left,
        reason: UnavailableReason::MissingBinding,
    }];
    let res = transfer_rig_to_lod0(&rig, &unbound, &[], &policy).unwrap();
    assert!(matches!(
        res.vertices[0].status,
        VertexRigStatus::Unavailable {
            reason: UnavailableReason::MissingBinding
        }
    ));
    assert!(transfer_rig_to_lod0(&rig, &unbound, &[], &tight).is_err());

    // 6. BundledReference origin rejected when require_external_host_rig=true.
    let mut bundled_in = rig.as_input().clone();
    bundled_in.origin = HostRigOrigin::BundledReference;
    let bundled_rig = HostRigV1::try_from(bundled_in).unwrap();
    assert!(transfer_rig_to_lod0(&bundled_rig, &bindings, &[], &TransferPolicy::default()).is_err());
}


fn direct_left_bindings(rig: &HostRigV1) -> [VertexBindingInput; 3] {
    std::array::from_fn(|index| VertexBindingInput::SourceTriangle {
        source_triangle: 0,
        source_vertices: [0, 1, 2],
        barycentric: std::array::from_fn(|corner| if corner == index { 1.0 } else { 0.0 }),
        side: reachin_body::semantic::SemanticSide::Left,
        bind_position: rig.as_input().bind_mesh.positions[index],
        seam_ancestor: None,
    })
}

#[test]
fn nested_bridge_is_unavailable_with_and_without_a_verification_pose() {
    let rig = two_bone_bilateral_rig();
    let mut bindings = direct_left_bindings(&rig).to_vec();
    for anchor in [0, 3] {
        bindings.push(VertexBindingInput::ConstrainedBridge {
            region: BridgeRegionKind::CrossToeBridge,
            side: reachin_body::semantic::SemanticSide::Left,
            bind_position: [0.13, 0.47, 0.0],
            anchors: vec![BridgeAnchor {
                garment_vertex: anchor,
                weight: 1.0,
            }],
            seam_ancestor: None,
        });
    }
    let pose = rig.bind_pose();
    let strict = TransferPolicy {
        fail_on_unavailable: true,
        ..TransferPolicy::default()
    };
    for poses in [&[][..], std::slice::from_ref(&pose)] {
        let mesh = transfer_rig_to_lod0(&rig, &bindings, poses, &TransferPolicy::default()).unwrap();
        assert_eq!(mesh.bound_count, 4);
        assert_eq!(mesh.vertices[3].status, VertexRigStatus::Bound);
        assert!(matches!(
            &mesh.vertices[4].status,
            VertexRigStatus::Unavailable {
                reason: UnavailableReason::UnreliableBridgeNeighborhood { detail },
            } if detail.contains("primary source triangle")
        ));
        assert!(mesh.vertices[4].influences.is_empty());
        let error = transfer_rig_to_lod0(&rig, &bindings, poses, &strict).unwrap_err();
        assert!(error.contains("bridge vertex 4"), "{error}");
    }
}

#[test]
fn retained_lod_rejects_unavailable_retained_source_in_strict_mode() {
    let rig = two_bone_bilateral_rig();
    let mut bindings = direct_left_bindings(&rig);
    bindings[1] = VertexBindingInput::Unbound {
        side: reachin_body::semantic::SemanticSide::Left,
        reason: UnavailableReason::MissingBinding,
    };
    let source = transfer_rig_to_lod0(&rig, &bindings, &[], &TransferPolicy::default()).unwrap();
    let raw = GeneratedMesh {
        name: "retained".into(),
        vertices: rig.as_input().bind_mesh.positions[..3]
            .iter()
            .map(|p| make_vertex(p.map(|c| c as f32), [0.0, 0.0]))
            .collect(),
        indices: vec![0, 1, 2],
        quads: vec![],
        squish_morph_deltas: vec![],
    };
    for lod in [1, 2] {
        let known = [FaceRetention::Retained { output_triangle: 0 }];
        let tolerant = transfer_to_retained_lod(lod, &raw, &source, &raw, &known, false).unwrap();
        assert_eq!(tolerant.bound_count, 2);
        assert_eq!(tolerant.vertices[1].status, source.vertices[1].status);
        assert_eq!(tolerant.source_rig_sha256, source.source_rig_sha256);
        let err = transfer_to_retained_lod(lod, &raw, &source, &raw, &known, true).unwrap_err();
        assert!(err.contains("vertex 1 has unavailable retained binding"), "{err}");
    }
}

#[test]
fn subdivision_and_pose_verification_reject_foreign_rig_receipts() {
    let rig = two_bone_bilateral_rig();
    let policy = TransferPolicy::default();
    let coarse = transfer_rig_to_lod0(&rig, &direct_left_bindings(&rig), &[], &policy).unwrap();
    let positions = &rig.as_input().bind_mesh.positions[..3];
    let plan = LinearSubdivisionPlan::new(&[0, 1, 2], 3, 1, SubdivisionLimits::default()).unwrap();
    let refined = transfer_across_subdivision(&rig, &coarse, positions, &plan, &policy, &[]).unwrap();
    assert_eq!(refined.bound_count, 6);
    assert_eq!(refined.source_rig_sha256, rig.digest_sha256().unwrap());

    let input = rig.as_input();
    let mut renamed = input.clone();
    renamed.rig_id.push_str("_other");
    let mut revised = input.clone();
    revised.rig_revision += 1;
    let mut retopologized = input.clone();
    retopologized.bind_mesh.indices.swap(1, 2);
    retopologized.bind_mesh.topology_sha256 = compute_topology_sha256(
        retopologized.bind_mesh.positions.len(),
        &retopologized.bind_mesh.indices,
    );
    let mut changed_weights = input.clone();
    changed_weights.vertex_influences[0][0].weight = 0.75;
    changed_weights.vertex_influences[0][1].weight = 0.25;
    for (other_input, reason) in [
        (renamed, "identity or revision"),
        (revised, "identity or revision"),
        (retopologized, "topology digest"),
        (changed_weights, "content digest"),
    ] {
        let other_rig = HostRigV1::try_from(other_input).unwrap();
        let err = transfer_across_subdivision(&other_rig, &coarse, positions, &plan, &policy, &[])
            .unwrap_err();
        assert!(err.contains(reason), "{err}");
        let err = verify_pose_side_and_readback(
            &other_rig, &coarse, positions, &other_rig.bind_pose(), None, 1e-5,
        )
        .unwrap_err();
        assert!(err.contains(reason), "{err}");
    }
}


#[test]
fn nonfinite_bind_inputs_never_produce_a_bound_vertex() {
    let rig = two_bone_bilateral_rig();
    let strict = TransferPolicy {
        fail_on_unavailable: true,
        ..TransferPolicy::default()
    };
    let mut direct = direct_left_bindings(&rig);
    let VertexBindingInput::SourceTriangle { bind_position, .. } = &mut direct[1] else {
        panic!("test requires primary source binding");
    };
    bind_position[0] = f64::NAN;
    let tolerant = transfer_rig_to_lod0(&rig, &direct, &[], &TransferPolicy::default()).unwrap();
    assert_eq!(
        tolerant.vertices[1].status,
        VertexRigStatus::Unavailable {
            reason: UnavailableReason::InvalidBindPosition,
        }
    );
    let err = transfer_rig_to_lod0(&rig, &direct, &[], &strict).unwrap_err();
    assert!(err.contains("InvalidBindPosition"), "{err}");

    let mut bridge = direct_left_bindings(&rig).to_vec();
    bridge.push(VertexBindingInput::ConstrainedBridge {
        region: BridgeRegionKind::CrossToeBridge,
        side: reachin_body::semantic::SemanticSide::Left,
        bind_position: [f64::NEG_INFINITY, 0.5, 0.0],
        anchors: vec![BridgeAnchor {
            garment_vertex: 0,
            weight: 1.0,
        }],
        seam_ancestor: None,
    });
    let err = transfer_rig_to_lod0(&rig, &bridge, &[], &strict).unwrap_err();
    assert!(err.contains("bridge vertex 3: InvalidBindPosition"), "{err}");

    let coarse = transfer_rig_to_lod0(&rig, &direct_left_bindings(&rig), &[], &strict).unwrap();
    let mut positions: [[f64; 3]; 3] = rig.as_input().bind_mesh.positions[..3].try_into().unwrap();
    positions[0][0] = f64::INFINITY;
    let plan = LinearSubdivisionPlan::new(&[0, 1, 2], 3, 1, SubdivisionLimits::default()).unwrap();
    let err = transfer_across_subdivision(&rig, &coarse, &positions, &plan, &strict, &[])
        .unwrap_err();
    assert!(err.contains("subdivided vertex 0: InvalidBindPosition"), "{err}");
}

#[test]
fn pose_readback_rejects_undefined_comparisons() {
    let rig = two_bone_bilateral_rig();
    let transferred =
        transfer_rig_to_lod0(&rig, &direct_left_bindings(&rig), &[], &TransferPolicy::default())
            .unwrap();
    let pose = rig.bind_pose();
    let positions: [[f64; 3]; 3] = rig.as_input().bind_mesh.positions[..3].try_into().unwrap();
    assert!(verify_pose_side_and_readback(
        &rig, &transferred, &positions, &pose, Some(&positions), 1e-9,
    ).is_ok());

    for limit in [f64::NAN, f64::INFINITY, -1e-9] {
        let err = verify_pose_side_and_readback(
            &rig, &transferred, &positions, &pose, Some(&positions), limit,
        ).unwrap_err();
        assert!(err.contains("tolerance must be finite and nonnegative"), "{err}");
    }
    let mut bad = positions;
    bad[1][1] = f64::NAN;
    let err = verify_pose_side_and_readback(
        &rig, &transferred, &positions, &pose, Some(&bad), 1e-9,
    ).unwrap_err();
    assert!(err.contains("non-finite expected posed readback position"), "{err}");
    let err = verify_pose_side_and_readback(
        &rig, &transferred, &bad, &pose, None, 1e-9,
    ).unwrap_err();
    assert!(err.contains("non-finite posed readback bind position"), "{err}");

    // Both operands are finite, but their Euclidean separation overflows.
    bad[1][1] = f64::MAX;
    let err = verify_pose_side_and_readback(
        &rig, &transferred, &positions, &pose, Some(&bad), f64::MAX,
    ).unwrap_err();
    assert!(err.contains("non-finite posed readback error"), "{err}");
}


#[test]
fn transfer_policy_rejects_invalid_numeric_limits() {
    let rig = two_bone_bilateral_rig();
    let bindings = direct_left_bindings(&rig);
    let coarse = transfer_rig_to_lod0(&rig, &bindings, &[], &TransferPolicy::default()).unwrap();
    let positions = &rig.as_input().bind_mesh.positions[..3];
    let plan = LinearSubdivisionPlan::new(&[0, 1, 2], 3, 1, SubdivisionLimits::default()).unwrap();
    let reject = |field: &str, policy: &TransferPolicy| {
        let err = transfer_rig_to_lod0(&rig, &bindings, &[], policy).unwrap_err();
        assert!(err.contains(field), "{err}");
        let err = transfer_across_subdivision(&rig, &coarse, positions, &plan, policy, &[])
            .unwrap_err();
        assert!(err.contains(field), "{err}");
    };
    for loss in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01, 1.01] {
        reject("max_truncation_loss", &TransferPolicy {
            max_truncation_loss: loss,
            ..TransferPolicy::default()
        });
    }
    for spread in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01] {
        reject("max_pose_prediction_spread_m", &TransferPolicy {
            max_pose_prediction_spread_m: spread,
            ..TransferPolicy::default()
        });
    }
    for (loss, spread) in [(0.0, 0.0), (1.0, 1.0)] {
        let policy = TransferPolicy {
            max_truncation_loss: loss,
            max_pose_prediction_spread_m: spread,
            ..TransferPolicy::default()
        };
        assert_eq!(transfer_rig_to_lod0(&rig, &bindings, &[], &policy).unwrap().bound_count, 3);
        assert_eq!(transfer_across_subdivision(&rig, &coarse, positions, &plan, &policy, &[]).unwrap().bound_count, 6);
    }
}
