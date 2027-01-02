//! Engineering asset exporter: rigged glTF 2.0/GLB with a lower-body reference skeleton,
//! optional thigh-release morph, embedded PBR PNGs and KHR extensions; OBJ with native quads
//! and triangles; standalone PNG textures (including BodyOcclusionMask and 16-bit Displacement16),
//! `openpbr_material.json`, MaterialX 1.39 `.mtlx` (`open_pbr_surface`), Blender import script,
//! and UE5/Unity/Godot 4 shader templates.
//!
//! Coordinate contract: canonical right-handed Y-up meters (+X left, +Z forward).
//! Ownership boundary: CPU-only static asset export with no `wgpu` dependency.

pub mod adaptive_refinement;
pub mod attribute_audit;
pub mod charted_pair;
mod blender_knit_axis;
pub mod dynamics;
pub mod external_contact;
pub mod glb;
pub mod glb_material;
pub mod materialx;
pub mod multi_item;
pub mod native_attachment;
pub mod single_leg;
pub mod damage_leg;
pub mod regional_fit;
pub mod wear_targets;
mod chart_reference;
mod chart_retained_lods;
pub mod obj;
pub mod pattern_masks;
pub mod pattern_png;
pub mod templates;
pub mod yarn;
pub mod staple_sample;
pub mod zone_samples;

mod display_scene;
mod static_assets;
mod tangent_domains;

pub use display_scene::DisplayCamera;
pub use static_assets::{StaticAssets, StaticBody, StaticLod, generate_static_assets};

use std::{
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
};

use reachin_body::{BodyAlignment, BodyPositionSpace, BodyScenePlacement, BodySource};
use reachin_core::{
    ExportFitBasis, ExportProfile, OpenPbrSurface, Recipe, render_budget::RenderBudgetReport,
};
use reachin_geometry::{
    GarmentVertex,
    style_topology::{STYLE_WELD_TOLERANCE, StyleTopology},
};
use reachin_textile::{BakedImage, MAX_OPTICS_V1_RESOLUTION};

/// Summary returned after exporting a full asset package.
#[derive(Debug, Clone)]
pub struct ExportReport {
    pub out_dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub lod0_tris: usize,
    pub lod0_quads: usize,
    pub lod1_tris: usize,
    pub lod2_tris: usize,
    pub accessory_lod0_tris: usize,
    pub render_triangle_budget: Option<RenderBudgetReport>,
    pub topology_warnings: Vec<String>,
    pub tangent_warnings: Vec<String>,
}

fn style_topology_warning(name: &str, report: &StyleTopology) -> String {
    let upper: usize = report.pieces.iter().map(|p| p.upper_loops).sum();
    let lower: usize = report.pieces.iter().map(|p| p.lower_loops).sum();
    let other: usize = report.pieces.iter().map(|p| p.other_loops).sum();
    let malformed: usize = report.pieces.iter().map(|p| p.malformed_boundaries).sum();
    format!(
        "{name}: expected {} pieces, one upper opening and {} lower openings per piece; found {} pieces, {} upper, {} lower, {} other loops, {} malformed boundaries, {} nonmanifold edges, {} invalid, {} collapsed, {} duplicate faces, {} ambiguous weld vertices. Adjust the cut range or body; the chosen geometry is not automatically changed.",
        report.expected_pieces,
        report.expected_lower_loops_per_piece,
        report.pieces.len(),
        upper,
        lower,
        other,
        malformed,
        report.nonmanifold_edges,
        report.invalid_faces,
        report.collapsed_faces,
        report.duplicate_faces,
        report.ambiguous_weld_vertices,
    )
}

fn style_topology_json(name: &str, report: &StyleTopology) -> serde_json::Value {
    let pieces: Vec<_> = report.pieces.iter().map(|p| serde_json::json!({
        "triangles": p.triangles,
        "upper_loops": p.upper_loops,
        "lower_loops": p.lower_loops,
        "other_loops": p.other_loops,
        "malformed_boundaries": p.malformed_boundaries,
    })).collect();
    serde_json::json!({
        "file": name,
        "matches_style": report.matches_style(),
        "expected_pieces": report.expected_pieces,
        "actual_pieces": report.pieces.len(),
        "expected_upper_loops_per_piece": 1,
        "expected_lower_loops_per_piece": report.expected_lower_loops_per_piece,
        "pieces": pieces,
        "nonmanifold_edges": report.nonmanifold_edges,
        "invalid_faces": report.invalid_faces,
        "collapsed_faces": report.collapsed_faces,
        "duplicate_faces": report.duplicate_faces,
        "ambiguous_weld_vertices": report.ambiguous_weld_vertices,
    })
}

fn encode_png(img: &BakedImage) -> Result<Vec<u8>, String> {
    encode_png8(img.width, img.height, png::ColorType::Rgba, &img.pixels)
}

