//! Opt-in native host attachment of one production LOD0 stocking.
//!
//! The declared external host rig must bind the exact neutral Standard reference
//! mesh. This is not a general arbitrary-body or nearest-surface transfer.
use reachin_body::{
    BodySource,
    host_rig::{HostPose, HostRigV1},
    semantic::{BodySemanticV1, PoseDeclaration, SemanticSide},
};
use reachin_core::{BuiltinMannequin, ExportFitBasis, Recipe, leg_override::LegSide};
use reachin_geometry::{
    generate_single_leg_assets_with_reference,
    rig_transfer::{
        TransferPolicy, TransferredRigMesh, bindings_from_source_faces,
        transfer_across_corner_split, transfer_rig_to_lod0,
    },
};
use serde::{Deserialize, Serialize};

use crate::StaticAssets;
use crate::static_assets::{compile_assets, validate_recipe};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeAttachmentProbe {
    pub version: u32,
    pub semantic: BodySemanticV1,
    pub semantic_revision: u32,
    pub expected_topology: String,
    pub rig: HostRigV1,
    pub pose: HostPose,
}

#[derive(Serialize)]
pub struct NativeAttachmentReceipt {
    pub schema: &'static str,
    pub semantic_revision: u32,
    pub side: LegSide,
    pub binding: TransferredRigMesh,
}

#[derive(Debug)]
pub enum AttachmentError {
    InvalidRecipe(String),
    InvalidBody(String),
    Generation(String),
}

fn validate_neutral_probe(probe: &NativeAttachmentProbe) -> Result<(), String> {
    if probe.version != 1 {
        return Err("unsupported native attachment probe version".into());
    }
    probe.rig.require_external_host_rig()?;
    probe.rig.validate_pose(&probe.pose)?;
    let semantic = probe.semantic.input();
    let rig = probe.rig.as_input();
    if semantic.source != rig.source
        || semantic.semantic_revision != probe.semantic_revision
        || semantic.pose != PoseDeclaration::NeutralBind
        || rig.bind_mesh.topology_sha256 != probe.expected_topology
    {
        return Err("neutral source identity, semantic revision or topology mismatch".into());
    }
    for (point, expected) in [
        ([0., 0., 0.], [0., 0., 0.]),
        ([1., 0., 0.], [1., 0., 0.]),
        ([0., 1., 0.], [0., 0., -1.]),
        ([0., 0., 1.], [0., 1., 0.]),
    ] {
        if semantic.frame.to_canonical_m(point)? != expected {
            return Err("unsupported neutral frame".into());
        }
    }
    let bind = probe.rig.bind_pose();
    if !bind
        .joint_world_matrices
        .keys()
        .eq(probe.pose.joint_world_matrices.keys())
        || !bind
            .shape_weights
            .keys()
            .eq(probe.pose.shape_weights.keys())
        || probe.pose.shape_weights.values().any(|&value| value != 0.)
        || bind.joint_world_matrices.iter().any(|(id, expected)| {
            expected
                .iter()
                .zip(probe.pose.joint_world_matrices[id])
                .any(|(a, b)| (a - b).abs() > 1e-6)
        })
    {
        return Err("expected neutral bone matrices and zero shape weights".into());
    }
    if rig
        .shape_targets
        .iter()
        .flat_map(|t| &t.deltas)
        .any(|d| d.normal_delta.is_some())
    {
        return Err("native attachment does not support authored shape normal deltas".into());
    }
    Ok(())
}

pub fn compile_native_attachment(
    recipe: &Recipe,
    side: LegSide,
    probe: &NativeAttachmentProbe,
) -> Result<(StaticAssets, NativeAttachmentReceipt), AttachmentError> {
    use AttachmentError::*;
    validate_recipe(recipe).map_err(InvalidRecipe)?;
    if recipe.pose.mannequin != BuiltinMannequin::Cc0FemaleStandard
        || recipe.export.fit_basis != ExportFitBasis::TargetNeutral
        || recipe.silhouette.thigh_squish != 0.0
        || !recipe.silhouette.open_toe
        || recipe.export.render_triangle_budget.is_some()
        || recipe.export.display_scene
    {
        return Err(InvalidRecipe(
            "native attachment requires a Standard neutral open-toe recipe without indentation, subdivision, or display scene".into(),
        ));
    }
    validate_neutral_probe(probe).map_err(InvalidBody)?;
    let (raw, _, faces) =
        generate_single_leg_assets_with_reference(recipe, side).map_err(InvalidRecipe)?;
    let actual = &probe.rig.as_input().bind_mesh;
    let reference = &raw.body_preview;
    if actual.indices != reference.indices
        || actual.positions.len() != reference.vertices.len()
        || actual
            .positions
            .iter()
            .zip(&reference.vertices)
            .any(|(got, want)| {
                got.iter()
                    .zip(want.position)
                    .any(|(a, b)| (a - f64::from(b)).abs() > 1e-12)
            })
    {
        return Err(InvalidBody(
            "expected exact neutral Standard reference body".into(),
        ));
    }
    let semantic_side = match side {
        LegSide::Left => SemanticSide::Left,
        LegSide::Right => SemanticSide::Right,
    };
    let input = bindings_from_source_faces(&raw.lod0, &faces, semantic_side).map_err(Generation)?;
    let policy = TransferPolicy {
        expected_topology_sha256: Some(probe.expected_topology.clone()),
        allow_constrained_bridges: false,
        fail_on_unavailable: true,
        ..Default::default()
    };
    let binding = transfer_rig_to_lod0(&probe.rig, &input, &[], &policy).map_err(InvalidBody)?;
    let mut lod0_recipe = recipe.clone();
    lod0_recipe.export.export_lods = false;
    lod0_recipe.export.export_body_squish_morph = false;
    let body = BodySource::Bundled(recipe.pose.mannequin)
        .load()
        .map_err(Generation)?;
    let assets = compile_assets(&lod0_recipe, &lod0_recipe, body.as_ref(), false, raw, true)
        .map_err(Generation)?;
    let binding =
        transfer_across_corner_split(&assets.assets.lod0, &binding, assets.lods[0].mesh())
            .map_err(Generation)?;
    if binding.unavailable_count != 0 || binding.bound_count != assets.lods[0].mesh().vertices.len()
    {
        return Err(Generation("incomplete tangent-split attachment".into()));
    }
    Ok((
        assets,
        NativeAttachmentReceipt {
            schema: "reachin-native-attachment.v1",
            semantic_revision: probe.semantic_revision,
            side,
            binding,
        },
    ))
}
