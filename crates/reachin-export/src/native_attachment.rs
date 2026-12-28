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
use reachin_core::{leg_override::LegOverrides, wardrobe::Wardrobe};
use reachin_geometry::{
    generate_single_leg_assets_with_reference,
    rig_transfer::{
        TransferPolicy, TransferredRigMesh, bindings_from_source_faces,
        transfer_across_corner_split, transfer_rig_to_lod0,
    },
};
use reachin_textile::baker::DyeRaster;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

use crate::StaticAssets;
use crate::regional_fit::sha;
use crate::single_leg::{dye_layers, resolve_recipe};
use crate::static_assets::{compile_assets_with_dye, validate_recipe};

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
    compile_native_attachment_inner(recipe, side, probe, None)
}

fn compile_native_attachment_inner(
    recipe: &Recipe,
    side: LegSide,
    probe: &NativeAttachmentProbe,
    dye: Option<&DyeRaster>,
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
    let assets = compile_assets_with_dye(
        &lod0_recipe,
        &lod0_recipe,
        body.as_ref(),
        false,
        raw,
        true,
        dye,
    )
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

/// The product/overrides are the sole recipe authority for this opt-in native
/// delivery. The retained layer file must belong to the independently resolved
/// single visible piece and the caller's explicitly selected side.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DyedAttachmentRequest {
    version: u32,
    wardrobe: Wardrobe,
    leg_overrides: LegOverrides,
    dye_layers_path: PathBuf,
    dye_layers_sha256: String,
    dye_filter: NativeDyeFilter,
    knit_axis: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum NativeDyeFilter {
    Center,
    Area,
}

#[derive(Serialize)]
pub struct DyedAttachmentReceipt {
    #[serde(flatten)]
    attachment: NativeAttachmentReceipt,
    dyed: Value,
}

/// Bake the same raw selected-leg mesh used for source-face rig transfer, never
/// recolor an existing host material or replace the material UV coordinates.
pub fn compile_dyed_native_attachment(
    request: &DyedAttachmentRequest,
    selected_side: LegSide,
    probe: &NativeAttachmentProbe,
) -> Result<(Recipe, StaticAssets, DyedAttachmentReceipt), AttachmentError> {
    use AttachmentError::*;
    if request.version != 1 || !request.dye_layers_path.is_absolute() {
        return Err(InvalidRecipe(
            "expected dyed native attachment v1 and an explicit absolute retained document".into(),
        ));
    }
    let document_name = request
        .dye_layers_path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| {
            name.ends_with(".json")
                && !matches!(*name, ".json" | "..json")
                && !name.contains(['/', '\\', ':', '\0'])
        })
        .ok_or_else(|| InvalidRecipe("expected a retained layer JSON basename".into()))?;
    let (side, recipe) =
        resolve_recipe(&request.wardrobe, &request.leg_overrides).map_err(InvalidRecipe)?;
    if side != selected_side {
        return Err(InvalidRecipe(
            "dyed native attachment selected side mismatch".into(),
        ));
    }
    let piece = request
        .wardrobe
        .piece(&request.leg_overrides.input().piece_id)
        .ok_or_else(|| InvalidRecipe("unknown dyed native attachment piece".into()))?;
    let template = request
        .wardrobe
        .template(&piece.product)
        .ok_or_else(|| InvalidRecipe("unresolved dyed native attachment template".into()))?;
    validate_recipe(&recipe).map_err(InvalidRecipe)?;
    if request.knit_axis {
        crate::blender_knit_axis::validate_recipe(&recipe).map_err(InvalidRecipe)?;
    }
    // The original declaration is independently validated against the actual
    // selected scene mesh by the same native attachment path.
    validate_neutral_probe(probe).map_err(InvalidBody)?;
    let filter = match request.dye_filter {
        NativeDyeFilter::Center => dye_layers::Filter::Center,
        NativeDyeFilter::Area => dye_layers::Filter::Area,
    };
    let dye = dye_layers::Delivery::compile_bound(
        &request.dye_layers_path,
        &piece.id,
        piece.scope,
        side,
        &recipe,
        filter,
        Some(&request.dye_layers_sha256),
    )
    .map_err(|err| InvalidRecipe(err.to_string()))?;
    let mut dye_receipt = dye.manifest();
    // Native attachment packs baked images, not the source package archive.
    dye_receipt["document"] = json!(document_name);
    dye_receipt["source_document_embedded"] = json!(false);
    dye_receipt["source_resources_embedded"] = json!(false);
    let (assets, attachment) =
        compile_native_attachment_inner(&recipe, side, probe, Some(&dye.raster))?;
    let base = &assets.textures.base_color;
    let png = crate::encode_png(base).map_err(Generation)?;
    dye_receipt["base_color_png_sha256"] = json!(sha(&png));
    dye_receipt["base_color_rgba8_sha256"] = json!(sha(&base.pixels));
    let axis_sha = if request.knit_axis {
        crate::blender_knit_axis::Delivery::bake(&assets.textures, &assets.lods[0])
            .map_err(Generation)?;
        Some(sha(&assets
            .textures
            .micro_knit_axis
            .as_ref()
            .expect("validated axis")
            .pixels))
    } else {
        None
    };
    let dyed = json!({
        "schema": "reachin-native-dyed-attachment.v1",
        "piece_id": piece.id,
        "product": piece.product,
        "body_asset": template.body.key,
        "dye_layers": dye_receipt,
        "micro_knit_axis_rgba8_sha256": axis_sha,
        "recipe": recipe,
    });
    Ok((recipe, assets, DyedAttachmentReceipt { attachment, dyed }))
}