fn encode_png8(
    width: u32,
    height: u32,
    color: png::ColorType,
    pixels: &[u8],
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(BufWriter::new(&mut buf), width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png header error: {e}"))?;
        writer
            .write_image_data(pixels)
            .map_err(|e| format!("png write error: {e}"))?;
    }
    Ok(buf)
}

fn encode_displacement16_png(width: u32, height: u32, data: &[u16]) -> Result<Vec<u8>, String> {
    let expected = (width as usize) * (height as usize);
    if data.len() != expected {
        return Err(format!(
            "displacement buffer size mismatch: got {}, expected {}",
            data.len(),
            expected
        ));
    }
    let mut be_bytes = Vec::with_capacity(expected * 2);
    for &sample in data {
        be_bytes.extend_from_slice(&sample.to_be_bytes());
    }
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(BufWriter::new(&mut buf), width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("displacement png header error: {e}"))?;
        writer
            .write_image_data(&be_bytes)
            .map_err(|e| format!("displacement png write error: {e}"))?;
    }
    Ok(buf)
}

/// Both legs share the same texture. Average each narrow band of the garment
/// in UV space, then interpolate between its actual (nonuniform) ring heights.
fn garment_stretch(vertices: &[GarmentVertex]) -> impl Fn(f32) -> f32 {
    const BANDS: usize = 256;
    let mut bands = [(0.0, 0.0, 0u32); BANDS];
    for v in vertices {
        let index = ((v.s_param * BANDS as f32) as usize).min(BANDS - 1);
        let band = &mut bands[index];
        band.0 += v.s_param;
        band.1 += v.stretch;
        band.2 += 1;
    }
    let samples: Vec<_> = bands
        .into_iter()
        .filter(|&(_, _, n)| n > 0)
        .map(|(s, stretch, n)| (s / n as f32, stretch / n as f32))
        .collect();
    move |s| {
        let next = samples.partition_point(|&(height, _)| height < s);
        match (samples[..next].last(), samples.get(next)) {
            (Some(&(a, lo)), Some(&(b, hi))) => lo + (hi - lo) * ((s - a) / (b - a)),
            (Some(&(_, value)), None) | (None, Some(&(_, value))) => value,
            (None, None) => 1.0,
        }
    }
}

fn body_alignment_manifest(alignment: &BodyAlignment) -> serde_json::Value {
    let normalization = alignment.normalization;
    let canonical_from_positions = normalization.canonical_from_positions();
    let positions_from_canonical = canonical_from_positions.inverse();
    if !canonical_from_positions.is_finite() || !positions_from_canonical.is_finite() {
        return serde_json::json!({"version": 1, "status": "unavailable", "reason": "nonfinite_normalization"});
    }
    let position_space = match alignment.position_space {
        BodyPositionSpace::RawPositions => "raw_positions",
        BodyPositionSpace::ObjFile => "obj_file_coordinates",
        BodyPositionSpace::GlbAccessor => "glb_position_accessor_local",
    };
    let scene_placement = match alignment.scene_placement {
        BodyScenePlacement::NotApplicable => serde_json::json!({"status": "not_applicable"}),
        BodyScenePlacement::Unavailable { reason } => {
            serde_json::json!({"status": "unavailable", "reason": reason})
        }
        BodyScenePlacement::GlbScene {
            scene_index,
            mesh_node_index,
            scene_from_positions,
        } => {
            let scene_from_canonical = scene_from_positions * positions_from_canonical;
            let canonical_from_scene = canonical_from_positions * scene_from_positions.inverse();
            if scene_from_canonical.is_finite() && canonical_from_scene.is_finite() {
                serde_json::json!({
                    "status": "available",
                    "space": "gltf_scene_y_up_meters",
                    "scene_index": scene_index,
                    "mesh_node_index": mesh_node_index,
                    "scene_from_canonical": scene_from_canonical.to_cols_array(),
                    "canonical_from_scene": canonical_from_scene.to_cols_array(),
                })
            } else {
                serde_json::json!({"status": "unavailable", "reason": "nonfinite_scene_mapping"})
            }
        }
    };
    let explicit = normalization.explicit_input;
    let axis_rotation = match explicit.map(|input| input.orientation) {
        Some(reachin_core::BodyInputOrientation::YUpPositiveZ) => "none",
        Some(reachin_core::BodyInputOrientation::YUpNegativeZ) => "y_up_negative_z_to_positive_z",
        Some(reachin_core::BodyInputOrientation::ZUpPositiveY) => "z_up_positive_y_to_y_up",
        Some(reachin_core::BodyInputOrientation::ZUpNegativeY) => "z_up_to_y_up",
        None if normalization.rotated_z_up => "z_up_to_y_up",
        None => "none",
    };
    let mut manifest = serde_json::json!({
        "version": 1,
        "status": "available",
        "matrix_layout": "column_major",
        "vector_convention": "column_vector",
        "canonical_space": "reachin_y_up_meters",
        "source_position_space": position_space,
        "normalization": {
            "axis_rotation": axis_rotation,
            "meters_per_position_unit": normalization.meters_per_position_unit,
            "axis_and_unit_selection": if explicit.is_some() { "explicit" } else { "heuristic" },
            "shift_subtracted_meters": normalization.shift_meters.to_array(),
        },
        "canonical_from_source_positions": canonical_from_positions.to_cols_array(),
        "source_positions_from_canonical": positions_from_canonical.to_cols_array(),
        "scene_placement": scene_placement,
    });
    if let Some(input) = explicit {
        manifest["normalization"]["source_orientation"] = serde_json::json!(input.orientation);
        manifest["normalization"]["source_units"] = serde_json::json!(input.units);
    }
    manifest
}

