//! Integration test verifying #220 default static-asset byte parity and
//! corner-split rig transfer against real generated single-leg LODs.

use glam::{DMat4, DVec3};
use reachin_body::host_rig::{
    HOST_RIG_VERSION, HostBindMesh, HostJoint, HostRigInput, HostRigOrigin, HostRigV1,
    JointInfluence, JointSide, compute_topology_sha256,
};
use reachin_body::semantic::{NeutralAsset, SemanticSide};
use reachin_core::{CutType, Recipe};
use reachin_export::{StaticBody, generate_static_assets};
use reachin_geometry::rig_transfer::{
    TransferPolicy, VertexBindingInput, transfer_across_corner_split, transfer_rig_to_lod0,
    transfer_to_retained_lod,
};
use reachin_geometry::generate_single_leg_assets_with_retained_reference;
use serde_json::Value;

const BLACK_RECIPE: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const EXPECTED_JSON: &str = include_str!("../../../../validation/asset-v1/expected.json");

#[test]
fn default_static_assets_keep_exact_asset_v1_parity() {
    let recipe = Recipe::from_json(BLACK_RECIPE).unwrap();
    let expected: Value = serde_json::from_str(EXPECTED_JSON).unwrap();
    let out = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    let lod0 = out.lods[0].mesh();
    let crc = format!("{:08x}", crc32fast::hash(bytemuck::cast_slice(&lod0.indices)));
    assert_eq!(crc, expected["index_crc32"].as_str().unwrap());
    assert_eq!(lod0.vertices.len(), expected["vertex_count"].as_u64().unwrap() as usize);
    assert_eq!(lod0.tri_count(), expected["triangles"].as_u64().unwrap() as usize);
}

