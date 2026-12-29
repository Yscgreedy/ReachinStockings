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

/// Explicit paired coordinates in the *existing* canonical render-split LOD0
/// order. The core independently regenerates and verifies every neutral corner
/// before applying any posed metric; this is never a nearest-surface rebind.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativePoseOpticsSnapshot {
    pub version: u32,
    pub neutral_positions: Vec<[f32; 3]>,
    pub posed_positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub uvs: Vec<[f32; 2]>,
}

fn snapshot_hash(snapshot: &NativePoseOpticsSnapshot) -> String {
    let mut bytes = b"reachin-native-pose-chart-v1\0".to_vec();
    bytes.extend_from_slice(&(snapshot.neutral_positions.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(snapshot.indices.len() as u64).to_le_bytes());
    for v in &snapshot.neutral_positions {
        for x in v { bytes.extend_from_slice(&x.to_le_bytes()); }
    }
    for v in &snapshot.indices { bytes.extend_from_slice(&v.to_le_bytes()); }
    for v in &snapshot.uvs {
        for x in v { bytes.extend_from_slice(&x.to_le_bytes()); }
    }
    sha(&bytes)
}

fn pose_hash(snapshot: &NativePoseOpticsSnapshot) -> String {
    let mut bytes = Vec::with_capacity(snapshot.posed_positions.len() * 12);
    for v in &snapshot.posed_positions {
        for x in v { bytes.extend_from_slice(&x.to_le_bytes()); }
    }
    sha(&bytes)
}

fn rgba_digest(image: &reachin_textile::baker::BakedImage) -> Value {
    json!({"size": [image.width, image.height], "sha256": sha(&image.pixels)})
}

/// Static nominal pose-local texture refresh for the exact plain native
/// Standard open-toe side. Keeps the neutral render geometry in the handle:
/// the host retains its original mesh and evaluated pose. No physical contact
/// or dynamic-solver certification, and no shared bilateral/stacked atlas.
pub fn compile_native_pose_optics(
    recipe: &Recipe,
    side: LegSide,
    snapshot: &NativePoseOpticsSnapshot,
) -> Result<(StaticAssets, Value), AttachmentError> {
    use AttachmentError::*;
    use reachin_core::strain::Strain;
    use reachin_geometry::strain::RestField;

    validate_recipe(recipe).map_err(InvalidRecipe)?;
    if recipe.pose.mannequin != BuiltinMannequin::Cc0FemaleStandard
        || recipe.export.fit_basis != ExportFitBasis::TargetNeutral
        || !recipe.silhouette.open_toe
        || recipe.silhouette.thigh_squish != 0.
        || recipe.export.render_triangle_budget.is_some()
        || recipe.export.display_scene
        || !recipe.export.optics_v1
        || !matches!(recipe.textile.weave_type, reachin_core::WeaveType::PlainSheerNylon | reachin_core::WeaveType::MicroRib)
    {
        return Err(InvalidRecipe("pose optics requires plain Standard neutral open-toe LOD0 with Optics V1; no subdivision or display scene".into()));
    }
    if snapshot.version != 1 || snapshot.neutral_positions.is_empty()
        || snapshot.neutral_positions.len() > 100_000
        || snapshot.neutral_positions.len() != snapshot.posed_positions.len()
        || snapshot.neutral_positions.len() != snapshot.uvs.len()
        || snapshot.indices.len() > 600_000
        || snapshot.posed_positions.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(InvalidBody("invalid bounded pose optics coordinates".into()));
    }
    let (raw, _, _) = generate_single_leg_assets_with_reference(recipe, side).map_err(InvalidRecipe)?;
    let mut r = recipe.clone();
    r.export.export_lods = false;
    r.export.export_body_squish_morph = false;
    let body = BodySource::Bundled(recipe.pose.mannequin).load().map_err(Generation)?;
    let mut assets = compile_assets_with_dye(&r,&r,body.as_ref(),false,raw,true,None)
        .map_err(Generation)?;
    let split = assets.lods[0].mesh();
    let neutral = &assets.assets.lod0;
    if !assets.lods[0].has_tangents()
        || snapshot.indices != split.indices
        || snapshot.neutral_positions.len() != split.vertices.len()
        || !split.vertices.iter().zip(&snapshot.neutral_positions).zip(&snapshot.uvs)
            .all(|((v,p),uv)| v.position == *p && v.uv == *uv)
        || neutral.indices.len() != split.indices.len()
    {
        return Err(InvalidBody("pose optics snapshot does not match exact regenerated side, neutral vertices, topology and UV order".into()));
    }
    // Raw->render corner correspondence is the same explicit lockstep
    // mapping used for rig transfer; never infer identities from distance.
    let mut positions = vec![None; neutral.vertices.len()];
    let mut split_parent = vec![None; split.vertices.len()];
    for (&ri, &si) in neutral.indices.iter().zip(&split.indices) {
        let (ri, si) = (ri as usize, si as usize);
        if neutral.vertices[ri].position != split.vertices[si].position
            || neutral.vertices[ri].uv != split.vertices[si].uv
            || split_parent[si].replace(ri).is_some_and(|prev| prev != ri)
            || positions[ri].replace(snapshot.posed_positions[si]).is_some_and(|prev| prev != snapshot.posed_positions[si])
        {
            return Err(InvalidBody("pose optics corner-split identity or pose divergence".into()));
        }
    }
    if positions.iter().any(Option::is_none) || split_parent.iter().any(Option::is_none) {
        return Err(InvalidBody("pose optics snapshot has unreferenced raw/render vertices".into()));
    }
    let mut posed = neutral.clone();
    for (v, position) in posed.vertices.iter_mut().zip(positions) { v.position = position.unwrap(); }
    let reference = assets.reference.ok_or_else(|| InvalidRecipe("pose optics requires industrial relaxed chart reference".into()))?;
    let size = assets.textures.base_color.width;
    let (field, metrics) = RestField::checked_pose(neutral, &posed, reference, size).map_err(InvalidBody)?;
    let stretch_at = crate::garment_stretch(&neutral.vertices);
    let (new, new_optics) = reachin_textile::baker::bake_with_field(
        &r, stretch_at, |y, row| field.row(y, row), true
    ).map_err(Generation)?;
    let new_optics = new_optics.ok_or_else(|| Generation("pose optics bake has no optical footprint".into()))?;
    let old_optics = assets.optical_footprint.as_ref().ok_or_else(|| Generation("neutral bake has no optical footprint".into()))?;
    let old = &assets.textures;
    let mut changes = [0usize; 5];
    let mut row = vec![Strain::default(); size as usize];
    for y in 0..size as usize {
        field.row(y, &mut row);
        for (x, s) in row.iter().enumerate() {
            let i = y * size as usize + x;
            let j = i * 4;
            let k = i * 3;
            let changed = [
                old.base_color.pixels[j+3] != new.base_color.pixels[j+3],
                old_optics.pixels_rgb[k..k+3] != new_optics.pixels_rgb[k..k+3],
                old.orm.pixels[j..j+4] != new.orm.pixels[j..j+4],
                old.normal.pixels[j..j+4] != new.normal.pixels[j..j+4],
                old.base_color.pixels[j..j+3] != new.base_color.pixels[j..j+3],
            ];
            if s.area == 0. && (changed.iter().any(|&v| v)
                || old.denier_stretch_alpha.pixels[j..j+4] != new.denier_stretch_alpha.pixels[j..j+4]
                || old.body_occlusion_mask.pixels[j..j+4] != new.body_occlusion_mask.pixels[j..j+4]
                || old.displacement_u16[i] != new.displacement_u16[i]) {
                return Err(Generation("pose optics changed an uncovered texel".into()));
            }
            for (count, differs) in changes.iter_mut().zip(changed) { *count += usize::from(differs); }
        }
    }
    let identity = snapshot.neutral_positions == snapshot.posed_positions;
    if identity && (changes.iter().any(|&v| v != 0)
        || old.displacement_u16 != new.displacement_u16
        || old.denier_stretch_alpha.pixels != new.denier_stretch_alpha.pixels
        || old.body_occlusion_mask.pixels != new.body_occlusion_mask.pixels
        || old.micro_detail_normal.pixels != new.micro_detail_normal.pixels
        || old.micro_knit_axis.as_ref().map(|v| &v.pixels) != new.micro_knit_axis.as_ref().map(|v| &v.pixels)) {
        return Err(Generation("identity pose optics differs from neutral bake".into()));
    }
    let receipt = json!({
        "schema": "reachin-native-pose-optics.v1",
        "side": side, "lod": 0, "scope": "plain_single_side_snapshot_not_live_or_contact_certified",
        "source_chart_sha256": snapshot_hash(snapshot), "pose_positions_sha256": pose_hash(snapshot),
        "vertices": split.vertices.len(), "triangles": split.tri_count(),
        "macro_resolution": size, "identity_pose": identity,
        "metrics": metrics,
        "relative_metric_bounds": {"hoop_axial_area": [0.5, 2.0], "absolute_shear_delta_max": 0.5},
        "source_field": "absolute_posed_metric_against_original_relaxed_chart",
        "outside_chart": "unchanged_neutral_fallback",
        "chart_validation": "unambiguous_contributors_at_macro_texel_centers_not_continuous_overlap_certificate",
        "changed_texels": {
            "base_alpha": changes[0], "optics_v1": changes[1], "orm": changes[2],
            "normal": changes[3], "base_rgb": changes[4]
        },
        "textures": {
            "base_color": rgba_digest(&new.base_color), "orm": rgba_digest(&new.orm),
            "normal": rgba_digest(&new.normal), "micro_detail_normal": rgba_digest(&new.micro_detail_normal),
            "optics_v1_rgb8": {"size": [new_optics.width, new_optics.height], "sha256": sha(&new_optics.pixels_rgb)},
            "micro_knit_axis": new.micro_knit_axis.as_ref().map(rgba_digest),
            "displacement_u16_le": {
                "size": [new.displacement_width, new.displacement_height],
                "sha256": sha(&new.displacement_u16.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>())
            }
        }
    });
    assets.textures = new;
    assets.optical_footprint = Some(new_optics);
    Ok((assets, receipt))
}