/// Check the Optics V1 texture limit before opening an export location.
/// The lower legacy texture bound is still handled by the existing recipe/baker.
pub fn validate_optics_v1_resolution(profile: &ExportProfile) -> Result<(), String> {
    if profile.optics_v1 && profile.macro_resolution > MAX_OPTICS_V1_RESOLUTION {
        return Err(format!(
            "Optics V1 (--optics-v1 or export.optics_v1) requires a macro resolution <= {MAX_OPTICS_V1_RESOLUTION}"
        ));
    }
    Ok(())
}

/// Export a complete game + offline CG asset package for `recipe` into `out_dir`.
pub fn export_package(recipe: &Recipe, out_dir: &Path) -> Result<ExportReport, String> {
    export_package_with_camera(recipe, out_dir, DisplayCamera::default())
}

/// Export a package with an explicit camera for an enabled display scene.
pub fn export_package_with_camera(
    recipe: &Recipe,
    out_dir: &Path,
    camera: DisplayCamera,
) -> Result<ExportReport, String> {
    export_package_with_managed_blender_axis(recipe, out_dir, camera, false)
}

/// Export a new package whose managed Blender importer uses the baked UV line
/// field. The standard GLB, other host deliveries and recipe are unchanged.
pub fn export_package_with_blender_knit_axis(
    recipe: &Recipe,
    out_dir: &Path,
    camera: DisplayCamera,
) -> Result<ExportReport, String> {
    blender_knit_axis::validate_recipe(recipe)?;
    export_package_with_managed_blender_axis(recipe, out_dir, camera, true)
}

fn export_package_with_managed_blender_axis(
    recipe: &Recipe,
    out_dir: &Path,
    camera: DisplayCamera,
    knit_axis: bool,
) -> Result<ExportReport, String> {
    static_assets::validate_recipe(recipe)?;
    let body_source = BodySource::from_recipe(recipe)?;
    let body = body_source.load()?;
    export_loaded_package(recipe, out_dir, camera, &body_source, body.as_ref(), knit_axis, PackageSurface::Ordinary)
}

/// Export the existing guarded static toe-contact fit as a real asset package.
/// Only the tested neutral bilateral closed pantyhose scope is offered.
/// A refused fit never writes a package or silently exports the baseline.
pub fn export_package_with_toe_contact(
    recipe: &Recipe,
    out_dir: &Path,
    camera: DisplayCamera,
) -> Result<ExportReport, String> {
    static_assets::validate_recipe(recipe)?;
    if out_dir.exists() {
        return Err("Toe-contact export requires a new output directory".into());
    }
    let source = BodySource::from_recipe(recipe)?;
    if source.is_external() {
        return Err("Toe-contact export requires a supported bundled body".into());
    }
    let body = source.load()?;
    export_loaded_package(recipe, out_dir, camera, &source, body.as_ref(), false, PackageSurface::ToeContact)
}

/// Explicitly export a bounded curved static render copy at the existing 4x budget.
pub fn export_package_with_contact_render_surface(
    recipe: &Recipe,
    out_dir: &Path,
) -> Result<ExportReport, String> {
    static_assets::validate_recipe(recipe)?;
    static_assets::validate_contact_render_recipe(recipe)?;
    if out_dir.symlink_metadata().is_ok() {
        return Err("Contact render surface requires a new output directory".into());
    }
    let source = BodySource::from_recipe(recipe)?;
    let body = source.load()?;
    export_loaded_package(recipe, out_dir, DisplayCamera::default(), &source, body.as_ref(), false,
        PackageSurface::ContactRenderSurface)
}

enum PackageSurface {
    Ordinary,
    ToeContact,
    ContactRenderSurface,
}