#[test]
fn single_leg_retained_lods_transfer_without_spatial_projection() {
    let mut recipe = Recipe::from_json(BLACK_RECIPE).unwrap();
    recipe.silhouette.cut_type = CutType::OverKnee;
    recipe.silhouette.s_end = 0.62;
    recipe.silhouette.open_toe = true;
    recipe.export.fit_basis = reachin_core::ExportFitBasis::TargetNeutral;
    recipe.silhouette.thigh_squish = 0.0;
    let (assets, _source, _faces, retained) = generate_single_leg_assets_with_retained_reference(
        &recipe,
        reachin_core::leg_override::LegSide::Left,
    )
    .unwrap();
    let raw0 = &assets.lod0;
    // Build a synthetic external host rig covering 1 triangle for provenance smoke check.
    let p0 = raw0.vertices[raw0.indices[0] as usize].position;
    let p1 = raw0.vertices[raw0.indices[1] as usize].position;
    let p2 = raw0.vertices[raw0.indices[2] as usize].position;
    let bind = DMat4::from_translation(DVec3::ZERO);
    let indices = vec![0, 1, 2];
    let rig = HostRigV1::try_from(HostRigInput {
        version: HOST_RIG_VERSION,
        origin: HostRigOrigin::ExternalHost,
        source: NeutralAsset {
            mesh_id: "single_leg_test".into(),
            mesh_revision: 1,
            neutral_pose_id: "bind".into(),
            neutral_pose_revision: 1,
        },
        rig_id: "ext_smoke_rig".into(),
        rig_revision: 1,
        joints: vec![HostJoint {
            id: "ext_thigh_l".into(),
            parent_id: None,
            side: JointSide::Left,
            bind_world_matrix: bind.to_cols_array(),
            inverse_bind_matrix: bind.inverse().to_cols_array(),
        }],
        bind_mesh: HostBindMesh {
            positions: vec![
                [p0[0] as f64, p0[1] as f64, p0[2] as f64],
                [p1[0] as f64, p1[1] as f64, p1[2] as f64],
                [p2[0] as f64, p2[1] as f64, p2[2] as f64],
            ],
            indices: indices.clone(),
            vertex_sides: vec![JointSide::Left; 3],
            topology_sha256: compute_topology_sha256(3, &indices),
        },
        vertex_influences: vec![
            vec![JointInfluence { joint_id: "ext_thigh_l".into(), weight: 1.0 }];
            3
        ],
        shape_targets: vec![],
    })
    .unwrap();

    let mut bindings = Vec::with_capacity(raw0.vertices.len());
    for (vi, v) in raw0.vertices.iter().enumerate() {
        let p = [v.position[0] as f64, v.position[1] as f64, v.position[2] as f64];
        if vi == raw0.indices[0] as usize
            || vi == raw0.indices[1] as usize
            || vi == raw0.indices[2] as usize
        {
            let b = if vi == raw0.indices[0] as usize {
                [1.0, 0.0, 0.0]
            } else if vi == raw0.indices[1] as usize {
                [0.0, 1.0, 0.0]
            } else {
                [0.0, 0.0, 1.0]
            };
            bindings.push(VertexBindingInput::SourceTriangle {
                source_triangle: 0,
                source_vertices: [0, 1, 2],
                barycentric: b,
                side: SemanticSide::Left,
                bind_position: p,
                seam_ancestor: None,
            });
        } else {
            bindings.push(VertexBindingInput::Unbound {
                side: SemanticSide::Left,
                reason: reachin_geometry::rig_transfer::UnavailableReason::MissingBinding,
            });
        }
    }
    let lod0_rig = transfer_rig_to_lod0(&rig, &bindings, &[], &TransferPolicy::default()).unwrap();
    assert_eq!(lod0_rig.bound_count, 3);
    assert_eq!(lod0_rig.unavailable_count, raw0.vertices.len() - 3);

    let lod1_rig = transfer_to_retained_lod(1, raw0, &lod0_rig, &assets.lod1, &retained.lod1, false).unwrap();
    assert_eq!(lod1_rig.vertices.len(), assets.lod1.vertices.len());
    assert!(lod1_rig.vertices.iter().all(|v| v.side == SemanticSide::Left));

    let lod2_rig = transfer_to_retained_lod(2, raw0, &lod0_rig, &assets.lod2, &retained.lod2, false).unwrap();
    assert_eq!(lod2_rig.vertices.len(), assets.lod2.vertices.len());
    assert!(lod2_rig.vertices.iter().all(|v| v.side == SemanticSide::Left));

    // Corner split transfer on actual tangent-split mesh from generate_static_assets.
    let compiled = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    let bilateral_raw0 = &compiled.assets.lod0;
    let bilateral_split0 = compiled.lods[0].mesh();
    let p_a = bilateral_raw0.vertices[bilateral_raw0.indices[0] as usize].position;
    let p_b = bilateral_raw0.vertices[bilateral_raw0.indices[1] as usize].position;
    let p_c = bilateral_raw0.vertices[bilateral_raw0.indices[2] as usize].position;
    let b_indices = vec![0, 1, 2];
    let b_rig = HostRigV1::try_from(HostRigInput {
        version: HOST_RIG_VERSION,
        origin: HostRigOrigin::ExternalHost,
        source: NeutralAsset {
            mesh_id: "bilateral_split_test".into(),
            mesh_revision: 1,
            neutral_pose_id: "bind".into(),
            neutral_pose_revision: 1,
        },
        rig_id: "ext_split_rig".into(),
        rig_revision: 1,
        joints: vec![HostJoint {
            id: "ext_thigh_l".into(),
            parent_id: None,
            side: JointSide::Left,
            bind_world_matrix: bind.to_cols_array(),
            inverse_bind_matrix: bind.inverse().to_cols_array(),
        }],
        bind_mesh: HostBindMesh {
            positions: vec![
                [p_a[0] as f64, p_a[1] as f64, p_a[2] as f64],
                [p_b[0] as f64, p_b[1] as f64, p_b[2] as f64],
                [p_c[0] as f64, p_c[1] as f64, p_c[2] as f64],
            ],
            indices: b_indices.clone(),
            vertex_sides: vec![JointSide::Left; 3],
            topology_sha256: compute_topology_sha256(3, &b_indices),
        },
        vertex_influences: vec![
            vec![JointInfluence { joint_id: "ext_thigh_l".into(), weight: 1.0 }];
            3
        ],
        shape_targets: vec![],
    })
    .unwrap();
    let mut b_bindings = Vec::with_capacity(bilateral_raw0.vertices.len());
    for (vi, v) in bilateral_raw0.vertices.iter().enumerate() {
        let p = [v.position[0] as f64, v.position[1] as f64, v.position[2] as f64];
        if vi == bilateral_raw0.indices[0] as usize
            || vi == bilateral_raw0.indices[1] as usize
            || vi == bilateral_raw0.indices[2] as usize
        {
            let b = if vi == bilateral_raw0.indices[0] as usize {
                [1.0, 0.0, 0.0]
            } else if vi == bilateral_raw0.indices[1] as usize {
                [0.0, 1.0, 0.0]
            } else {
                [0.0, 0.0, 1.0]
            };
            b_bindings.push(VertexBindingInput::SourceTriangle {
                source_triangle: 0,
                source_vertices: [0, 1, 2],
                barycentric: b,
                side: SemanticSide::Left,
                bind_position: p,
                seam_ancestor: None,
            });
        } else {
            b_bindings.push(VertexBindingInput::Unbound {
                side: SemanticSide::Left,
                reason: reachin_geometry::rig_transfer::UnavailableReason::MissingBinding,
            });
        }
    }
    let b_raw_rig = transfer_rig_to_lod0(&b_rig, &b_bindings, &[], &TransferPolicy::default()).unwrap();
    let split_rig = transfer_across_corner_split(bilateral_raw0, &b_raw_rig, bilateral_split0).unwrap();
    assert_eq!(split_rig.vertices.len(), bilateral_split0.vertices.len());
    assert!(split_rig.bound_count >= b_raw_rig.bound_count);
    assert!(split_rig.vertices.iter().all(|v| v.side == SemanticSide::Left));
}
