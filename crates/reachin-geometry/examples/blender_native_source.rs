//! Test bridge for plugins/blender/test_native_source.py. No FFI or garment generation.
use reachin_body::{
    host_rig::{HostPose, HostRigV1, JointSide},
    semantic::{BodySemanticV1, PoseDeclaration, SemanticSide},
};
use reachin_geometry::rig_transfer::{
    TransferPolicy, VertexBindingInput, transfer_rig_to_lod0, verify_pose_side_and_readback,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    semantic: BodySemanticV1,
    semantic_revision: u32,
    rig: HostRigV1,
    pose: HostPose,
    expected_topology: String,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Probe {
        semantic,
        semantic_revision,
        rig,
        pose,
        expected_topology,
    } = serde_json::from_reader(std::io::stdin().lock())?;
    rig.require_external_host_rig()?;
    rig.validate_pose(&pose)?;
    let doc = semantic.input();
    let input = rig.as_input();
    if doc.source != input.source
        || doc.semantic_revision != semantic_revision
        || doc.pose != PoseDeclaration::NeutralBind
    {
        return Err("neutral identity or revision mismatch".into());
    }
    // This probe accepts Blender world metres, left +X, up +Z, forward -Y.
    for (point, canonical) in [
        ([0., 0., 0.], [0., 0., 0.]),
        ([1., 2., 3.], [1., 3., -2.]),
        ([0., 1., 0.], [0., 0., -1.]),
    ] {
        if doc.frame.to_canonical_m(point)? != canonical {
            return Err("unsupported neutral frame".into());
        }
    }
    let mesh = &input.bind_mesh;
    let positions = (0..mesh.positions.len())
        .map(|i| rig.evaluate_source_vertex(i, &pose))
        .collect::<Result<Vec<_>, _>>()?;

    // Identity corner witnesses exercise existing strict transfer without
    // claiming correspondence to any garment or manufactured LOD.
    let mut bindings = Vec::new();
    let mut bind = Vec::new();
    let mut posed = Vec::new();
    for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        for (k, &index) in tri.iter().enumerate() {
            let i = index as usize;
            let side = match mesh.vertex_sides[i] {
                JointSide::Left => SemanticSide::Left,
                JointSide::Right => SemanticSide::Right,
                _ => return Err("explicit vertex side required".into()),
            };
            let mut barycentric = [0.; 3];
            barycentric[k] = 1.;
            bindings.push(VertexBindingInput::SourceTriangle {
                source_triangle: t as u32,
                source_vertices: *tri,
                barycentric,
                side,
                bind_position: mesh.positions[i],
                seam_ancestor: None,
            });
            bind.push(mesh.positions[i]);
            posed.push(positions[i]);
        }
    }
    let policy = TransferPolicy {
        expected_topology_sha256: Some(expected_topology),
        fail_on_unavailable: true,
        ..Default::default()
    };
    let receipt = transfer_rig_to_lod0(&rig, &bindings, std::slice::from_ref(&pose), &policy)?;
    let report = verify_pose_side_and_readback(&rig, &receipt, &bind, &pose, Some(&posed), 1e-5)?;
    println!(
        "{}",
        json!({
            "positions": positions, "digest": receipt.source_rig_sha256,
            "checked_corners": report.checked_vertices,
            "transfer_error_m": report.max_readback_error_m,
        })
    );
    Ok(())
}
