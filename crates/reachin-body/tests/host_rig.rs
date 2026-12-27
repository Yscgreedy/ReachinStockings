use glam::{DMat4, DQuat, DVec3};
use reachin_body::host_rig::{
    HOST_RIG_VERSION, HostBindMesh, HostJoint, HostRigInput, HostRigOrigin, HostRigV1,
    HostShapeTarget, JointInfluence, JointSide, ShapeVertexDelta, compute_topology_sha256,
};
use reachin_body::semantic::NeutralAsset;

fn mat_cols(m: DMat4) -> [f64; 16] {
    m.to_cols_array()
}

fn sample_rig(origin: HostRigOrigin) -> HostRigV1 {
    let bind0 = DMat4::from_translation(DVec3::new(0.0, 0.0, 0.0));
    let bind1 = DMat4::from_translation(DVec3::new(0.1, 0.5, 0.0));
    let indices = vec![0, 1, 2];
    let topology_sha256 = compute_topology_sha256(3, &indices);
    HostRigV1::try_from(HostRigInput {
        version: HOST_RIG_VERSION,
        origin,
        source: NeutralAsset {
            mesh_id: "hero_body".into(),
            mesh_revision: 1,
            neutral_pose_id: "t_pose".into(),
            neutral_pose_revision: 1,
        },
        rig_id: "custom_host_rig_v1".into(),
        rig_revision: 1,
        joints: vec![
            HostJoint {
                id: "ROOT_custom".into(),
                parent_id: None,
                side: JointSide::Center,
                bind_world_matrix: mat_cols(bind0),
                inverse_bind_matrix: mat_cols(bind0.inverse()),
            },
            HostJoint {
                id: "DEF_thigh_twist_02_L".into(),
                parent_id: Some("ROOT_custom".into()),
                side: JointSide::Left,
                bind_world_matrix: mat_cols(bind1),
                inverse_bind_matrix: mat_cols(bind1.inverse()),
            },
        ],
        bind_mesh: HostBindMesh {
            positions: vec![[0.0, 0.0, 0.0], [0.2, 0.5, 0.0], [0.0, 1.0, 0.0]],
            indices,
            vertex_sides: vec![JointSide::Center, JointSide::Left, JointSide::Left],
            topology_sha256,
        },
        vertex_influences: vec![
            vec![JointInfluence {
                joint_id: "ROOT_custom".into(),
                weight: 1.0,
            }],
            vec![
                JointInfluence {
                    joint_id: "ROOT_custom".into(),
                    weight: 0.4,
                },
                JointInfluence {
                    joint_id: "DEF_thigh_twist_02_L".into(),
                    weight: 0.6,
                },
            ],
            vec![JointInfluence {
                joint_id: "DEF_thigh_twist_02_L".into(),
                weight: 1.0,
            }],
        ],
        shape_targets: vec![HostShapeTarget {
            id: "calf_flex".into(),
            deltas: vec![ShapeVertexDelta {
                vertex: 1,
                position_delta: [0.01, -0.02, 0.03],
                normal_delta: None,
            }],
        }],
    })
    .unwrap()
}

#[test]
fn host_rig_json_roundtrip_and_lbs_shape_evaluation() {
    let rig = sample_rig(HostRigOrigin::ExternalHost);
    rig.require_external_host_rig().unwrap();

    let json = rig.to_json_pretty().unwrap();
    let decoded = HostRigV1::from_json(&json).unwrap();
    assert_eq!(rig, decoded);

    // At bind pose, vertex 1 evaluates identically to bind position.
    let bind_pose = rig.bind_pose();
    let p_bind = rig.evaluate_source_vertex(1, &bind_pose).unwrap();
    assert!((DVec3::from_array(p_bind) - DVec3::new(0.2, 0.5, 0.0)).length() < 1e-12);

    // Rotate twist bone by 90 deg around Z and activate shape target at 0.5.
    let mut posed = rig.bind_pose();
    let rot = DMat4::from_rotation_translation(
        DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2),
        DVec3::new(0.1, 0.5, 0.0),
    );
    posed
        .joint_world_matrices
        .insert("DEF_thigh_twist_02_L".into(), mat_cols(rot));
    posed.shape_weights.insert("calf_flex".into(), 0.5);

    let actual = rig.evaluate_source_vertex(1, &posed).unwrap();
    let shaped = DVec3::new(0.205, 0.49, 0.015);
    let p0 = shaped;
    let p1 = (rot * (DMat4::from_translation(DVec3::new(-0.1, -0.5, 0.0)) * shaped.extend(1.0)))
        .truncate();
    let expected = p0 * 0.4 + p1 * 0.6;
    assert!((DVec3::from_array(actual) - expected).length() < 1e-12);
}