/// Parse and fingerprint the same external mesh snapshot before reserving a new
/// directory. The digest covers raw file bytes, not axes, units or solver inputs.
pub fn export_new_external_package(
    recipe: &Recipe,
    out_dir: &Path,
    camera: DisplayCamera,
) -> Result<(ExportReport, String), String> {
    use reachin_body::ImportedBodyMesh;

    static_assets::validate_recipe(recipe)?;
    let source = BodySource::from_recipe(recipe)?;
    let path = match &source {
        BodySource::External(path) | BodySource::ExternalConfigured(path, _) => path,
        BodySource::Bundled(_) => return Err("Expected an external body".into()),
    };
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
    if !ext.eq_ignore_ascii_case("obj") && !ext.eq_ignore_ascii_case("glb") {
        return Err("Expected an external .obj or .glb file".into());
    }
    if !path.is_file() {
        return Err("External body must be an existing file".into());
    }
    let bytes = fs::read(path).map_err(|e| format!("Cannot read external body: {e}"))?;
    let body = if ext.eq_ignore_ascii_case("obj") {
        let text = std::str::from_utf8(&bytes).map_err(|e| format!("Invalid OBJ: {e}"))?;
        ImportedBodyMesh::from_obj_with_input(text, recipe.body_input)?
    } else {
        ImportedBodyMesh::from_glb_with_input(&bytes, recipe.body_input)?
    };
    let digest = regional_fit::sha(&bytes);
    drop(bytes);
    fs::create_dir(out_dir).map_err(|e| {
        format!("Cannot reserve new output directory {}: {e}", out_dir.display())
    })?;
    let report = export_loaded_package(recipe, out_dir, camera, &source, &body, false, PackageSurface::Ordinary)
        .map_err(|e| format!("Export failed in newly reserved {}: {e}", out_dir.display()))?;
    Ok((report, digest))
}

