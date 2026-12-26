//! Engineering asset exporter: rigged glTF 2.0/GLB with a lower-body reference skeleton,
//! optional thigh-release morph, embedded PBR PNGs and KHR extensions; OBJ with native quads
//! and triangles; standalone PNG textures (including BodyOcclusionMask and 16-bit Displacement16),
//! `openpbr_material.json`, MaterialX 1.39 `.mtlx` (`open_pbr_surface`), Blender import script,
//! and UE5/Unity/Godot 4 shader templates.

pub mod dynamics;
pub mod glb;
pub mod glb_material;
pub mod materialx;
pub mod obj;
pub mod templates;
pub mod yarn;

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
    static_assets::validate_recipe(recipe)?;
    let body_source = BodySource::from_recipe(recipe)?;
    let body = body_source.load()?;
    let skeleton = body.skeleton();
    let display_scene = recipe
        .export
        .display_scene
        .then(|| display_scene::DisplayScene::new(recipe, skeleton, camera))
        .transpose()?;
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
    } = static_assets::compile(recipe, body.as_ref(), body_source.is_external())?;
    let topology_reports: Vec<_> = lods
        .iter()
        .map(|lod| style_topology_json(lod.filename, &lod.topology))
        .collect();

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
        fs::write(&path, document.pack()).map_err(|e| format!("write {filename} failed: {e}"))?;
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
    fs::write(&recipe_path, recipe_json).map_err(|e| format!("write recipe failed: {e}"))?;
    files.push(recipe_path);

    let openpbr_path = out_dir.join("openpbr_material.json");
    let openpbr_json = pbr
        .to_json_pretty()
        .map_err(|e| format!("serialize openpbr_material failed: {e}"))?;
    fs::write(&openpbr_path, openpbr_json)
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
    fs::write(&blender_path, templates::BLENDER_IMPORT_PY)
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
    if is_refined && let Some(contact) = &mut contact_report {
        contact["geometry_basis"] = serde_json::json!("original_fitted_lod0");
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
    if let Some(report) = render_triangle_budget {
        manifest["render_triangle_budget"] = serde_json::json!(report);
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
mod tests {
    use super::*;
    use reachin_body::ImportedBodyMesh;
    use reachin_core::find_preset;
    use reachin_geometry::{generate_stocking_assets, generate_stocking_assets_for_body};

    #[test]
    fn static_render_budget_is_reported_without_changing_default_or_baked_output() {
        use reachin_core::render_budget::{RenderTriangleBudget, RenderTriangleCount};

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.silhouette.thigh_squish = 0.38;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.optics_v1 = true;
        let root = std::env::temp_dir()
            .join(format!("reachin_render_budget_{}", std::process::id()));
        let legacy = root.join("legacy");
        let null = root.join("null");
        let original = root.join("explicit_original");
        let refined = root.join("refined");
        let rejected = root.join("rejected");

        let legacy_report = export_package(&recipe, &legacy).unwrap();
        let mut json = serde_json::to_value(&recipe).unwrap();
        assert!(json["export"].get("render_triangle_budget").is_none());
        json["export"]["render_triangle_budget"] = serde_json::Value::Null;
        let null_recipe: Recipe = serde_json::from_value(json).unwrap();
        assert_eq!(null_recipe, recipe);
        export_package(&null_recipe, &null).unwrap();

        recipe.export.render_triangle_budget = Some(RenderTriangleBudget::Original {});
        let original_report = export_package(&recipe, &original).unwrap();
        assert_eq!(original_report.lod0_tris, legacy_report.lod0_tris);
        let receipt = original_report.render_triangle_budget.unwrap();
        assert_eq!(receipt.target_triangles, legacy_report.lod0_tris);
        assert_eq!(receipt.actual_triangles, legacy_report.lod0_tris);
        assert_eq!(receipt.shortfall, None);
        recipe.export.render_triangle_budget = Some(RenderTriangleBudget::Fourfold {});
        let refined_report = export_package(&recipe, &refined).unwrap();
        assert_eq!(refined_report.lod0_quads, 0);
        assert_eq!(refined_report.lod0_tris, legacy_report.lod0_tris * 4);
        assert_eq!(legacy_report.files.len(), refined_report.files.len());

        let read_json = |dir: &Path| -> serde_json::Value {
            serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap()
        };
        let mut coarse_contact = read_json(&legacy)["static_contact_lod0"].clone();
        assert!(coarse_contact.is_object());
        coarse_contact["geometry_basis"] = serde_json::json!("original_fitted_lod0");
        let refined_manifest = read_json(&refined);
        assert_eq!(refined_manifest["static_contact_lod0"], coarse_contact);
        assert_eq!(refined_manifest["lod_budgets"]["lod0_tris"], refined_report.lod0_tris);
        assert_eq!(refined_manifest["obj_topology"]["triangles"], refined_report.lod0_tris);
        assert_eq!(refined_manifest["style_topology"]["lod0_weld_basis"], "inherited_original_dyadic");
        assert!(refined_manifest["style_topology"]["lod0_proximity_diagnostic"].is_object());
        assert_eq!(
            refined_manifest["render_triangle_budget"],
            serde_json::json!(refined_report.render_triangle_budget.unwrap()),
        );
        let glb = fs::read(refined.join("stocking_lod0.glb")).unwrap();
        let (document, bytes) = read_glb_json(&glb);
        let prim = &document["meshes"][0]["primitives"][0];
        let count = |accessor: &serde_json::Value| -> usize {
            document["accessors"][accessor.as_u64().unwrap() as usize]["count"]
                .as_u64().unwrap() as usize
        };
        assert_eq!(count(&prim["indices"]), refined_report.lod0_tris * 3);
        let vertices = count(&prim["attributes"]["POSITION"]);
        // Read the real written OBJ and compare every position, UV, normal and face
        // against the exact prepared static mesh/GLB. Six-decimal legacy output
        // would lose the small refined edges.
        let obj_text = fs::read_to_string(refined.join("stocking_subd.obj")).unwrap();
        let read_attr = |prefix: &str| -> Vec<f32> {
            obj_text.lines().filter_map(|line| line.strip_prefix(prefix))
                .flat_map(|line| line.split_whitespace().map(|s| s.parse::<f32>().unwrap()))
                .collect()
        };
        for (prefix, attribute) in [("v ", "POSITION"), ("vn ", "NORMAL"), ("vt ", "TEXCOORD_0")] {
            let mut actual = read_attr(prefix);
            if attribute == "TEXCOORD_0" {
                for uv in actual.as_chunks_mut::<2>().0 {
                    uv[1] = 1.0 - uv[1];
                }
            }
            let expected = read_glb_attribute(&document, bytes, &prim["attributes"][attribute]);
            assert_eq!(actual, expected, "refined OBJ {attribute} did not round-trip");
        }
        let obj_faces: Vec<u32> = obj_text.lines().filter_map(|line| line.strip_prefix("f "))
            .flat_map(|line| {
                let corners: Vec<_> = line.split_whitespace()
                    .map(|s| {
                        let ids: Vec<u32> = s.split('/').map(|id| id.parse().unwrap()).collect();
                        assert_eq!(ids, vec![ids[0]; 3]);
                        ids[0] - 1
                    })
                    .collect();
                assert_eq!(corners.len(), 3);
                corners
            })
            .collect();
        let positions = read_attr("v ");
        let uv = read_attr("vt ");
        assert_eq!(positions.len(), vertices * 3);
        assert_eq!(uv.len(), vertices * 2);
        assert_eq!(obj_faces.len(), count(&prim["indices"]));
        for ids in obj_faces.as_chunks::<3>().0 {
            let [p0, p1, p2] = ids.map(|id| {
                let i = id as usize * 3;
                glam::DVec3::new(f64::from(positions[i]), f64::from(positions[i+1]), f64::from(positions[i+2]))
            });
            assert!((p1-p0).cross(p2-p0).length_squared() > 0.0);
            let [a, b, c] = ids.map(|id| {
                let i = id as usize * 2;
                glam::DVec2::new(f64::from(uv[i]), f64::from(uv[i+1]))
            });
            assert_ne!((b-a).perp_dot(c-a), 0.0);
        }
        let glb_faces: Vec<_> = glb_accessor_bytes(&document, bytes, &prim["indices"])
            .as_chunks::<4>().0.iter().map(|&bytes| u32::from_le_bytes(bytes)).collect();
        assert_eq!(obj_faces, glb_faces);
        let tangent = read_glb_attribute(&document, bytes, &prim["attributes"]["TANGENT"]);
        assert_eq!(tangent.len(), 4 * vertices);
        assert!(tangent.as_chunks::<4>().0.iter().all(|t| matches!(t[3], -1.0 | 1.0)));
        for key in ["POSITION", "NORMAL", "TANGENT"] {
            let delta = read_glb_attribute(&document, bytes, &prim["targets"][0][key]);
            assert_eq!(delta.len(), 3 * vertices);
            assert!(delta.iter().all(|v| v.is_finite()));
            assert!(delta.iter().any(|v| v.abs() > 1e-5), "{key}");
        }

        for file in legacy_report.files {
            let relative = file.strip_prefix(&legacy).unwrap();
            let legacy_bytes = fs::read(&file).unwrap();
            assert_eq!(legacy_bytes, fs::read(null.join(relative)).unwrap(), "{relative:?}");
            if ["manifest.json", "recipe.rsk.json"].iter().any(|&p| relative == Path::new(p)) {
                continue;
            }
            assert_eq!(legacy_bytes, fs::read(original.join(relative)).unwrap(), "{relative:?}");
            if ["stocking_lod0.glb", "stocking_subd.obj"].iter().any(|&p| relative == Path::new(p)) {
                continue;
            }
            assert_eq!(legacy_bytes, fs::read(refined.join(relative)).unwrap(), "{relative:?}");
        }
        recipe.export.render_triangle_budget = Some(RenderTriangleBudget::Custom {
            triangles: RenderTriangleCount::try_from(1).unwrap(),
        });
        assert!(export_package(&recipe, &rejected).unwrap_err().starts_with("render_triangle_budget: "));
        assert!(!rejected.exists(), "invalid request wrote a partial package");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn optics_v1_is_bounded_before_writing() {
        let mut recipe = Recipe::default();
        assert!(!recipe.export.optics_v1);
        for resolution in [256, 512, 1024, 2048, 4096] {
            recipe.export.macro_resolution = resolution;
            assert!(validate_optics_v1_resolution(&recipe.export).is_ok());
        }

        recipe.export.optics_v1 = true;
        for resolution in [256, 512, 768, 1024] {
            recipe.export.macro_resolution = resolution;
            assert!(validate_optics_v1_resolution(&recipe.export).is_ok());
        }

        let dir =
            std::env::temp_dir().join(format!("reachin_optics_v1_oversize_{}", std::process::id()));
        for resolution in [MAX_OPTICS_V1_RESOLUTION + 1, 2048, 4096] {
            recipe.export.macro_resolution = resolution;
            let message = validate_optics_v1_resolution(&recipe.export).unwrap_err();
            assert_eq!(
                message,
                "Optics V1 (--optics-v1 or export.optics_v1) requires a macro resolution <= 1024"
            );
            assert!(!dir.exists());
            let invalid = recipe.clone();
            assert_eq!(export_package(&recipe, &dir).unwrap_err(), message);
            assert_eq!(recipe, invalid);
            assert!(!dir.exists());
        }
    }

    #[test]
    fn optics_v1_legacy_recipe_defaults_to_disabled() {
        let mut json = serde_json::to_value(Recipe::default()).unwrap();
        json["export"]["macro_resolution"] = serde_json::json!(4096);
        json["export"].as_object_mut().unwrap().remove("optics_v1");
        let legacy: Recipe = serde_json::from_value(json).unwrap();
        assert!(!legacy.export.optics_v1);
        assert_eq!(legacy.export.macro_resolution, 4096);
        assert!(validate_optics_v1_resolution(&legacy.export).is_ok());
    }

    #[test]
    fn optics_v1_adds_a_linear_rgb8_map_without_changing_standard_assets() {
        let mut recipe = find_preset("ripped_fishnet_punk").unwrap();
        recipe.silhouette.lace_welt = true;
        recipe.textile.damage_runs = 0.42;
        recipe.textile.damage_seed = 17;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        let root =
            std::env::temp_dir().join(format!("reachin_optics_v1_parity_{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let legacy = root.join("legacy");
        let optical = root.join("optical");
        let legacy_report = export_package(&recipe, &legacy).unwrap();
        recipe.export.optics_v1 = true;
        let optical_report = export_package(&recipe, &optical).unwrap();

        let map = Path::new("textures/OpticsV1.png");
        assert!(!legacy.join(map).exists());
        assert_eq!(optical_report.files.len(), legacy_report.files.len() + 1);
        let decoder = png::Decoder::new(std::io::Cursor::new(fs::read(optical.join(map)).unwrap()));
        let reader = decoder.read_info().unwrap();
        let info = reader.info();
        assert_eq!((info.width, info.height), (256, 256));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        assert!(info.srgb.is_none());

        for file in legacy_report.files {
            let relative = file.strip_prefix(&legacy).unwrap();
            if relative != Path::new("manifest.json") && relative != Path::new("recipe.rsk.json") {
                let before = fs::read(&file).unwrap();
                let after = fs::read(optical.join(relative)).unwrap();
                if relative.extension().is_some_and(|ext| ext == "glb")
                    && relative != Path::new("accessories_lod0.glb")
                {
                    let (before, before_bin) = read_glb_json(&before);
                    let (mut after, after_bin) = read_glb_json(&after);
                    assert!(after_bin.starts_with(before_bin), "{relative:?}");
                    for field in ["bufferViews", "images", "textures", "samplers"] {
                        after[field].as_array_mut().unwrap().pop().unwrap();
                    }
                    after["buffers"] = before["buffers"].clone();
                    after["materials"][0]["extras"] = before["materials"][0]["extras"].clone();
                    assert_eq!(before, after, "{relative:?}");
                } else {
                    assert_eq!(before, after, "{relative:?}");
                }
            }
        }

        let read_recipe = |dir: &Path| -> serde_json::Value {
            serde_json::from_slice(&fs::read(dir.join("recipe.rsk.json")).unwrap()).unwrap()
        };
        let original_recipe = read_recipe(&legacy);
        let mut emitted_recipe = read_recipe(&optical);
        assert_eq!(
            emitted_recipe["export"].as_object_mut().unwrap().remove("optics_v1"),
            Some(serde_json::Value::Bool(true))
        );
        assert_eq!(original_recipe, emitted_recipe);

        let read_manifest = |dir: &Path| -> serde_json::Value {
            serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap()
        };
        let original = read_manifest(&legacy);
        let mut emitted = read_manifest(&optical);
        let descriptor = emitted.as_object_mut().unwrap().remove("optics").unwrap();
        assert_eq!(descriptor["version"], 1);
        assert_eq!(descriptor["file"], "textures/OpticsV1.png");
        assert_eq!(descriptor["encoding"], "linear_rgb8");
        let files = emitted["files"].as_array_mut().unwrap();
        let count = files.len();
        files.retain(|name| name != "textures/OpticsV1.png");
        assert_eq!(files.len(), count - 1);
        assert_eq!(emitted, original);
        fs::remove_dir_all(&root).unwrap();
    }

    fn assert_weighted_sheen_only(
        legacy: &[u8],
        weighted: &[u8],
        pbr: &OpenPbrSurface,
    ) {
        let (legacy, legacy_bin) = read_glb_json(legacy);
        let (mut weighted, weighted_bin) = read_glb_json(weighted);
        assert!(legacy_bin == weighted_bin, "GLB binary payload changed");
        assert!(weighted.get("extensionsRequired").is_none());
        let original = &legacy["materials"][0]["extensions"]["KHR_materials_sheen"];
        let updated = &mut weighted["materials"][0]["extensions"]["KHR_materials_sheen"];
        let color = pbr.fuzz_color.map(|c| c.clamp(0.0, 1.0));
        let factor = color.map(|c| c * pbr.fuzz_weight.clamp(0.0, 1.0));
        assert_eq!(original["sheenColorFactor"], serde_json::json!(color));
        for (a, b) in updated["sheenColorFactor"]
            .as_array()
            .unwrap()
            .iter()
            .zip(factor)
        {
            assert!((a.as_f64().unwrap() - f64::from(b)).abs() < 1e-15);
        }
        assert_eq!(updated["sheenRoughnessFactor"], original["sheenRoughnessFactor"]);
        updated["sheenColorFactor"] = original["sheenColorFactor"].clone();
        assert_eq!(weighted, legacy);
    }

    #[test]
    fn weighted_gltf_sheen_maps_canonical_fuzz_for_every_weave_and_lod() {
        use reachin_core::WeaveType;
        let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
        let mut recipe = Recipe::default();
        let mesh = reachin_geometry::generate_stocking_assets_for_body(&recipe, body.as_ref());
        let lods = [&mesh.lod0, &mesh.lod1, &mesh.lod2]
            .map(|mesh| glb::PreparedGlb::new(mesh, None, false).unwrap());
        let png = encode_png(&BakedImage {
            width: 1,
            height: 1,
            pixels: vec![128, 128, 255, 255],
        })
        .unwrap();
        for weave in WeaveType::ALL {
            recipe.textile.weave_type = weave;
            let mut previous = [0.0; 3];
            for sheen in [0.0, 0.2, 0.45, 1.0] {
                recipe.textile.sheen = sheen;
                let pbr = OpenPbrSurface::from_recipe(&recipe);
                let factor = pbr.fuzz_color.map(|c| c * pbr.fuzz_weight);
                assert!(factor.iter().zip(previous).all(|(&a, b)| a >= b));
                if sheen == 0.0 {
                    let expected = if weave == WeaveType::OpaqueVelvet {
                        (0.55 * recipe.industrial.optical_profile().fuzz_mult).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    assert!((pbr.fuzz_weight - expected).abs() < 1e-6);
                    if expected == 0.0 {
                        assert_eq!(factor, [0.0; 3]);
                    }
                }
                previous = factor;
                for lod in &lods {
                    let legacy = lod.build(
                        body.skeleton(), &pbr, glb::SheenMapping::LegacyTint, &png, &png, &png,
                    );
                    let weighted = lod.build(
                        body.skeleton(), &pbr, glb::SheenMapping::WeightedFuzz, &png, &png, &png,
                    );
                    assert_weighted_sheen_only(&legacy, &weighted, &pbr);
                }
            }
        }

        let mut pbr = OpenPbrSurface::from_recipe(&recipe);
        pbr.fuzz_color = [-0.1, 0.25, 1.2];
        for weight in [-0.2, 1.3] {
            pbr.fuzz_weight = weight;
            let legacy = lods[0].build(
                body.skeleton(), &pbr, glb::SheenMapping::LegacyTint, &png, &png, &png,
            );
            let weighted = lods[0].build(
                body.skeleton(), &pbr, glb::SheenMapping::WeightedFuzz, &png, &png, &png,
            );
            assert_weighted_sheen_only(&legacy, &weighted, &pbr);
        }
    }

    #[test]
    fn weighted_gltf_sheen_changes_only_glb_factor_and_opt_in_metadata() {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.require_style_topology = true;
        let root = std::env::temp_dir()
            .join(format!("reachin_glb_sheen_parity_{}", std::process::id()));
        fs::create_dir(&root).unwrap();

        for optics in [false, true] {
            recipe.export.optics_v1 = optics;
            recipe.export.gltf_weighted_sheen = false;
            let legacy = root.join(format!("legacy-{optics}"));
            let old = export_package(&recipe, &legacy).unwrap();
            recipe.export.gltf_weighted_sheen = true;
            let weighted = root.join(format!("weighted-{optics}"));
            let new = export_package(&recipe, &weighted).unwrap();
            assert_eq!(old.files.len(), new.files.len());

            let pbr = OpenPbrSurface::from_recipe(&recipe);
            for file in old.files {
                let relative = file.strip_prefix(&legacy).unwrap();
                let original = fs::read(&file).unwrap();
                let updated = fs::read(weighted.join(relative)).unwrap();
                match relative.to_str().unwrap() {
                    "recipe.rsk.json" => {
                        let old: serde_json::Value = serde_json::from_slice(&original).unwrap();
                        let mut new: serde_json::Value = serde_json::from_slice(&updated).unwrap();
                        assert_eq!(
                            new["export"].as_object_mut().unwrap().remove("gltf_weighted_sheen"),
                            Some(serde_json::Value::Bool(true)),
                        );
                        assert_eq!(old, new);
                    }
                    "manifest.json" => {
                        let old: serde_json::Value = serde_json::from_slice(&original).unwrap();
                        let mut new: serde_json::Value = serde_json::from_slice(&updated).unwrap();
                        assert_eq!(
                            new.as_object_mut().unwrap().remove("glb_sheen_mapping"),
                            Some(serde_json::json!({"version": 1, "mode": "weighted_fuzz_color"})),
                        );
                        assert_eq!(old, new);
                    }
                    name if name.ends_with(".glb") => {
                        assert_weighted_sheen_only(&original, &updated, &pbr);
                    }
                    name => assert!(original == updated, "{name} changed"),
                }
            }
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn independent_base_coat_changes_only_material_weight_and_recipe() {
        use reachin_core::WeaveType;

        let root = std::env::temp_dir()
            .join(format!("reachin_base_coat_parity_{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (weave, optics, weighted_sheen, lace) in [
            (WeaveType::PlainSheerNylon, false, false, false),
            (WeaveType::MicroRib, true, false, false),
            (WeaveType::Fishnet, false, true, false),
            (WeaveType::OpaqueVelvet, true, true, false),
            (WeaveType::PlainSheerNylon, true, true, true),
        ] {
            let mut recipe = find_preset("sheer_20d_black").unwrap();
            recipe.silhouette.s_end = 0.62;
            recipe.silhouette.lace_welt = lace;
            recipe.silhouette.back_seam = lace;
            recipe.textile.weave_type = weave;
            recipe.export.macro_resolution = 256;
            recipe.export.micro_resolution = 64;
            recipe.export.optics_v1 = optics;
            recipe.export.gltf_weighted_sheen = weighted_sheen;
            recipe.export.require_style_topology = true;

            let fixture = root.join(format!("{weave:?}-{lace}"));
            let auto_dir = fixture.join("auto");
            let auto = OpenPbrSurface::from_recipe(&recipe);
            let baseline = export_package(&recipe, &auto_dir).unwrap();
            let coat_input = |weight: f32| {
                format!("<input name=\"coat_weight\" type=\"float\" value=\"{weight:.3}\" />")
            };
            for weight in [0.0, 0.25, 0.5, 1.0] {
                recipe.textile.coat_weight_override = Some(weight);
                let manual_dir = fixture.join(format!("{weight}"));
                let manual = export_package(&recipe, &manual_dir).unwrap();
                assert_eq!(baseline.files.len(), manual.files.len());
                let mut expected = auto.clone();
                expected.coat_weight = weight;

                for file in &baseline.files {
                    let relative = file.strip_prefix(&auto_dir).unwrap();
                    let old = fs::read(file).unwrap();
                    let new = fs::read(manual_dir.join(relative)).unwrap();
                    match relative.to_str().unwrap() {
                        "recipe.rsk.json" => {
                            let original: serde_json::Value = serde_json::from_slice(&old).unwrap();
                            let mut updated: serde_json::Value = serde_json::from_slice(&new).unwrap();
                            assert_eq!(
                                updated["textile"].as_object_mut().unwrap().remove("coat_weight_override"),
                                Some(serde_json::json!(weight)),
                            );
                            assert_eq!(updated, original);
                        }
                        "openpbr_material.json" => {
                            let updated: OpenPbrSurface = serde_json::from_slice(&new).unwrap();
                            assert_eq!(updated, expected);
                        }
                        "stocking.mtlx" => {
                            let original = std::str::from_utf8(&old).unwrap();
                            assert_eq!(original.matches(&coat_input(auto.coat_weight)).count(), 1);
                            assert_eq!(
                                std::str::from_utf8(&new).unwrap(),
                                original.replace(&coat_input(auto.coat_weight), &coat_input(weight)),
                            );
                        }
                        path if path.ends_with(".glb") => {
                            let (original, original_bin) = read_glb_json(&old);
                            let (mut updated, updated_bin) = read_glb_json(&new);
                            assert!(updated_bin == original_bin, "GLB binary payload changed");
                            let clearcoat = &mut updated["materials"][0]["extensions"]["KHR_materials_clearcoat"];
                            assert_eq!(clearcoat["clearcoatFactor"], serde_json::json!(weight));
                            clearcoat["clearcoatFactor"] = original["materials"][0]["extensions"]
                                ["KHR_materials_clearcoat"]["clearcoatFactor"].clone();
                            let embedded = &mut updated["materials"][0]["extras"][glb_material::KEY]
                                ["openpbr_surface"];
                            assert_eq!(
                                serde_json::from_value::<OpenPbrSurface>(embedded.clone()).unwrap(),
                                expected
                            );
                            embedded["coat_weight"] = serde_json::json!(auto.coat_weight);
                            assert_eq!(updated, original);
                        }
                        path => assert!(new == old, "{path} changed"),
                    }
                }
            }
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn independent_specular_weight_changes_only_main_material_and_recipe() {
        let root = std::env::temp_dir().join(format!(
            "reachin_specular_weight_parity_{}", std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.optics_v1 = true;
        recipe.textile.coat_weight_override = Some(0.3);
        recipe.textile.specular_roughness_override = Some(0.55);

        let auto_dir = root.join("auto");
        let baseline = export_package(&recipe, &auto_dir).unwrap();
        let compiled = OpenPbrSurface::from_recipe(&recipe);
        for weight in [0.0, 0.25, 0.5, 1.0] {
            recipe.textile.specular_weight_override = Some(weight);
            let dest = root.join(weight.to_string());
            export_package(&recipe, &dest).unwrap();
            let mut expected = compiled.clone();
            expected.specular_weight = weight;
            for path in &baseline.files {
                let rel = path.strip_prefix(&auto_dir).unwrap();
                let original = fs::read(path).unwrap();
                let candidate = fs::read(dest.join(rel)).unwrap();
                match rel.to_str().unwrap() {
                    "recipe.rsk.json" => {
                        let auto: serde_json::Value = serde_json::from_slice(&original).unwrap();
                        let mut actual: serde_json::Value = serde_json::from_slice(&candidate).unwrap();
                        assert_eq!(
                            actual["textile"].as_object_mut().unwrap().remove("specular_weight_override"),
                            Some(serde_json::json!(weight)),
                        );
                        assert_eq!(actual, auto);
                    }
                    "openpbr_material.json" => {
                        let actual: OpenPbrSurface = serde_json::from_slice(&candidate).unwrap();
                        assert_eq!(actual, expected);
                    }
                    "stocking.mtlx" => {
                        let old = std::str::from_utf8(&original).unwrap();
                        let actual = std::str::from_utf8(&candidate).unwrap();
                        let input = "<input name=\"specular_weight\" type=\"float\" value=\"1.000\" />";
                        assert_eq!(old.matches(input).count(), 1);
                        assert_eq!(actual, old.replace(
                            input, &format!("<input name=\"specular_weight\" type=\"float\" value=\"{weight:.3}\" />")
                        ));
                    }
                    name if name.ends_with(".glb") => {
                        let (before, binary) = read_glb_json(&original);
                        let (mut after, new_binary) = read_glb_json(&candidate);
                        assert_eq!(binary, new_binary, "GLB binary payload changed");
                        let surface = &mut after["materials"][0]["extras"][glb_material::KEY]["openpbr_surface"];
                        assert_eq!(serde_json::from_value::<OpenPbrSurface>(surface.clone()).unwrap(), expected);
                        surface["specular_weight"] = serde_json::json!(1.0);
                        if weight != 1.0 {
                            assert_eq!(
                                after["materials"][0]["extensions"].as_object_mut().unwrap().remove("KHR_materials_specular"),
                                Some(serde_json::json!({"specularFactor": weight})),
                            );
                            assert_eq!(after["extensionsUsed"].as_array_mut().unwrap().pop(),
                                Some(serde_json::json!("KHR_materials_specular")));
                        }
                        assert_eq!(after, before);
                    }
                    name => assert!(original == candidate, "{name} changed"),
                }
            }
        }
        let missing = root.join("invalid");
        for invalid in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
            recipe.textile.specular_weight_override = Some(invalid);
            let error = export_package(&recipe, &missing).unwrap_err();
            assert!(error.contains("specular_weight_override"), "{error}");
            assert!(!missing.exists());
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn independent_coat_roughness_changes_only_coating_and_recipe() {
        let root = std::env::temp_dir().join(format!(
            "reachin_coat_roughness_parity_{}", std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.optics_v1 = true;
        recipe.textile.coat_weight_override = Some(0.3);
        recipe.textile.specular_weight_override = Some(0.4);
        recipe.textile.specular_roughness_override = Some(0.55);

        let auto_dir = root.join("auto");
        let baseline = export_package(&recipe, &auto_dir).unwrap();
        let compiled = OpenPbrSurface::from_recipe(&recipe);
        let coat_input = |roughness: f32| format!(
            "<input name=\"coat_roughness\" type=\"float\" value=\"{roughness:.3}\" />"
        );
        for roughness in [0.0, 0.2, 0.5, 0.8, 1.0] {
            recipe.textile.coat_roughness_override = Some(roughness);
            let dest = root.join(roughness.to_string());
            export_package(&recipe, &dest).unwrap();
            let mut expected = compiled.clone();
            expected.coat_roughness = roughness;
            for path in &baseline.files {
                let rel = path.strip_prefix(&auto_dir).unwrap();
                let before = fs::read(path).unwrap();
                let after = fs::read(dest.join(rel)).unwrap();
                match rel.to_str().unwrap() {
                    "recipe.rsk.json" => {
                        let auto: serde_json::Value = serde_json::from_slice(&before).unwrap();
                        let mut actual: serde_json::Value = serde_json::from_slice(&after).unwrap();
                        let exported = actual["textile"].as_object_mut().unwrap()
                            .remove("coat_roughness_override").unwrap();
                        assert_eq!(serde_json::from_value::<f32>(exported).unwrap(), roughness);
                        assert_eq!(actual, auto);
                    }
                    "openpbr_material.json" => {
                        let actual: OpenPbrSurface = serde_json::from_slice(&after).unwrap();
                        assert_eq!(actual, expected);
                    }
                    "stocking.mtlx" => {
                        let original = std::str::from_utf8(&before).unwrap();
                        assert_eq!(original.matches(&coat_input(compiled.coat_roughness)).count(), 1);
                        assert_eq!(std::str::from_utf8(&after).unwrap(), original.replace(
                            &coat_input(compiled.coat_roughness), &coat_input(roughness)
                        ));
                    }
                    name if name.ends_with(".glb") => {
                        let (original, old_bin) = read_glb_json(&before);
                        let (mut actual, new_bin) = read_glb_json(&after);
                        assert_eq!(old_bin, new_bin, "GLB binary payload changed");
                        let coat = &mut actual["materials"][0]["extensions"]["KHR_materials_clearcoat"];
                        assert_eq!(serde_json::from_value::<f32>(coat["clearcoatRoughnessFactor"].clone()).unwrap(), roughness);
                        coat["clearcoatRoughnessFactor"] = original["materials"][0]["extensions"]
                            ["KHR_materials_clearcoat"]["clearcoatRoughnessFactor"].clone();
                        let surface = &mut actual["materials"][0]["extras"][glb_material::KEY]["openpbr_surface"];
                        assert_eq!(serde_json::from_value::<OpenPbrSurface>(surface.clone()).unwrap(), expected);
                        surface["coat_roughness"] = original["materials"][0]["extras"]
                            [glb_material::KEY]["openpbr_surface"]["coat_roughness"].clone();
                        assert_eq!(actual, original);
                    }
                    name => assert!(before == after, "{name} changed"),
                }
            }
        }
        let missing = root.join("invalid");
        for invalid in [-0.1, 1.1, f32::INFINITY, f32::NAN] {
            recipe.textile.coat_roughness_override = Some(invalid);
            let error = export_package(&recipe, &missing).unwrap_err();
            assert!(error.contains("coat_roughness_override"), "{error}");
            assert!(!missing.exists());
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn independent_specular_anisotropy_changes_only_primary_strength_and_recipe() {
        let root = std::env::temp_dir().join(format!(
            "reachin_specular_anisotropy_parity_{}", std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.export.optics_v1 = true;
        recipe.textile.coat_weight_override = Some(0.3);
        recipe.textile.specular_weight_override = Some(0.4);
        recipe.textile.specular_roughness_override = Some(0.55);
        recipe.textile.coat_roughness_override = Some(0.4);

        let auto_dir = root.join("auto");
        let baseline = export_package(&recipe, &auto_dir).unwrap();
        let compiled = OpenPbrSurface::from_recipe(&recipe);
        let anisotropy_input = |strength: f32| format!(
            "<input name=\"specular_roughness_anisotropy\" type=\"float\" value=\"{strength:.3}\" />"
        );
        for strength in [0.0, 0.2, 0.5, 0.8, 1.0] {
            recipe.textile.specular_anisotropy_override = Some(strength);
            let dest = root.join(strength.to_string());
            export_package(&recipe, &dest).unwrap();
            let mut expected = compiled.clone();
            expected.specular_roughness_anisotropy = strength;
            for path in &baseline.files {
                let rel = path.strip_prefix(&auto_dir).unwrap();
                let before = fs::read(path).unwrap();
                let after = fs::read(dest.join(rel)).unwrap();
                match rel.to_str().unwrap() {
                    "recipe.rsk.json" => {
                        let auto: serde_json::Value = serde_json::from_slice(&before).unwrap();
                        let mut actual: serde_json::Value = serde_json::from_slice(&after).unwrap();
                        let exported = actual["textile"].as_object_mut().unwrap()
                            .remove("specular_anisotropy_override").unwrap();
                        assert_eq!(serde_json::from_value::<f32>(exported).unwrap(), strength);
                        assert_eq!(actual, auto);
                    }
                    "openpbr_material.json" => {
                        let actual: OpenPbrSurface = serde_json::from_slice(&after).unwrap();
                        assert_eq!(actual, expected);
                    }
                    "stocking.mtlx" => {
                        let original = std::str::from_utf8(&before).unwrap();
                        assert_eq!(original.matches(&anisotropy_input(compiled.specular_roughness_anisotropy)).count(), 1);
                        assert_eq!(std::str::from_utf8(&after).unwrap(), original.replace(
                            &anisotropy_input(compiled.specular_roughness_anisotropy), &anisotropy_input(strength)
                        ));
                    }
                    name if name.ends_with(".glb") => {
                        let (original, old_bin) = read_glb_json(&before);
                        let (mut actual, new_bin) = read_glb_json(&after);
                        assert_eq!(old_bin, new_bin, "GLB binary payload changed");
                        let aniso = &mut actual["materials"][0]["extensions"]["KHR_materials_anisotropy"];
                        assert_eq!(serde_json::from_value::<f32>(aniso["anisotropyStrength"].clone()).unwrap(), strength);
                        aniso["anisotropyStrength"] = original["materials"][0]["extensions"]
                            ["KHR_materials_anisotropy"]["anisotropyStrength"].clone();
                        let surface = &mut actual["materials"][0]["extras"][glb_material::KEY]["openpbr_surface"];
                        assert_eq!(serde_json::from_value::<OpenPbrSurface>(surface.clone()).unwrap(), expected);
                        surface["specular_roughness_anisotropy"] = original["materials"][0]["extras"]
                            [glb_material::KEY]["openpbr_surface"]["specular_roughness_anisotropy"].clone();
                        assert_eq!(actual, original);
                    }
                    name => assert!(before == after, "{name} changed"),
                }
            }
        }
        let missing = root.join("invalid");
        for invalid in [-0.1, 1.1, f32::INFINITY, f32::NAN] {
            recipe.textile.specular_anisotropy_override = Some(invalid);
            let error = export_package(&recipe, &missing).unwrap_err();
            assert!(error.contains("specular_anisotropy_override"), "{error}");
            assert!(!missing.exists());
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn invalid_programmatic_coat_override_is_rejected_before_writes() {
        let mut recipe = Recipe::default();
        let root = std::env::temp_dir()
            .join(format!("reachin_base_coat_invalid_{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let missing = root.join("missing");
        let existing = root.join("existing");
        fs::create_dir(&existing).unwrap();
        fs::write(existing.join("keep"), b"unchanged").unwrap();
        for value in [-0.01, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            recipe.textile.coat_weight_override = Some(value);
            for out in [&missing, &existing] {
                let error = export_package(&recipe, out).unwrap_err();
                assert!(error.contains("coat_weight_override"), "{error}");
            }
            assert!(!missing.exists());
            assert_eq!(fs::read(existing.join("keep")).unwrap(), b"unchanged");
            assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn garment_stretch_averages_rings_and_interpolates_missing_rows() {
        use bytemuck::Zeroable;
        let vertices =
            [(0.75, 2.0), (0.25, 1.0), (0.25, 1.5)].map(|(s_param, stretch)| GarmentVertex {
                s_param,
                stretch,
                ..GarmentVertex::zeroed()
            });
        let sample = garment_stretch(&vertices);
        assert_eq!(sample(0.0), 1.25);
        assert_eq!(sample(0.25), 1.25);
        assert_eq!(sample(0.5), 1.625);
        assert_eq!(sample(1.0), 2.0);
        assert_eq!(garment_stretch(&[])(0.5), 1.0);
    }

    fn accessor_element_size(component_type: u64, acc_type: &str) -> usize {
        let comp_bytes = match component_type {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            other => panic!("unexpected componentType: {other}"),
        };
        let components = match acc_type {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => panic!("unexpected accessor type: {other}"),
        };
        comp_bytes * components
    }

    fn read_glb_json(glb: &[u8]) -> (serde_json::Value, &[u8]) {
        let json_end = 20 + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        (
            serde_json::from_slice(&glb[20..json_end]).unwrap(),
            &glb[json_end + 8..],
        )
    }

    fn glb_accessor_bytes<'a>(
        gltf: &serde_json::Value,
        bin: &'a [u8],
        index: &serde_json::Value,
    ) -> &'a [u8] {
        let accessor = &gltf["accessors"][index.as_u64().unwrap() as usize];
        let view = &gltf["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        let offset = view["byteOffset"].as_u64().unwrap() as usize;
        let length = view["byteLength"].as_u64().unwrap() as usize;
        &bin[offset..offset + length]
    }

    fn read_glb_attribute(
        gltf: &serde_json::Value,
        bin: &[u8],
        index: &serde_json::Value,
    ) -> Vec<f32> {
        let accessor = &gltf["accessors"][index.as_u64().unwrap() as usize];
        assert_eq!(accessor["componentType"], 5126);
        glb_accessor_bytes(gltf, bin, index)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&bytes| f32::from_le_bytes(bytes))
            .collect()
    }

    fn assert_oriented_glb_corners(
        gltf: &serde_json::Value,
        bin: &[u8],
        mesh: &reachin_geometry::GeneratedMesh,
    ) -> Vec<u32> {
        let primitive = &gltf["meshes"][0]["primitives"][0];
        let indices: Vec<_> = glb_accessor_bytes(gltf, bin, &primitive["indices"])
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&bytes| u32::from_le_bytes(bytes))
            .collect();
        assert_eq!(indices.len(), mesh.indices.len());
        let attrs = [
            "POSITION",
            "NORMAL",
            "TEXCOORD_0",
            "JOINTS_0",
            "WEIGHTS_0",
            "TANGENT",
        ]
        .map(|name| {
            (
                name,
                glb_accessor_bytes(gltf, bin, &primitive["attributes"][name]),
            )
        });
        let reference = tangent_domains::corner_tangents(mesh).unwrap();
        for (corner, (&source, &destination)) in mesh.indices.iter().zip(&indices).enumerate() {
            let src = &mesh.vertices[source as usize];
            let uv = [src.uv[0], 1.0 - src.uv[1]];
            for ((name, bytes), expected) in attrs.iter().zip([
                bytemuck::bytes_of(&src.position),
                bytemuck::bytes_of(&src.normal),
                bytemuck::bytes_of(&uv),
                bytemuck::bytes_of(&src.joints),
                bytemuck::bytes_of(&src.weights),
                bytemuck::bytes_of(&reference[corner]),
            ]) {
                let offset = destination as usize * expected.len();
                assert_eq!(
                    &bytes[offset..offset + expected.len()],
                    expected,
                    "{name} corner {corner}"
                );
            }
        }
        let tangents = read_glb_attribute(gltf, bin, &primitive["attributes"]["TANGENT"]);
        for tri in indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| tangents[i as usize * 4 + 3]);
            assert!(matches!(a, -1.0 | 1.0));
            assert_eq!(a, b);
            assert_eq!(a, c);
        }
        indices
    }

    fn assert_no_thigh_release(glb: &[u8]) {
        let (gltf, _) = read_glb_json(glb);
        let mesh = &gltf["meshes"][0];
        assert!(mesh["primitives"][0]["targets"].is_null());
        assert!(mesh["weights"].is_null());
        assert!(mesh["extras"]["targetNames"].is_null());
    }

    #[test]
    fn fit_basis_exports_the_neutral_payload_without_changing_design_recipe() {
        let root = std::env::temp_dir().join(format!("reachin_target_neutral_{}", std::process::id()));
        for mannequin in reachin_core::BuiltinMannequin::ALL {
            let dir = root.join(mannequin.cli_name());
            let mut design = find_preset("sheer_20d_black").unwrap();
            design.pose.mannequin = mannequin;
            design.silhouette.thigh_squish = 0.38;
            design.export.macro_resolution = 256;
            design.export.micro_resolution = 64;
            let preview = dir.join("preview");
            export_package(&design, &preview).unwrap();

            let mut manual_zero = design.clone();
            manual_zero.silhouette.thigh_squish = 0.0;
            let zero = dir.join("zero");
            export_package(&manual_zero, &zero).unwrap();

            design.export.fit_basis = ExportFitBasis::TargetNeutral;
            let out = dir.join("target");
            let report = export_package(&design, &out).unwrap();
            let saved = Recipe::from_json(&fs::read_to_string(out.join("recipe.rsk.json")).unwrap()).unwrap();
            assert_eq!(saved, design);
            let replay = dir.join("replay");
            export_package(&saved, &replay).unwrap();
            for p in &report.files {
                let relative = p.strip_prefix(&out).unwrap();
                let target_bytes = fs::read(p).unwrap();
                assert_eq!(target_bytes, fs::read(replay.join(relative)).unwrap(), "{relative:?}");
                if relative != Path::new("manifest.json") && relative != Path::new("recipe.rsk.json") {
                    assert_eq!(target_bytes, fs::read(zero.join(relative)).unwrap(), "{relative:?}");
                }
            }
            assert_ne!(
                fs::read(out.join("stocking_lod0.glb")).unwrap(),
                fs::read(preview.join("stocking_lod0.glb")).unwrap(),
            );
            assert_no_thigh_release(&fs::read(out.join("stocking_lod0.glb")).unwrap());
            let manifest: serde_json::Value = serde_json::from_slice(
                &fs::read(out.join("manifest.json")).unwrap(),
            ).unwrap();
            assert_eq!(manifest["garment_fit"]["basis"], "target_neutral");
            assert_eq!(manifest["garment_fit"]["design_thigh_squish"], serde_json::json!(0.38f32));
            assert_eq!(manifest["garment_fit"]["generation_thigh_squish"], 0.0);
            let old_manifest: serde_json::Value = serde_json::from_slice(
                &fs::read(preview.join("manifest.json")).unwrap(),
            ).unwrap();
            assert!(old_manifest.get("garment_fit").is_none());
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn closed_external_cap_omits_only_undefined_uv_tangents_without_changing_geometry() {
        use std::fmt::Write;
        let root =
            std::env::temp_dir().join(format!("reachin_external_cap_uv_{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("closed_tubes.obj");
        let (rings, sides) = (41, 24);
        let mut obj = String::new();
        // Two closed, outward-wound tapered tubes; the imported cylindrical UV
        // collapses each bottom cap to one V row, but its geometric faces are valid.
        for (leg, x) in [-0.12_f64, 0.12].into_iter().enumerate() {
            let start = leg * (rings * sides + 2) + 1;
            for m in 0..rings {
                let t = m as f64 / (rings - 1) as f64;
                let radius = 0.055 + 0.012 * t;
                for k in 0..sides {
                    let theta = k as f64 * std::f64::consts::TAU / sides as f64;
                    writeln!(
                        obj,
                        "v {:.9} {:.9} {:.9}",
                        x + radius * theta.cos(),
                        1.02 * t,
                        radius * theta.sin()
                    )
                    .unwrap();
                }
            }
            let bottom = start + rings * sides;
            let top = bottom + 1;
            writeln!(obj, "v {x:.9} 0 0\nv {x:.9} 1.02 0").unwrap();
            for m in 0..rings - 1 {
                for k in 0..sides {
                    let a = start + m * sides + k;
                    let b = start + m * sides + (k + 1) % sides;
                    writeln!(
                        obj,
                        "f {a} {} {b}\nf {a} {} {}",
                        b + sides,
                        a + sides,
                        b + sides
                    )
                    .unwrap();
                }
            }
            for k in 0..sides {
                let a = start + k;
                let b = start + (k + 1) % sides;
                writeln!(
                    obj,
                    "f {bottom} {a} {b}\nf {top} {} {}",
                    b + (rings - 1) * sides,
                    a + (rings - 1) * sides
                )
                .unwrap();
            }
        }
        fs::write(&source, obj).unwrap();
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.body_mesh_path = Some(source.to_string_lossy().into_owned());
        recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
        let mut neutral = recipe.clone();
        neutral.silhouette.thigh_squish = 0.0;
        let assets = generate_stocking_assets_for_body(&neutral, body.as_ref());
        let closed = root.join("closed");
        let report = export_package(&recipe, &closed).unwrap();
        assert_eq!(report.tangent_warnings.len(), 3);
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(closed.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["glb_tangent_space"]["version"], 1);
        assert!(manifest["thigh_release"].is_null());
        for (lod, mesh) in [&assets.lod0, &assets.lod1, &assets.lod2]
            .into_iter()
            .enumerate()
        {
            let diagnostic = &manifest["glb_tangent_space"]["lods"][lod];
            assert_eq!(diagnostic["status"], "omitted_degenerate_uv");
            assert_eq!(diagnostic["reason"], "mikktspace_missing_basis");
            assert_eq!(diagnostic["uv_degenerate_triangles"], 2 * sides);
            assert!(diagnostic["missing_basis_corners"].as_u64().unwrap() > 0);
            assert!(glb::PreparedGlb::new(mesh, None, false).is_err());
            assert!(glb::PreparedGlb::new(mesh, Some(mesh), true).is_err());

            let bytes = fs::read(closed.join(format!("stocking_lod{lod}.glb"))).unwrap();
            let (gltf, bin) = read_glb_json(&bytes);
            let primitive = &gltf["meshes"][0]["primitives"][0];
            assert!(primitive["attributes"]["TANGENT"].is_null());
            assert!(gltf["materials"][0]["normalTexture"].is_object());
            assert_eq!(
                glb_accessor_bytes(&gltf, bin, &primitive["indices"]),
                bytemuck::cast_slice::<_, u8>(&mesh.indices)
            );
            let positions: Vec<_> = mesh.vertices.iter().map(|v| v.position).collect();
            let normals: Vec<_> = mesh.vertices.iter().map(|v| v.normal).collect();
            let uvs: Vec<_> = mesh
                .vertices
                .iter()
                .map(|v| [v.uv[0], 1.0 - v.uv[1]])
                .collect();
            let joints: Vec<_> = mesh.vertices.iter().map(|v| v.joints).collect();
            let weights: Vec<_> = mesh.vertices.iter().map(|v| v.weights).collect();
            for (attr, expected) in [
                ("POSITION", bytemuck::cast_slice::<_, u8>(&positions)),
                ("NORMAL", bytemuck::cast_slice::<_, u8>(&normals)),
                ("TEXCOORD_0", bytemuck::cast_slice::<_, u8>(&uvs)),
                ("JOINTS_0", bytemuck::cast_slice::<_, u8>(&joints)),
                ("WEIGHTS_0", bytemuck::cast_slice::<_, u8>(&weights)),
            ] {
                assert_eq!(
                    glb_accessor_bytes(&gltf, bin, &primitive["attributes"][attr]),
                    expected
                );
            }
        }

        recipe.silhouette.open_toe = true;
        let open = root.join("open");
        let report = export_package(&recipe, &open).unwrap();
        assert!(report.tangent_warnings.is_empty());
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(open.join("manifest.json")).unwrap()).unwrap();
        assert!(manifest.get("glb_tangent_space").is_none());
        let bytes = fs::read(open.join("stocking_lod0.glb")).unwrap();
        let (gltf, _) = read_glb_json(&bytes);
        assert!(gltf["meshes"][0]["primitives"][0]["attributes"]["TANGENT"].is_number());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn public_checked_glb_refuses_undefined_tangent_and_legacy_omits_it() {
        use bytemuck::Zeroable;
        let mesh = reachin_geometry::GeneratedMesh {
            name: "singular_tangent_frame".into(),
            vertices: [
                ([0., 0., 0.], [0., 0.]),
                ([1., 0., 0.], [1., 0.]),
                ([0., 1., 0.], [0., 1.]),
            ]
            .map(|(position, uv)| GarmentVertex {
                position,
                uv,
                normal: [1., 0., 0.],
                tangent: [0., 0., 1., 1.],
                weights: [1., 0., 0., 0.],
                ..GarmentVertex::zeroed()
            })
            .to_vec(),
            indices: vec![0, 1, 2],
            quads: vec![],
            squish_morph_deltas: vec![[0., 0., 0.1]; 3],
        };
        let recipe = find_preset("sheer_20d_black").unwrap();
        let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
        let pbr = OpenPbrSurface::from_recipe(&recipe);
        let png = encode_png(&BakedImage {
            width: 1,
            height: 1,
            pixels: vec![128, 128, 255, 255],
        })
        .unwrap();
        assert!(glb::try_build_glb(&mesh, body.skeleton(), &pbr, true, &png, &png, &png).is_err());
        let bytes = glb::build_glb(&mesh, body.skeleton(), &pbr, true, &png, &png, &png);
        let (gltf, bin) = read_glb_json(&bytes);
        let primitive = &gltf["meshes"][0]["primitives"][0];
        assert!(primitive["attributes"]["TANGENT"].is_null());
        assert!(primitive["targets"][0]["TANGENT"].is_null());
        assert_eq!(
            read_glb_attribute(&gltf, bin, &primitive["attributes"]["POSITION"]),
            mesh.vertices
                .iter()
                .flat_map(|v| v.position)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            read_glb_attribute(&gltf, bin, &primitive["attributes"]["NORMAL"]),
            mesh.vertices
                .iter()
                .flat_map(|v| v.normal)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            read_glb_attribute(&gltf, bin, &primitive["targets"][0]["POSITION"]),
            [0., 0., -0.1].repeat(3)
        );
    }

    #[test]
    fn procedural_thigh_release_reaches_zero_strength_on_each_exported_lod() {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.pose.use_cc0_mannequin = false;
        recipe.silhouette.thigh_squish = 1.0;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        let dir =
            std::env::temp_dir().join(format!("reachin_thigh_release_{}", std::process::id()));
        export_package(&recipe, &dir).unwrap();

        let basis = generate_stocking_assets(&recipe);
        let mut zero_strength = recipe.clone();
        zero_strength.silhouette.thigh_squish = 0.0;
        let released = generate_stocking_assets(&zero_strength);
        for (lod, (basis, released)) in [&basis.lod0, &basis.lod1, &basis.lod2]
            .into_iter()
            .zip([&released.lod0, &released.lod1, &released.lod2])
            .enumerate()
        {
            let glb = fs::read(dir.join(format!("stocking_lod{lod}.glb"))).unwrap();
            let (gltf, bin) = read_glb_json(&glb);
            let mesh = &gltf["meshes"][0];
            let primitive = &mesh["primitives"][0];
            assert_eq!(mesh["weights"], serde_json::json!([0.0]));
            assert_eq!(
                mesh["extras"]["targetNames"],
                serde_json::json!([glb::THIGH_RELEASE_TARGET])
            );

            let indices = assert_oriented_glb_corners(&gltf, bin, basis);
            let released_tangents = tangent_domains::corner_tangents(released).unwrap();
            let count = gltf["accessors"]
                [primitive["attributes"]["POSITION"].as_u64().unwrap() as usize]["count"]
                .as_u64()
                .unwrap() as usize;
            for (name, stride) in [("POSITION", 3), ("NORMAL", 3), ("TANGENT", 4)] {
                let start = read_glb_attribute(&gltf, bin, &primitive["attributes"][name]);
                let delta = read_glb_attribute(&gltf, bin, &primitive["targets"][0][name]);
                assert_eq!(start.len(), stride * count);
                assert_eq!(delta.len(), 3 * count);
                assert!(
                    delta.iter().any(|d| d.abs() > 1e-5),
                    "{name} must respond to release"
                );
                for (corner, (&src, &dst)) in released.indices.iter().zip(&indices).enumerate() {
                    let end_vertex = &released.vertices[src as usize];
                    let end = match name {
                        "POSITION" => [
                            end_vertex.position[0],
                            end_vertex.position[1],
                            end_vertex.position[2],
                            0.0,
                        ],
                        "NORMAL" => [
                            end_vertex.normal[0],
                            end_vertex.normal[1],
                            end_vertex.normal[2],
                            0.0,
                        ],
                        _ => released_tangents[corner],
                    };
                    let dst = dst as usize;
                    for j in 0..3 {
                        assert!(
                            (start[dst * stride + j] + delta[dst * 3 + j] - end[j]).abs() <= 5e-7
                        );
                    }
                    if stride == 4 {
                        assert_eq!(start[dst * stride + 3], end[3]);
                    }
                }
            }
        }

        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(
            manifest["thigh_release"]["files"],
            serde_json::json!([
                "stocking_lod0.glb",
                "stocking_lod1.glb",
                "stocking_lod2.glb"
            ])
        );

        for (name, mut control) in [("zero", zero_strength), ("disabled", recipe)] {
            control.export.export_lods = false;
            if name == "disabled" {
                control.export.export_body_squish_morph = false;
            }
            let out = dir.join(name);
            export_package(&control, &out).unwrap();
            assert_no_thigh_release(&fs::read(out.join("stocking_lod0.glb")).unwrap());
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(out.join("manifest.json")).unwrap()).unwrap();
            assert!(manifest["thigh_release"].is_null());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    fn assert_obj_faces(out_dir: &Path, mesh: &reachin_geometry::GeneratedMesh) -> (usize, usize) {
        let obj = fs::read_to_string(out_dir.join("stocking_subd.obj")).unwrap();
        let mut quads = 0;
        let mut triangles = 0;
        let mut triangulated = Vec::new();
        for line in obj.lines().filter_map(|line| line.strip_prefix("f ")) {
            let face: Vec<_> = line
                .split_whitespace()
                .map(|corner| {
                    let mut indexes = corner.split('/').map(|part| part.parse::<u32>().unwrap());
                    let position = indexes.next().unwrap();
                    assert_eq!(indexes.next(), Some(position));
                    assert_eq!(indexes.next(), Some(position));
                    assert_eq!(indexes.next(), None);
                    assert!(position > 0 && position as usize <= mesh.vertex_count());
                    position - 1
                })
                .collect();
            match *face.as_slice() {
                [a, b, c] => {
                    triangulated.push([a, b, c]);
                    triangles += 1;
                }
                [a, b, c, d] => {
                    triangulated.extend([[a, b, c], [a, c, d]]);
                    quads += 1;
                }
                _ => panic!("unexpected OBJ face: {line}"),
            }
        }
        let mut expected = mesh.indices.as_chunks::<3>().0.to_vec();
        triangulated.sort_unstable();
        expected.sort_unstable();
        assert_eq!(triangulated, expected, "OBJ must preserve the rendered topology");
        (quads, triangles)
    }

    #[test]
    fn export_package_writes_valid_glb_obj_mtlx_and_pngs() {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;

        let dir = std::env::temp_dir().join("reachin_export_unit_test");
        let _ = fs::remove_dir_all(&dir);
        let report = export_package(&recipe, &dir).expect("export must succeed");

        assert!(report.files.len() >= 15);
        // --- Strict glTF 2.0 / GLB Structural Validation ---
        let glb_bytes = fs::read(dir.join("stocking_lod0.glb")).unwrap();
        assert_eq!(&glb_bytes[0..4], b"glTF");
        let version = u32::from_le_bytes(glb_bytes[4..8].try_into().unwrap());
        assert_eq!(version, 2);
        let declared_len = u32::from_le_bytes(glb_bytes[8..12].try_into().unwrap()) as usize;
        assert_eq!(declared_len, glb_bytes.len());

        // Chunk 0: JSON
        let json_len = u32::from_le_bytes(glb_bytes[12..16].try_into().unwrap()) as usize;
        let json_type = u32::from_le_bytes(glb_bytes[16..20].try_into().unwrap());
        assert_eq!(json_type, 0x4E4F_534A, "chunk 0 must be JSON");
        assert_eq!(json_len % 4, 0, "JSON chunk length must be 4-byte aligned");
        let json_start = 20;
        let json_end = json_start + json_len;
        let gltf: serde_json::Value =
            serde_json::from_slice(&glb_bytes[json_start..json_end]).expect("valid glTF JSON");

        // Chunk 1: BIN
        let bin_len =
            u32::from_le_bytes(glb_bytes[json_end..json_end + 4].try_into().unwrap()) as usize;
        let bin_type =
            u32::from_le_bytes(glb_bytes[json_end + 4..json_end + 8].try_into().unwrap());
        assert_eq!(bin_type, 0x004E_4942, "chunk 1 must be BIN\\0");
        assert_eq!(bin_len % 4, 0, "BIN chunk length must be 4-byte aligned");
        assert_eq!(json_end + 8 + bin_len, glb_bytes.len());

        let buf_byte_len = gltf["buffers"][0]["byteLength"].as_u64().unwrap() as usize;
        assert_eq!(buf_byte_len, bin_len);

        // BufferView bounds validation.
        let buffer_views = gltf["bufferViews"].as_array().unwrap();
        for (i, bv) in buffer_views.iter().enumerate() {
            let offset = bv["byteOffset"].as_u64().unwrap() as usize;
            let length = bv["byteLength"].as_u64().unwrap() as usize;
            assert!(
                offset + length <= bin_len,
                "bufferView[{i}] out of bounds: {offset}+{length} > {bin_len}"
            );
        }

        // Accessor bounds & counts validation.
        let accessors = gltf["accessors"].as_array().unwrap();
        for (i, acc) in accessors.iter().enumerate() {
            let bv_idx = acc["bufferView"].as_u64().unwrap() as usize;
            let bv = &buffer_views[bv_idx];
            let bv_len = bv["byteLength"].as_u64().unwrap() as usize;
            let count = acc["count"].as_u64().unwrap() as usize;
            let elem_sz = accessor_element_size(
                acc["componentType"].as_u64().unwrap(),
                acc["type"].as_str().unwrap(),
            );
            assert!(
                count * elem_sz <= bv_len,
                "accessor[{i}] exceeds bufferView[{bv_idx}]: {} > {bv_len}",
                count * elem_sz
            );
        }

        let prim = &gltf["meshes"][0]["primitives"][0];
        let pos_count = accessors[prim["attributes"]["POSITION"].as_u64().unwrap() as usize]
            ["count"]
            .as_u64()
            .unwrap();
        for attr in ["NORMAL", "TANGENT", "TEXCOORD_0", "JOINTS_0", "WEIGHTS_0"] {
            let acc_idx = prim["attributes"][attr].as_u64().unwrap() as usize;
            assert_eq!(
                accessors[acc_idx]["count"].as_u64().unwrap(),
                pos_count,
                "{attr} count must match POSITION"
            );
        }

        assert_eq!(
            gltf["materials"][0]["pbrMetallicRoughness"]["roughnessFactor"],
            1.0
        );
        let mesh = generate_stocking_assets(&recipe).lod0;
        assert_oriented_glb_corners(&gltf, &glb_bytes[json_end + 8..], &mesh);

        // Skin joint count matches inverseBindMatrices accessor count.
        let skin = &gltf["skins"][0];
        let skin_joints = skin["joints"].as_array().unwrap().len();
        let ibm_acc = skin["inverseBindMatrices"].as_u64().unwrap() as usize;
        assert_eq!(
            accessors[ibm_acc]["count"].as_u64().unwrap() as usize,
            skin_joints
        );
        assert!(skin_joints >= 6);

        // Morph target presence.
        let targets = prim["targets"].as_array().expect("morph targets must exist");
        assert!(!targets.is_empty());
        let morph_acc = targets[0]["POSITION"].as_u64().unwrap() as usize;
        assert_eq!(accessors[morph_acc]["count"].as_u64().unwrap(), pos_count);
        let target_names = gltf["meshes"][0]["extras"]["targetNames"]
            .as_array()
            .unwrap();
        assert_eq!(target_names[0].as_str().unwrap(), glb::THIGH_RELEASE_TARGET);

        // --- 16-bit Displacement PNG Header Verification ---
        let disp_bytes = fs::read(dir.join("textures/Displacement16.png")).unwrap();
        let decoder = png::Decoder::new(disp_bytes.as_slice());
        let reader = decoder.read_info().expect("valid 16-bit PNG");
        let info = reader.info();
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        assert_eq!(info.color_type, png::ColorType::Grayscale);
        assert_eq!(info.width, 256);
        assert_eq!(info.height, 256);

        // --- BodyOcclusionMask, MaterialX 1.39 OpenPBR, openpbr_material.json, Shaders, OBJ ---
        assert!(fs::metadata(dir.join("textures/BodyOcclusionMask.png")).unwrap().len() > 0);
        let expected_pbr = OpenPbrSurface::from_recipe(&recipe);

        // openpbr_material.json round-trip
        let openpbr_text = fs::read_to_string(dir.join("openpbr_material.json")).unwrap();
        let parsed_pbr: OpenPbrSurface =
            serde_json::from_str(&openpbr_text).expect("valid openpbr_material.json");
        assert_eq!(parsed_pbr, expected_pbr);

        // GLB extensionsUsed & material OpenPBR KHR extensions
        let ext_used = gltf["extensionsUsed"]
            .as_array()
            .expect("extensionsUsed must exist");
        for ext in [
            "KHR_materials_sheen",
            "KHR_materials_clearcoat",
            "KHR_materials_anisotropy",
        ] {
            assert!(
                ext_used.iter().any(|v| v.as_str() == Some(ext)),
                "GLB extensionsUsed missing {ext}"
            );
        }
        let mat_ext = &gltf["materials"][0]["extensions"];
        assert!(
            (mat_ext["KHR_materials_sheen"]["sheenRoughnessFactor"]
                .as_f64()
                .unwrap() as f32
                - expected_pbr.fuzz_roughness)
                .abs()
                < 1e-5
        );
        let sheen_color = mat_ext["KHR_materials_sheen"]["sheenColorFactor"]
            .as_array()
            .unwrap();
        assert_eq!(sheen_color.len(), 3);
        assert!(
            (mat_ext["KHR_materials_clearcoat"]["clearcoatFactor"]
                .as_f64()
                .unwrap() as f32
                - expected_pbr.coat_weight)
                .abs()
                < 1e-5
        );
        assert!(
            (mat_ext["KHR_materials_clearcoat"]["clearcoatRoughnessFactor"]
                .as_f64()
                .unwrap() as f32
                - expected_pbr.coat_roughness)
                .abs()
                < 1e-5
        );
        assert!(
            (mat_ext["KHR_materials_anisotropy"]["anisotropyStrength"]
                .as_f64()
                .unwrap() as f32
                - expected_pbr.specular_roughness_anisotropy)
                .abs()
                < 1e-5
        );
        assert!(
            mat_ext["KHR_materials_anisotropy"]["anisotropyRotation"]
                .as_f64()
                .is_some()
        );

        // MaterialX 1.39 open_pbr_surface
        let mtlx = fs::read_to_string(dir.join("stocking.mtlx")).unwrap();
        assert!(mtlx.contains("version=\"1.39\""));
        assert!(mtlx.contains("<open_pbr_surface name=\"SR_Stocking_OpenPBR\" type=\"surfaceshader\">"));
        for param in [
            "base_weight",
            "base_color",
            "base_diffuse_roughness",
            "specular_weight",
            "specular_roughness",
            "specular_roughness_anisotropy",
            "specular_ior",
            "coat_weight",
            "coat_roughness",
            "coat_darkening",
            "fuzz_weight",
            "fuzz_color",
            "fuzz_roughness",
            "geometry_thin_walled",
            "geometry_opacity",
            "geometry_normal",
            "<displacement",
        ] {
            assert!(mtlx.contains(param), "stocking.mtlx missing {param}");
        }
        for tex in [
            "BaseColor.png",
            "Normal.png",
            "ORM.png",
            "DenierStretchAlpha.png",
            "Displacement16.png",
        ] {
            assert!(mtlx.contains(tex), "stocking.mtlx missing {tex}");
        }
        assert!(fs::read_to_string(dir.join("Unity_Stocking.hlsl")).unwrap().contains("ReachinEvalOpacity"));
        assert!(fs::read_to_string(dir.join("Godot4_Stocking.gdshader")).unwrap().contains("shader_type spatial"));
        assert!(fs::read_to_string(dir.join("import_blender.py")).unwrap().contains("openpbr_material.json"));

        let (obj_quads, obj_triangles) = assert_obj_faces(&dir, &mesh);
        assert_eq!(obj_quads, mesh.quad_count());
        assert!(obj_triangles > 0, "exported triangles must be present");

        // --- Engineering manifest.json ---
        let manifest_text = fs::read_to_string(dir.join("manifest.json")).unwrap();
        let manifest: serde_json::Value =
            serde_json::from_str(&manifest_text).expect("valid manifest.json");
        assert_eq!(manifest["schema_version"].as_str().unwrap(), recipe.schema_version);
        assert_eq!(manifest["body_mesh_source"], "builtin_cc0_female_lower");
        assert_eq!(
            manifest["material_standard"].as_str().unwrap(),
            "OpenPBR 1.0 (MaterialX 1.39)"
        );
        assert_eq!(
            manifest["obj_topology"],
            serde_json::json!({"quads": obj_quads, "triangles": obj_triangles})
        );
        assert_eq!(manifest["macro_resolution"].as_u64().unwrap(), 256);
        assert_eq!(manifest["micro_resolution"].as_u64().unwrap(), 64);
        assert_eq!(manifest["skeleton_joint_count"].as_u64().unwrap() as usize, skin_joints);
        assert_eq!(
            manifest["lod_budgets"]["lod0_tris"].as_u64().unwrap() as usize,
            report.lod0_tris
        );
        assert!(
            manifest["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("textures/Displacement16.png"))
        );
        assert!(
            manifest["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("openpbr_material.json"))
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_export_uses_the_bundled_rest_mesh_and_skeleton() {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.pose.preset = reachin_core::PosePreset::Squat;

        let dir = std::env::temp_dir().join(format!("reachin_export_cc0_{}", std::process::id()));
        let report = export_package(&recipe, &dir).expect("bundled export");
        let profile = BodySource::BUNDLED_DEFAULT.load().unwrap();
        let mesh = generate_stocking_assets_for_body(&recipe, profile.as_ref()).lod0;
        assert_eq!(assert_obj_faces(&dir, &mesh), (0, report.lod0_tris));
        assert!(report.lod0_tris > 0);

        let glb = fs::read(dir.join("stocking_lod0.glb")).unwrap();
        let (gltf, bin) = read_glb_json(&glb);
        let primitive = &gltf["meshes"][0]["primitives"][0];
        let exported_count = gltf["accessors"]
            [primitive["attributes"]["POSITION"].as_u64().unwrap() as usize]["count"]
            .as_u64()
            .unwrap() as usize;
        assert!(
            exported_count > mesh.vertex_count(),
            "CC0 has shared vertices across tangent domains"
        );
        assert_oriented_glb_corners(&gltf, bin, &mesh);
        let inverse_bind = profile
            .skeleton()
            .joints
            .iter()
            .map(|j| j.inverse_bind_matrix.to_cols_array_2d())
            .collect::<Vec<_>>();
        assert_eq!(
            glb_accessor_bytes(&gltf, bin, &gltf["skins"][0]["inverseBindMatrices"]),
            bytemuck::cast_slice::<_, u8>(&inverse_bind)
        );

        let manifest: serde_json::Value = serde_json::from_slice(
            &fs::read(dir.join("manifest.json")).unwrap()
        ).unwrap();
        assert_eq!(manifest["body_mesh_source"], "builtin_cc0_female_lower");
        assert_eq!(manifest["skeleton_source"], "reachin_estimated_from_geometry");
        assert_eq!(
            manifest["thigh_release"]["target_name"],
            serde_json::json!(glb::THIGH_RELEASE_TARGET)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strict_style_topology_rejects_before_writes_and_preserves_warn_mode_payloads() {
        let root = std::env::temp_dir()
            .join(format!("reachin_style_topology_{}", std::process::id()));
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.silhouette.s_end = 0.78;
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        let warn = root.join("warn");
        let report = export_package(&recipe, &warn).unwrap();
        assert_eq!(report.topology_warnings.len(), 3);
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(warn.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["style_topology"]["matches_style"], false);
        let hi = manifest["style_topology"]["coverage_bounds"][1].as_f64().unwrap();
        assert!((hi - 0.78).abs() < 1e-6);
        assert_eq!(manifest["style_topology"]["lods"][0]["actual_pieces"], 1);
        let recipe_json = serde_json::to_value(&recipe).unwrap();
        assert!(recipe_json["export"].get("require_style_topology").is_none());

        recipe.export.require_style_topology = true;
        let rejected = root.join("rejected");
        let err = export_package(&recipe, &rejected).unwrap_err();
        assert!(err.contains("Style topology mismatch"));
        assert!(!rejected.exists());
        // Rejection must also leave a preexisting output directory untouched.
        let sentinel = root.join("existing");
        fs::create_dir(&sentinel).unwrap();
        fs::write(sentinel.join("keep"), b"unchanged").unwrap();
        assert!(export_package(&recipe, &sentinel).is_err());
        assert_eq!(fs::read(sentinel.join("keep")).unwrap(), b"unchanged");
        assert_eq!(fs::read_dir(&sentinel).unwrap().count(), 1);

        recipe.silhouette.s_end = 0.62;
        let compatible = root.join("compatible");
        let report = export_package(&recipe, &compatible).unwrap();
        assert!(report.topology_warnings.is_empty());
        let mut permissive = recipe.clone();
        permissive.export.require_style_topology = false;
        let permissive_out = root.join("permissive");
        let report = export_package(&permissive, &permissive_out).unwrap();
        assert!(report.topology_warnings.is_empty());
        for file in fs::read_dir(&compatible).unwrap().filter_map(Result::ok) {
            let path = file.path();
            let name = file.file_name();
            if path.is_file() && name != "recipe.rsk.json" && name != "manifest.json" {
                assert_eq!(fs::read(&path).unwrap(), fs::read(permissive_out.join(name)).unwrap());
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_rejects_a_cut_between_disconnected_body_surfaces_without_writes() {
        let root = std::env::temp_dir()
            .join(format!("reachin_export_empty_cut_{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let body = root.join("disconnected.obj");
        fs::write(
            &body,
            "v 0 0 0\nv 0.1 0 0\nv 0 0 0.1\nv 0 1 0\nv 0.1 1 0\nv 0 1 0.1\nf 1 2 3\nf 4 5 6\n",
        )
        .unwrap();
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.body_mesh_path = Some(body.to_string_lossy().into_owned());
        recipe.silhouette.s_start = 0.1;
        recipe.silhouette.s_end = 0.8;
        let out = root.join("out");
        let result = export_package(&recipe, &out);
        let wrote_output = out.exists();
        fs::remove_dir_all(&root).unwrap();
        assert!(result.unwrap_err().contains("No garment triangles"));
        assert!(!wrote_output);
    }

    #[test]
    fn export_package_supports_external_body_obj() {
        let dir = std::env::temp_dir().join("reachin_export_ext_body_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Build a minimal valid dual-leg synthetic OBJ mesh.
        let mut obj = String::new();
        let mut v_idx = 1usize;
        for leg_x in [-0.095f32, 0.095f32] {
            let start = v_idx;
            let rings = 8usize;
            let segs = 12usize;
            for r in 0..=rings {
                let t = r as f32 / rings as f32;
                let y = t * 1.02;
                let rad = 0.045 + 0.03 * t;
                for s in 0..segs {
                    let ang = s as f32 / segs as f32 * std::f32::consts::TAU;
                    let x = leg_x + rad * ang.cos();
                    let z = rad * ang.sin();
                    obj.push_str(&format!("v {x:.5} {y:.5} {z:.5}\n"));
                    v_idx += 1;
                }
            }
            for r in 0..rings {
                for s in 0..segs {
                    let s1 = (s + 1) % segs;
                    let a = start + r * segs + s;
                    let b = start + r * segs + s1;
                    let c = start + (r + 1) * segs + s1;
                    let d = start + (r + 1) * segs + s;
                    obj.push_str(&format!("f {a} {b} {c}\n"));
                    obj.push_str(&format!("f {a} {c} {d}\n"));
                }
            }
        }
        let body_obj = dir.join("synthetic_body.obj");
        fs::write(&body_obj, obj).unwrap();

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.body_mesh_path = Some(body_obj.to_string_lossy().into_owned());

        let out_dir = dir.join("out");
        let report = export_package(&recipe, &out_dir).expect("external body export must succeed");
        assert!(report.lod0_tris > 0);
        let imported = ImportedBodyMesh::from_file(&body_obj).unwrap();
        let mesh = generate_stocking_assets_for_body(&recipe, &imported).lod0;
        assert_eq!(assert_obj_faces(&out_dir, &mesh), (0, report.lod0_tris));

        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["body_mesh_source"], "external");
        assert_eq!(manifest["body_alignment"]["version"], 1);
        assert_eq!(manifest["body_alignment"]["source_position_space"], "obj_file_coordinates");
        assert_eq!(manifest["body_alignment"]["scene_placement"]["status"], "not_applicable");
        assert_eq!(manifest["body_alignment"]["matrix_layout"], "column_major");
        assert!(!manifest.to_string().contains("synthetic_body.obj"));

        assert_eq!(manifest["skeleton_source"], "reachin_estimated_from_geometry");
        assert!(manifest["thigh_release"].is_null());
        assert_no_thigh_release(&fs::read(out_dir.join("stocking_lod0.glb")).unwrap());
        let package_json = fs::read_to_string(out_dir.join("recipe.rsk.json")).unwrap();
        let packaged = Recipe::from_json(&package_json).unwrap();
        assert!(packaged.body_mesh_path.is_none());
        assert!(packaged.body_mesh_required);
        let replay_without_external = dir.join("replay_without_external");
        assert!(
            export_package(&packaged, &replay_without_external)
                .unwrap_err()
                .contains("--body")
        );
        assert!(!replay_without_external.exists());
        assert!(manifest["skeleton_joint_count"].as_u64().unwrap() >= 6);
        assert_eq!(
            manifest["obj_topology"],
            serde_json::json!({"quads": 0, "triangles": report.lod0_tris})
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_package_with_accessories_emits_modular_glb_obj_openpbr_and_mtlx() {
        use reachin_core::find_accessory_kit;

        let dir = std::env::temp_dir().join(format!(
            "reachin_export_acc_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        let mut garter = find_accessory_kit("french_garter").unwrap().accessories;
        let harness = find_accessory_kit("tech_harness_chain").unwrap().accessories;
        garter.extend(harness);
        recipe.accessories = garter;
        let expected_count = recipe.accessories.len();

        let report = export_package(&recipe, &dir).expect("export with accessories must succeed");
        assert!(report.accessory_lod0_tris > 0);
        assert!(dir.join("stocking_lod0.glb").exists());
        assert!(dir.join("accessories_lod0.glb").exists());
        assert!(dir.join("accessories_subd.obj").exists());
        assert!(dir.join("accessories_openpbr.json").exists());

        let acc_glb = fs::read(dir.join("accessories_lod0.glb")).unwrap();
        assert_eq!(&acc_glb[0..4], b"glTF");
        let acc_pbr: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.join("accessories_openpbr.json")).unwrap())
                .unwrap();
        assert!(acc_pbr.as_array().unwrap().len() >= expected_count);

        let mtlx = fs::read_to_string(dir.join("stocking.mtlx")).unwrap();
        assert!(mtlx.contains("<open_pbr_surface name=\"SR_Acc_"));

        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["accessories"]["count"], expected_count);
        assert_eq!(manifest["accessories"]["lod0_tris"], report.accessory_lod0_tris);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_static_contact_disabled_retains_null_manifest() {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.industrial = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../docs/tension-v1.json"
        )).unwrap();
        recipe.industrial.tension.as_mut().unwrap().contact = false;

        let dir = std::env::temp_dir().join(format!(
            "reachin_contact_disabled_report_{}", std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        export_package(&recipe, &dir).expect("contact-disabled package must still export");
        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(
            manifest.get("static_contact_lod0"), Some(&serde_json::Value::Null),
            "opt-out must retain the existing null field"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_package_with_accessories_and_static_contact() {
        use reachin_core::{find_accessory_kit, industrial::IndustrialSpec};

        let dir = std::env::temp_dir().join(format!(
            "reachin_export_acc_contact_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;
        recipe.industrial =
            IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let mut garter = find_accessory_kit("french_garter").unwrap().accessories;
        garter.extend(find_accessory_kit("tech_harness_chain").unwrap().accessories);
        recipe.accessories = garter;
        let expected_count = recipe.accessories.len();

        let report =
            export_package(&recipe, &dir).expect("export with accessories and contact must succeed");
        assert!(report.accessory_lod0_tris > 0);
        assert!(dir.join("stocking_lod0.glb").exists());
        assert!(dir.join("accessories_lod0.glb").exists());
        assert!(dir.join("stocking.mtlx").exists());
        assert!(dir.join("recipe.rsk.json").exists());

        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        assert!(manifest["static_contact_lod0"]["max_gap_m"].as_f64().unwrap() > 0.0);
        let contact = &manifest["static_contact_lod0"];
        use reachin_geometry::contact::{CONTACT_M, MAX_ITERATIONS, MAX_LIFT_M, TOLERANCE_M};
        // Existing fields, units, and denominator must still describe the
        // original (pre-weld) LOD0, not a physical skin gap or area percentage.
        let assets = reachin_geometry::generate_stocking_assets(&recipe);
        let old = assets.contact.as_ref().unwrap();
        let as_f32 = |name: &str| contact[name].as_f64().unwrap() as f32;
        assert_eq!(contact["reference"], "mesher offset envelope");
        assert_eq!(contact["vertices"].as_u64().unwrap(), old.gap.len() as u64);
        assert_eq!(contact["iterations"].as_u64().unwrap(), old.iterations as u64);
        assert_eq!(as_f32("last_step_m"), old.residual_m);
        assert_eq!(as_f32("max_gap_m"), old.gap.iter().copied().fold(0., f32::max));
        assert_eq!(as_f32("mean_gap_m"), old.gap.iter().sum::<f32>() / old.gap.len() as f32);
        assert_eq!(contact["contact_vertices"].as_u64().unwrap(),
            old.gap.iter().filter(|&&h| h <= CONTACT_M).count() as u64);
        assert_eq!(as_f32("contact_threshold_m"), CONTACT_M);
        assert_eq!(as_f32("max_lift_m"), MAX_LIFT_M);
        assert_eq!(as_f32("step_tolerance_m"), TOLERANCE_M);
        assert_eq!(contact["iteration_limit"].as_u64().unwrap(), MAX_ITERATIONS as u64);
        assert!(as_f32("last_step_m") < TOLERANCE_M);

        let ankle = &contact["ankle"];
        assert_eq!(ankle["s_range"], serde_json::json!([0.09, 0.33]));
        let n = ankle["vertices"].as_u64().unwrap();
        assert!(n > 0 && n <= old.gap.len() as u64);
        assert!(ankle["contact_vertices"].as_u64().unwrap() <= n);
        assert!(ankle["capped_vertices"].as_u64().unwrap() <= n);
        assert!(ankle["p50_gap_m"].as_f64().unwrap() <= ankle["p95_gap_m"].as_f64().unwrap());
        assert!(ankle["p95_gap_m"].as_f64().unwrap() <= ankle["max_gap_m"].as_f64().unwrap());
        assert!(ankle["max_gap_m"].as_f64().unwrap() <= contact["max_gap_m"].as_f64().unwrap());
        assert_eq!(manifest["accessories"]["count"], expected_count);
        assert!(manifest["strain"].is_object());
        assert!(manifest["scy"].is_object());

        let reloaded =
            Recipe::from_json(&fs::read_to_string(dir.join("recipe.rsk.json")).unwrap())
                .expect("recipe.rsk.json must reload cleanly");
        assert_eq!(reloaded.industrial, recipe.industrial);
        assert_eq!(reloaded.accessories.len(), expected_count);

        let _ = fs::remove_dir_all(&dir);
    }
}