#[test]
fn host_rig_supports_over_16_joints_and_rejects_bundled_reference() {
    let mut joints = Vec::new();
    for i in 0..24usize {
        let parent = (i > 0).then(|| format!("custom_chain_{:02}", i - 1));
        let bind = DMat4::from_translation(DVec3::new(0.05 * i as f64, 0.0, 0.0));
        joints.push(HostJoint {
            id: format!("custom_chain_{i:02}"),
            parent_id: parent,
            side: JointSide::Left,
            bind_world_matrix: mat_cols(bind),
            inverse_bind_matrix: mat_cols(bind.inverse()),
        });
    }
    let indices = vec![0, 1, 2];
    let topology_sha256 = compute_topology_sha256(3, &indices);
    let six_infs: Vec<JointInfluence> = (18..24)
        .map(|i| JointInfluence {
            joint_id: format!("custom_chain_{i:02}"),
            weight: 1.0 / 6.0,
        })
        .collect();
    let rig = HostRigV1::try_from(HostRigInput {
        version: HOST_RIG_VERSION,
        origin: HostRigOrigin::ExternalHost,
        source: NeutralAsset {
            mesh_id: "chain_body".into(),
            mesh_revision: 1,
            neutral_pose_id: "bind".into(),
            neutral_pose_revision: 1,
        },
        rig_id: "chain_24".into(),
        rig_revision: 1,
        joints,
        bind_mesh: HostBindMesh {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            indices,
            vertex_sides: vec![JointSide::Left; 3],
            topology_sha256,
        },
        vertex_influences: vec![six_infs.clone(), six_infs.clone(), six_infs],
        shape_targets: vec![],
    })
    .unwrap();
    assert_eq!(rig.as_input().joints.len(), 24);
    assert_eq!(rig.as_input().vertex_influences[0].len(), 6);

    let bundled = sample_rig(HostRigOrigin::BundledReference);
    assert!(bundled.require_external_host_rig().is_err());

    let mut spoof = sample_rig(HostRigOrigin::ExternalHost).as_input().clone();
    spoof.rig_id = "ue5_lower_body_reference".into();
    let spoof = HostRigV1::try_from(spoof).unwrap();
    assert!(spoof.require_external_host_rig().is_err());
}

#[test]
fn host_rig_rejects_invalid_inputs_and_strict_json_violations() {
    let valid = sample_rig(HostRigOrigin::ExternalHost);
    let json = valid.to_json_pretty().unwrap();

    // Unknown field
    assert!(HostRigV1::from_json(&json.replacen("\"version\": 1,", "\"version\": 1, \"extra\": true,", 1)).is_err());
    // Duplicate key
    assert!(HostRigV1::from_json(&json.replacen("\"version\": 1,", "\"version\": 1, \"version\": 1,", 1)).is_err());
    // Wrong weight sum (> 1e-6)
    let mut bad = valid.as_input().clone();
    bad.vertex_influences[0][0].weight = 0.99999;
    assert!(HostRigV1::try_from(bad).is_err());
    // Bad topology hash
    let mut bad = valid.as_input().clone();
    bad.bind_mesh.topology_sha256 = "deadbeef".into();
    assert!(HostRigV1::try_from(bad).is_err());
    // Bad IBM
    let mut bad = valid.as_input().clone();
    bad.joints[1].inverse_bind_matrix[12] = 999.0;
    assert!(HostRigV1::try_from(bad).is_err());
    // Cyclic parent hierarchy
    let mut bad = valid.as_input().clone();
    bad.joints[0].parent_id = Some("DEF_thigh_twist_02_L".into());
    assert!(HostRigV1::try_from(bad).is_err());
}