fn export_loaded_package(
    recipe: &Recipe,
    out_dir: &Path,
    camera: DisplayCamera,
    body_source: &BodySource,
    body: &dyn reachin_body::BodyProfile,
    knit_axis: bool,
    surface: PackageSurface,
) -> Result<ExportReport, String> {
    let skeleton = body.skeleton();
    let display_scene = recipe
        .export
        .display_scene
        .then(|| display_scene::DisplayScene::new(recipe, skeleton, camera))
        .transpose()?;
    let (compiled, toe_fit, curved) = match surface {
        PackageSurface::ToeContact => {
            let (assets, fit) = static_assets::compile_toe_contact(recipe, body)?;
            (assets, Some(fit), None)
        }
        PackageSurface::ContactRenderSurface => {
            let (assets, receipt) = static_assets::compile_contact_render_surface(recipe, body)?;
            (assets, None, Some(receipt))
        }
        PackageSurface::Ordinary => {
            (static_assets::compile(recipe, body, body_source.is_external())?, None, None)
        }
    };
    let StaticAssets {
        assets,
        lods,
        reference,
        pbr,
        accessory_materials: acc_pbrs,
        mut textures,
        optical_footprint,
        topology_warnings,
        tangent_warnings,
        render_triangle_budget,
        ..
    } = compiled;
    let topology_reports: Vec<_> = lods
        .iter()
        .map(|lod| style_topology_json(lod.filename, &lod.topology))
        .collect();

    let knit_axis = knit_axis
        .then(|| blender_knit_axis::Delivery::bake(&textures, &lods[0]))
        .transpose()?;
    if knit_axis.is_some() {
        fs::create_dir(out_dir).map_err(|e| {
            format!("Blender knit axis requires a new output directory: {e}")
        })?;
    } else if toe_fit.is_some() {
        fs::create_dir(out_dir).map_err(|e| {
            format!("Toe-contact export requires a new output directory: {e}")
        })?;
    } else if curved.is_some() {
        fs::create_dir(out_dir).map_err(|e| {
            format!("Contact render surface requires a new output directory: {e}")
        })?;
    }
    let tex_dir = out_dir.join("textures");
    fs::create_dir_all(&tex_dir).map_err(|e| format!("create dir failed: {e}"))?;
    let bc_png = encode_png(&textures.base_color)?;
    let n_png = encode_png(&textures.normal)?;
    let orm_png = encode_png(&textures.orm)?;
    let dsa_png = encode_png(&textures.denier_stretch_alpha)?;
    let micro_png = encode_png(&textures.micro_detail_normal)?;
    let occ_png = encode_png(&textures.body_occlusion_mask)?;
    let disp16_png = encode_displacement16_png(
        textures.displacement_width,
        textures.displacement_height,
        &textures.displacement_u16,
    )?;

    let mut files = Vec::new();

    // 1. Standalone PBR/NPR textures.
    for (name, bytes) in [
        ("BaseColor.png", &bc_png),
        ("Normal.png", &n_png),
        ("ORM.png", &orm_png),
        ("DenierStretchAlpha.png", &dsa_png),
        ("MicroDetail_Normal.png", &micro_png),
        ("BodyOcclusionMask.png", &occ_png),
        ("Displacement16.png", &disp16_png),
    ] {
        let p = tex_dir.join(name);
        fs::write(&p, bytes).map_err(|e| format!("write {name} failed: {e}"))?;
        files.push(p);
    }

    if let Some(axis) = &knit_axis {
        let path = out_dir.join(blender_knit_axis::FILE);
        fs::write(&path, &axis.png).map_err(|e| format!("write micro knit-axis field failed: {e}"))?;
        files.push(path);
    }

    const OPTICS_V1_FILENAME: &str = "OpticsV1.png";
    let optics_png = optical_footprint
        .as_ref()
        .map(|footprint| {
            encode_png8(
                footprint.width,
                footprint.height,
                png::ColorType::Rgb,
                &footprint.pixels_rgb,
            )
        })
        .transpose()?;
    if let Some(bytes) = &optics_png {
        let path = tex_dir.join(OPTICS_V1_FILENAME);
        fs::write(&path, bytes).map_err(|e| format!("write {OPTICS_V1_FILENAME} failed: {e}"))?;
        files.push(path);
    }

    // 2. Rigged GLB with embedded PBR textures and an optional thigh-release morph.
    // The GLB normal uses the +Y tangent-space convention,
    // independent of the selected standalone normal map convention.
    let glb_normal = if recipe.export.normal_convention == reachin_core::NormalConvention::DirectX {
        for pixel in textures.normal.pixels.as_chunks_mut::<4>().0 {
            pixel[1] = 255 - pixel[1];
        }
        encode_png(&textures.normal)?
    } else {
        n_png
    };
    let sheen_mapping = if recipe.export.gltf_weighted_sheen {
        glb::SheenMapping::WeightedFuzz
    } else {
        glb::SheenMapping::LegacyTint
    };
    // Pair accessory geometry with its compiled material slots.
    let acc_lods = [
        assets.accessories_lod0.as_slice(),
        assets.accessories_lod1.as_slice(),
        assets.accessories_lod2.as_slice(),
    ];
    let accessory_lod0_tris: usize = assets
        .accessories_lod0
        .iter()
        .map(|p| p.mesh.tri_count())
        .sum();

    let mut release_files = Vec::new();
    let mut lod0_sha = None;
    for (i, lod) in lods.iter().enumerate() {
        let filename = lod.filename;
        let prepared = &lod.prepared;
        let glb_acc: Vec<glb::AccessoryGlbPart<'_>> = acc_lods[i]
            .iter()
            .zip(&acc_pbrs[i])
            .map(|(part, apbr)| glb::AccessoryGlbPart {
                name: part.mesh.name.as_str(),
                mesh: &part.mesh,
                pbr: apbr,
                is_lace: part.material.is_lace(),
            })
            .collect();
        let document = prepared
            .document_with_accessories(
                skeleton,
                &pbr,
                sheen_mapping,
                &bc_png,
                &glb_normal,
                &orm_png,
                &glb_acc,
            )
            .with_material_delivery(
                &pbr,
                recipe,
                reference.as_ref(),
                &micro_png,
                optics_png.as_deref(),
            );
        if i == 0 && let Some(scene) = &display_scene {
            let path = out_dir.join(display_scene::DISPLAY_GLB);
            fs::write(&path, document.pack_display(scene))
                .map_err(|e| format!("write display GLB failed: {e}"))?;
            files.push(path);
            let path = out_dir.join(display_scene::SIDECAR_FILE);
            let sidecar = serde_json::to_vec_pretty(&scene.sidecar())
                .map_err(|e| format!("serialize display scene failed: {e}"))?;
            fs::write(&path, sidecar).map_err(|e| format!("write display scene failed: {e}"))?;
            files.push(path);
        }
        let path = out_dir.join(filename);
        let packed = document.pack();
        if i == 0 && knit_axis.is_some() {
            lod0_sha = Some(regional_fit::sha(&packed));
        }
        fs::write(&path, packed).map_err(|e| format!("write {filename} failed: {e}"))?;
        files.push(path);
        if prepared.has_release() {
            release_files.push(filename);
        }
    }

    // Optional standalone modular accessory exports (GLB + OBJ + OpenPBR JSON).
    if !assets.accessories_lod0.is_empty() {
        let glb_acc0: Vec<glb::AccessoryGlbPart<'_>> = acc_lods[0]
            .iter()
            .zip(&acc_pbrs[0])
            .map(|(part, apbr)| glb::AccessoryGlbPart {
                name: part.mesh.name.as_str(),
                mesh: &part.mesh,
                pbr: apbr,
                is_lace: part.material.is_lace(),
            })
            .collect();
        let acc_glb_path = out_dir.join("accessories_lod0.glb");
        fs::write(
            &acc_glb_path,
            glb::build_accessories_only_glb(skeleton, &glb_acc0),
        )
        .map_err(|e| format!("write accessories_lod0.glb failed: {e}"))?;
        files.push(acc_glb_path);

        let acc_obj_path = out_dir.join("accessories_subd.obj");
        fs::write(
            &acc_obj_path,
            obj::build_accessories_obj(&assets.accessories_lod0).text,
        )
        .map_err(|e| format!("write accessories_subd.obj failed: {e}"))?;
        files.push(acc_obj_path);

        let acc_pbr_path = out_dir.join("accessories_openpbr.json");
        let acc_json: Vec<_> = acc_lods[0]
            .iter()
            .zip(&acc_pbrs[0])
            .map(|(part, apbr)| {
                serde_json::json!({
                    "name": part.mesh.name,
                    "item_id": part.item_id,
                    "is_hardware": part.is_hardware,
                    "openpbr": apbr,
                })
            })
            .collect();
        fs::write(
            &acc_pbr_path,
            serde_json::to_string_pretty(&acc_json)
                .map_err(|e| format!("serialize accessories_openpbr.json failed: {e}"))?,
        )
        .map_err(|e| format!("write accessories_openpbr.json failed: {e}"))?;
        files.push(acc_pbr_path);
    }

    // 3. Offline OBJ from the legacy source (native quads) or the opted-in render LOD0.
    let is_refined = render_triangle_budget.is_some_and(|report| report.subdivision_levels > 0);
    let export_lod0 = if is_refined { lods[0].mesh() } else { &assets.lod0 };
    let obj_path = out_dir.join("stocking_subd.obj");
    let obj_export = if is_refined {
        obj::build_refined_obj(export_lod0)
    } else {
        obj::build_obj(export_lod0)
    };
    fs::write(&obj_path, &obj_export.text).map_err(|e| format!("write obj failed: {e}"))?;
    files.push(obj_path);

    // 4. Deterministic Recipe IR snapshot & canonical OpenPBR 1.0 material JSON.
    let recipe_path = out_dir.join("recipe.rsk.json");
    let mut package_recipe = recipe.clone();
    if body_source.is_external() {
        package_recipe.body_mesh_path = None;
        package_recipe.body_mesh_required = true;
    }
    let recipe_json = package_recipe
        .to_json_pretty()
        .map_err(|e| format!("serialize recipe failed: {e}"))?;
    fs::write(&recipe_path, &recipe_json).map_err(|e| format!("write recipe failed: {e}"))?;
    files.push(recipe_path);

    let openpbr_path = out_dir.join("openpbr_material.json");
    let openpbr_json = pbr
        .to_json_pretty()
        .map_err(|e| format!("serialize openpbr_material failed: {e}"))?;
    fs::write(&openpbr_path, &openpbr_json)
        .map_err(|e| format!("write openpbr_material.json failed: {e}"))?;
    files.push(openpbr_path);

    // 5. MaterialX 1.39 OpenPBR + Engine bridge templates.
    let mtlx_acc: Vec<(String, OpenPbrSurface)> = acc_lods[0]
        .iter()
        .zip(&acc_pbrs[0])
        .map(|(part, apbr)| (part.mesh.name.clone(), apbr.clone()))
        .collect();
    let mtlx_path = out_dir.join("stocking.mtlx");
    fs::write(
        &mtlx_path,
        materialx::build_materialx_with_accessories(recipe, &pbr, &mtlx_acc),
    )
    .map_err(|e| format!("write mtlx failed: {e}"))?;
    files.push(mtlx_path);

    let blender_path = out_dir.join("import_blender.py");
    let blender_script = if knit_axis.is_some() {
        std::borrow::Cow::Owned(blender_knit_axis::import_script())
    } else {
        std::borrow::Cow::Borrowed(templates::BLENDER_IMPORT_PY)
    };
    fs::write(&blender_path, blender_script.as_bytes())
        .map_err(|e| format!("write blender script failed: {e}"))?;
    files.push(blender_path);

    let ue5_path = out_dir.join("UE5_Stocking_Material.hlsl");
    fs::write(&ue5_path, templates::UE5_STOCKING_HLSL)
        .map_err(|e| format!("write ue5 hlsl failed: {e}"))?;
    files.push(ue5_path);

    let unity_path = out_dir.join("Unity_Stocking.hlsl");
    fs::write(&unity_path, templates::UNITY_STOCKING_HLSL)
        .map_err(|e| format!("write unity hlsl failed: {e}"))?;
    files.push(unity_path);

    let godot_path = out_dir.join("Godot4_Stocking.gdshader");
    fs::write(&godot_path, templates::GODOT4_STOCKING_GDSHADER)
        .map_err(|e| format!("write godot shader failed: {e}"))?;
    files.push(godot_path);

    // 6. Engineering manifest.json summarizing budgets, conventions, skeleton, and file paths.
    let manifest_path = out_dir.join("manifest.json");
    let mut exported_rel: Vec<String> = files
        .iter()
        .map(|p| {
            p.strip_prefix(out_dir)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    exported_rel.push("manifest.json".to_string());

    let thigh_release = (!release_files.is_empty()).then(|| {
        serde_json::json!({
            "target_name": glb::THIGH_RELEASE_TARGET,
            "default_weight": 0.0,
            "released_weight": 1.0,
            "files": release_files,
        })
    });
    let mut contact_report = assets.contact.as_ref().map(|c| {
        use reachin_geometry::contact::{CONTACT_M, MAX_ITERATIONS, MAX_LIFT_M, TOLERANCE_M};
        let ankle = c.distribution(&assets.lod0, 0.09..=0.33).map(|stats| {
            serde_json::json!({
                "s_range": [0.09, 0.33],
                "vertices": stats.vertices,
                "contact_vertices": stats.contact_vertices,
                "capped_vertices": stats.capped_vertices,
                "p50_gap_m": stats.p50_m,
                "p95_gap_m": stats.p95_m,
                "max_gap_m": stats.max_m,
            })
        });
        serde_json::json!({
            "iterations": c.iterations,
            "last_step_m": c.residual_m,
            "max_gap_m": c.gap.iter().copied().fold(0., f32::max),
            "mean_gap_m": c.gap.iter().sum::<f32>() / c.gap.len() as f32,
            "contact_vertices": c.gap.iter().filter(|&&h| h <= CONTACT_M).count(),
            "vertices": c.gap.len(),
            "reference": "mesher offset envelope",
            "contact_threshold_m": CONTACT_M,
            "max_lift_m": MAX_LIFT_M,
            "step_tolerance_m": TOLERANCE_M,
            "iteration_limit": MAX_ITERATIONS,
            "ankle": ankle,
        })
    });
    if let Some(contact) = &mut contact_report {
        if toe_fit.is_some() {
            contact["geometry_basis"] = serde_json::json!("pre_toe_contact_lod0");
        } else if is_refined {
            contact["geometry_basis"] = serde_json::json!("original_fitted_lod0");
        }
    }
    let mut manifest = serde_json::json!({
        "schema_version": recipe.schema_version,
        "material_standard": "OpenPBR 1.0 (MaterialX 1.39)",
        "garment_class": recipe.garment_class,
        "cut_type": recipe.silhouette.cut_type,
        "static_contact_lod0": contact_report,
        "style_topology": {
            "require_style_topology": recipe.export.require_style_topology,
            "weld_tolerance_position_units": STYLE_WELD_TOLERANCE,
            "coverage_bounds": recipe.silhouette.coverage_bounds(),
            "matches_style": topology_warnings.is_empty(),
            "lods": topology_reports,
            "warnings": topology_warnings,
        },
        "weave_type": recipe.textile.weave_type,
        "pattern": recipe.textile.pattern,
        "damage_runs": recipe.textile.damage_runs,
        "damage_seed": recipe.textile.damage_seed,
        "style_profile": recipe.style.profile,
        "lighting_preset": recipe.style.lighting,
        "normal_convention": recipe.export.normal_convention,
        "macro_resolution": recipe.export.macro_resolution,
        "micro_resolution": recipe.export.micro_resolution,
        "body_mesh_source": body_source.manifest_id(),
        "skeleton_joint_count": skeleton.joints.len(),
        "skeleton_source": "reachin_estimated_from_geometry",
        "thigh_release": thigh_release,
        "industrial_derived": glb_material::industrial_derived(recipe, &pbr),
        "lod_budgets": {
            "lod0_tris": export_lod0.tri_count(),
            "lod0_quads": export_lod0.quad_count(),
            "lod1_tris": assets.lod1.tri_count(),
            "lod2_tris": assets.lod2.tri_count(),
            "accessory_lod0_tris": accessory_lod0_tris,
        },
        "accessories": {
            "count": recipe.accessories.len(),
            "part_count": assets.accessories_lod0.len(),
            "lod0_tris": accessory_lod0_tris,
        },
        "obj_topology": {"quads": obj_export.quads, "triangles": obj_export.triangles},
        "files": exported_rel,
    });
    if let Some(fit) = toe_fit {
        manifest["toe_contact"] = serde_json::json!({
            "version": 1,
            "cli_option": "--toe-contact",
            "scope": "nominal_static_bundled_closed_pantyhose",
            "contacts": fit.contacts,
            "spans": fit.spans,
            "fixed": fit.fixed,
            "pinned": fit.pinned,
            "iterations": fit.iterations,
            "active_passes": fit.active_passes,
            "residual_m": fit.residual_m,
            "contact_mean_before_m": fit.contact_mean_before_m,
            "contact_mean_after_m": fit.contact_mean_after_m,
            "max_span_move_m": fit.max_span_move_m,
            "cap_area_m2": fit.cap_area_m2,
            "changed_area_m2": fit.changed_area_m2,
        });
    }
    if let Some(receipt) = curved {
        manifest["contact_render_surface"] = serde_json::json!({
            "version": 1,
            "scope": "static_bundled_standard_neutral_calf_knee",
            "geometry": receipt,
        });
    }
    if let Some(report) = render_triangle_budget {
        manifest["render_triangle_budget"] = serde_json::json!(report);
        if !manifest["toe_contact"].is_null() {
            // Fit diagnostics measure the fitted coarse cap, not a second fit
            // or a new collision measurement on the higher-density copy.
            manifest["render_triangle_budget"]["geometry_basis"] =
                serde_json::json!("toe_contact_fitted_lod0");
        } else if !manifest["contact_render_surface"].is_null() {
            manifest["render_triangle_budget"]["geometry_basis"] =
                serde_json::json!("bounded_curved_lod0");
        }
        if is_refined {
            manifest["style_topology"]["lod0_weld_basis"] =
                serde_json::json!("inherited_original_dyadic");
            if let Some(proximity) = &lods[0].proximity_diagnostic {
                manifest["style_topology"]["lod0_proximity_diagnostic"] =
                    style_topology_json(lods[0].filename, proximity);
            }
        }
    }
    if display_scene.is_some() {
        manifest["display_scene"] = serde_json::json!({
            "version": 1,
            "descriptor": display_scene::SIDECAR_FILE,
            "glb": display_scene::DISPLAY_GLB,
        });
    }
    if body_source.is_external()
        && let Some(alignment) = body.source_alignment()
    {
        manifest["body_alignment"] = body_alignment_manifest(alignment);
    }
    if !tangent_warnings.is_empty() {
        let reports: Vec<_> = lods
            .iter()
            .map(|lod| {
                let filename = lod.filename;
                let prepared = &lod.prepared;
                if let Some(report) = prepared.tangent_omission() {
                    serde_json::json!({
                        "file": filename,
                        "status": "omitted_degenerate_uv",
                        "reason": "mikktspace_missing_basis",
                        "uv_degenerate_triangles": report.degenerate_triangles,
                        "missing_basis_triangles": report.missing_triangles,
                        "missing_basis_corners": report.missing_corners,
                        "requires_importer_tangent_reconstruction": true,
                    })
                } else {
                    serde_json::json!({
                        "file": filename,
                        "status": "explicit_mikktspace",
                    })
                }
            })
            .collect();
        manifest["glb_tangent_space"] = serde_json::json!({
            "version": 1,
            "lods": reports,
            "warnings": tangent_warnings,
        });
    }
    if let Some(reference) = reference {
        if let Some(yarn) = reachin_core::covered::Bundle::from_spec(&recipe.industrial) {
            if yarn.covering == reachin_core::industrial::Covering::SCY {
                manifest["scy"] = serde_json::json!({
                    "version": 1,
                    "finished_reference_denier": yarn.finished_denier(),
                    "pitch_mm": yarn.pitch(1.0),
                    "stretch_source": "sqrt_area_ratio",
                    "optical_denier_source": "textile.denier",
                });
            }
            manifest["covered_yarn"] = serde_json::json!({
                "version": 1,
                "covering": yarn.covering,
                "finished_reference_denier": yarn.finished_denier(),
                "layers": yarn.layers.len(),
                "pitch_mm": yarn.pitch(1.0),
                "stretch_source": "sqrt_area_ratio",
                "optical_denier_source": "textile.denier",
            });
        }
        manifest["strain"] = serde_json::json!({
            "version": 1,
            "basis": "lod0_rest_fit",
            "metres_per_uv": reference.metres,
            "stitches_per_uv": reference.frequency,
            "overlap": "mean",
            "fallback": "scalar_stretch",
            "optical_area_clamp": [0.75, 2.8],
        });
    }
    if recipe.export.optics_v1 {
        let mut descriptor = glb_material::optics_descriptor();
        descriptor["version"] = serde_json::json!(1);
        descriptor["file"] = serde_json::json!(format!("textures/{OPTICS_V1_FILENAME}"));
        descriptor["fresnel_beta"] = serde_json::json!(pbr.stocking_ext.fresnel_beta);
        manifest["optics"] = descriptor;
    }
    if recipe.export.gltf_weighted_sheen {
        manifest["glb_sheen_mapping"] = serde_json::json!({
            "version": 1,
            "mode": "weighted_fuzz_color",
        });
    }
    if recipe.export.fit_basis == ExportFitBasis::TargetNeutral {
        manifest["garment_fit"] = serde_json::json!({
            "basis": ExportFitBasis::TargetNeutral,
            "design_thigh_squish": recipe.silhouette.thigh_squish,
            "generation_thigh_squish": 0.0,
        });
    }
    if let (Some(axis), Some(lod0_sha)) = (&knit_axis, lod0_sha) {
        manifest["blender_knit_axis"] = axis.manifest(
            &lod0_sha, &micro_png, openpbr_json.as_bytes(), recipe_json.as_bytes(),
        );
    }
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("serialize manifest failed: {e}"))?;
    fs::write(&manifest_path, manifest_json)
        .map_err(|e| format!("write manifest.json failed: {e}"))?;
    files.push(manifest_path);

    Ok(ExportReport {
        out_dir: out_dir.to_path_buf(),
        files,
        lod0_tris: export_lod0.tri_count(),
        lod0_quads: export_lod0.quad_count(),
        lod1_tris: assets.lod1.tri_count(),
        lod2_tris: assets.lod2.tri_count(),
        accessory_lod0_tris,
        render_triangle_budget,
        topology_warnings,
        tangent_warnings,
    })
}

#[cfg(test)]
mod tests;
