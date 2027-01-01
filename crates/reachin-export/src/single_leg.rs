//! Opt-in single active leg production export. The ordinary Recipe/GLB/ABI
//! entry points remain bilateral; this package explicitly records its side.
pub(crate) mod dye_layers;

use std::{fs, path::Path};

use reachin_core::{NormalConvention, PatternType, Recipe,
    leg_override::{LegOutcome, LegOverrides, LegSide, PatternU}, wardrobe::Wardrobe};
use serde_json::json;

use crate::{encode_png, encode_png8, glb::SheenMapping, static_assets::{compile_single_leg, compile_single_leg_with_dye},
    style_topology_json, chart_reference::ChartMap};

pub use crate::chart_reference::MAX_CHART_MAP_BYTES;

pub(crate) fn resolve_recipe(wardrobe: &Wardrobe, overrides: &LegOverrides) -> Result<(LegSide, Recipe), String> {
    let piece = wardrobe.piece(&overrides.input().piece_id).ok_or("unknown single-leg piece")?;
    if wardrobe.inner_to_outer().filter(|p| p.visible).count() != 1 || !piece.visible
        || wardrobe.context().product.key != piece.product {
        return Err("single-leg export requires exactly one visible piece in its own body context".into());
    }
    let sides = overrides.resolve(wardrobe)?;
    let mut active = None;
    for entry in &sides {
        match &entry.outcome {
            LegOutcome::Active { descriptor } if active.is_none() => active = Some((entry.side, descriptor)),
            LegOutcome::Active { .. } => return Err("two active legs are not supported by this export".into()),
            LegOutcome::Inactive { .. } => {},
            LegOutcome::Unsupported { reason } => return Err(format!("unsupported {:?}: {reason:?}", entry.side)),
        }
    }
    let (side, descriptor) = active.ok_or("no active independent leg")?;
    if descriptor.material.donor_product != piece.product || descriptor.knit.donor_product != piece.product {
        return Err("single-leg export does not yet support cross-product material/knit donors".into());
    }
    let template = wardrobe.template(&piece.product).ok_or("unresolved single-leg template")?;
    let mut recipe = template.clone().into_recipe()?;
    recipe.silhouette.cut_type = descriptor.length.cut;
    recipe.silhouette.s_start = descriptor.length.s_start;
    recipe.silhouette.s_end = descriptor.length.s_end;
    recipe.silhouette.open_toe = descriptor.toe.open;
    recipe.textile.reinforced_toe = descriptor.toe.reinforced;
    recipe.industrial.relaxed_length_mm = descriptor.length.rest_length_mm;
    recipe.textile.base_color = descriptor.base_color;
    recipe.textile.top_color = descriptor.top_color;
    if let Some(pattern) = descriptor.pattern {
        if pattern.u != PatternU::Native {
            return Err("reflected pattern coordinates are not yet supported by this production bake".into());
        }
        recipe.textile.pattern = pattern.motif;
        recipe.textile.pattern_scale = pattern.scale;
        recipe.textile.pattern_opacity = pattern.opacity;
        recipe.textile.pattern_color = pattern.color;
    } else {
        recipe.textile.pattern = PatternType::None;
    }
    if recipe.silhouette.coverage_bounds() != descriptor.effective_coverage {
        return Err("resolved coverage cannot be represented without a legacy clamp".into());
    }
    if !recipe.export.export_lods {
        return Err("single-leg package requires export_lods for its LOD identity receipt".into());
    }
    Ok((side, recipe))
}

/// Resolve explicit side state, compile one garment domain and emit rigged
/// LOD0/1/2 GLBs with embedded PBR images. The body reference remains full;
/// it is exported separately as a neutral preview OBJ, not a garment mesh.
/// The destination must not exist. Invalid inputs fail before any writes.
pub fn export_single_leg_package(wardrobe: &Wardrobe, overrides: &LegOverrides, out: &Path) -> Result<(), String> {
    export_single_leg_package_inner(wardrobe, overrides, out, None, false, None, None)
}

/// Opt-in actual LOD0 source/corner chart diagnostics. Chart addresses are
/// explicit nominal authoring, not inferred anatomy or applied material UVs.
pub fn export_single_leg_package_with_chart_map(wardrobe:&Wardrobe, overrides:&LegOverrides, out:&Path, chart_map:&str)->Result<(),String>{
    export_single_leg_package_inner(wardrobe,overrides,out,Some(ChartMap::parse(chart_map)?),false,None, None)
}

/// Keep the existing V1 chart_samples.json unchanged and additionally report
/// exact ordered face retention for LOD1/2. Requires an authored chart map.
pub fn export_single_leg_package_with_retained_lods(wardrobe:&Wardrobe, overrides:&LegOverrides, out:&Path, chart_map:&str)->Result<(),String>{
    export_single_leg_package_inner(wardrobe,overrides,out,Some(ChartMap::parse(chart_map)?),true,None, None)
}

/// Consume a retained PatternLayer document in the actual selected-leg bake.
/// Preview images, original source paths and host node edits are not required.
pub fn export_single_leg_package_with_dye_layers(
    wardrobe: &Wardrobe,
    overrides: &LegOverrides,
    out: &Path,
    layers: &Path,
) -> Result<(), String> {
    export_single_leg_package_inner(wardrobe, overrides, out, None, false, Some((layers, dye_layers::Filter::Center)), None)
}

/// Integrate the composited retained dye over each production texel. Accepts
/// only supported full-region, identity-placement PNG grids; never falls
/// back to center samples or changes garment opacity.
pub fn export_single_leg_package_with_area_filtered_dye(
    wardrobe: &Wardrobe,
    overrides: &LegOverrides,
    out: &Path,
    layers: &Path,
) -> Result<(), String> {
    export_single_leg_package_inner(wardrobe, overrides, out, None, false, Some((layers, dye_layers::Filter::Area)), None)
}

/// Independently validate and retain the authored sparse LOD0 chart observations
/// and the dye on production TEXCOORD_0. The chart does not remap the dye.
pub fn export_single_leg_package_with_chart_and_dye(
    wardrobe: &Wardrobe,
    overrides: &LegOverrides,
    out: &Path,
    chart_map: &str,
    layers: &Path,
    area_filter: bool,
) -> Result<(), String> {
    let filter = if area_filter { dye_layers::Filter::Area } else { dye_layers::Filter::Center };
    export_single_leg_package_inner(wardrobe, overrides, out, Some(ChartMap::parse(chart_map)?), false, Some((layers, filter)), None)
}

/// Emit additional material variants only for exact retained chart faces.
pub fn export_single_leg_package_with_zone_bands(
    wardrobe: &Wardrobe, overrides: &LegOverrides, out: &Path, chart_map: &str, bands: &[u8],
) -> Result<(), String> {
    export_single_leg_package_inner(wardrobe, overrides, out, Some(ChartMap::parse(chart_map)?), true, None, Some(bands))
}

fn export_single_leg_package_inner(wardrobe:&Wardrobe, overrides:&LegOverrides, out:&Path, chart_map:Option<ChartMap>, retained_lods:bool, dye_layers:Option<(&Path, dye_layers::Filter)>, zone_input:Option<&[u8]>)->Result<(),String>{
    match fs::symlink_metadata(out) {
        Ok(_) => return Err("single-leg output directory already exists".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {},
        Err(err) => return Err(format!("inspect single-leg output destination: {err}")),
    }
    if retained_lods && dye_layers.is_some() { return Err("dye with chart-retained-lods is not supported".into()); }
    let (side, recipe) = resolve_recipe(wardrobe, overrides)?;
    let piece = wardrobe.piece(&overrides.input().piece_id).ok_or("unknown piece")?;
    let template = wardrobe.template(&piece.product).ok_or("unresolved template")?;
    if let Some(map)=&chart_map { map.validate_binding(piece,template,side)?; }
    if let Some(input) = zone_input {
        if input.len() > 65536 { return Err("zone input exceeds 64 KiB".into()); }
        if recipe.pose.mannequin != reachin_core::BuiltinMannequin::Cc0FemaleStandard || !recipe.silhouette.open_toe {
            return Err("zone bands require Standard open-toe".into());
        }
    }
    let dye = dye_layers
        .map(|(path, filter)| dye_layers::Delivery::compile(path, &piece.id, piece.scope, side, &recipe, filter))
        .transpose().map_err(|err| err.to_string())?;
    let (mut compiled, source, faces, retained) = if let Some(dye) = &dye {
        compile_single_leg_with_dye(&recipe, side, chart_map.as_ref(), retained_lods, Some(&dye.raster))?
    } else {
        compile_single_leg(&recipe, side, chart_map.as_ref(), retained_lods)?
    };
    let zones = if let Some(input) = zone_input {
        crate::glb::zone_bands::Plan::compile(
            input, &piece.product, chart_map.as_ref().ok_or("missing chart")?,
            faces.as_deref().ok_or("missing source references")?,
            retained.as_ref().ok_or("missing retained LOD references")?,
        )?
    } else { None };
    let mut variants = Vec::new();
    let bc = encode_png(&compiled.textures.base_color)?;
    let orm = encode_png(&compiled.textures.orm)?;
    if recipe.export.normal_convention == NormalConvention::DirectX {
        for pixel in compiled.textures.normal.pixels.as_chunks_mut::<4>().0 { pixel[1] = 255 - pixel[1]; }
    }
    let normal = encode_png(&compiled.textures.normal)?;
    let micro = encode_png(&compiled.textures.micro_detail_normal)?;
    let optics = compiled.optical_footprint.as_ref().map(|image| {
        encode_png8(image.width, image.height, png::ColorType::Rgb, &image.pixels_rgb)
    }).transpose()?;
    let sheen = if recipe.export.gltf_weighted_sheen { SheenMapping::WeightedFuzz } else { SheenMapping::LegacyTint };
    let mut files: Vec<(&str, Vec<u8>)> = Vec::new();
    let mut lod_reports = Vec::new();
    for (i, lod) in compiled.lods.iter().enumerate() {
        let identity = json!({"piece_id": piece.id, "product": piece.product, "side": side,
            "body_asset": template.body.key, "bundled_body": recipe.pose.mannequin.id(), "lod": i,
            "source_domain": "exclusive_bundled_neutral_bind_leg"});
        let glb = lod.prepared.document_with_accessories(&compiled.skeleton, &compiled.pbr, sheen,
            &bc, &normal, &orm, &[])
            .with_material_delivery(&compiled.pbr, &recipe, compiled.reference.as_ref(), &micro, optics.as_deref())
            .with_single_leg_identity(identity);
        if let Some(plan) = &zones {
            let filename = ["zone_lod0.glb", "zone_lod1.glb", "zone_lod2.glb"][i];
            variants.push((filename, plan.pack(i, &glb)?));
        }
        let glb = glb.pack();
        let raw = [&compiled.assets.lod0, &compiled.assets.lod1, &compiled.assets.lod2][i];
        lod_reports.push(json!({"lod":i, "file":lod.filename, "side":side,
            "source_vertices":raw.vertex_count(), "source_triangles":raw.tri_count(),
            "export_vertices":lod.mesh().vertex_count(), "export_triangles":lod.mesh().tri_count(),
            "tangents":lod.has_tangents(), "topology":style_topology_json(lod.filename,&lod.topology)}));
        files.push((lod.filename, glb));
    }
    let contact = compiled.assets.contact.as_ref().map(|contact| {
        if contact.gap.len() != compiled.assets.lod0.vertex_count()
            || !contact.residual_m.is_finite() || contact.residual_m < 0.0
            || contact.gap.iter().any(|&g| !(0.0..=reachin_geometry::contact::MAX_LIFT_M).contains(&g)) {
            return Err("invalid single-leg contact-envelope diagnostic");
        }
        Ok(json!({"meaning":"normal lift above mesher envelope, not skin clearance or pressure",
            "vertices":contact.gap.len(), "iterations":contact.iterations,
            "residual_m":contact.residual_m, "max_lift_m":contact.gap.iter().copied().fold(0.0f32,f32::max)}))
    }).transpose()?;
    let preview = &compiled.assets.body_preview;
    let mut manifest = json!({"version":1, "piece_id":piece.id, "product":piece.product, "side":side,
        "body_asset":template.body.key, "bundled_body":recipe.pose.mannequin.id(),
        "coverage":recipe.silhouette.coverage_bounds(), "closed_toe":!recipe.silhouette.open_toe,
        "effective_fields":{"cut":recipe.silhouette.cut_type,"relaxed_length_mm":recipe.industrial.relaxed_length_mm,
            "reinforced_toe":recipe.textile.reinforced_toe,"pattern":{"motif":recipe.textile.pattern,
            "scale":recipe.textile.pattern_scale,"opacity":recipe.textile.pattern_opacity,
            "color":recipe.textile.pattern_color,"u":"native"}},
        "source_domain":{"meaning":"original neutral body triangle ordinals and vertex IDs before garment construction, not output corner IDs",
            "side":source.side, "body_vertex_ids":source.body_vertex_ids, "body_triangle_ids":source.body_triangle_ids,
            "toe_ridge_vertices":source.toe_ridge_vertices, "toe_cap_vertices":source.toe_cap_vertices},
        "body_preview":{"file":"body_preview.obj", "vertices":preview.vertex_count(), "triangles":preview.tri_count(), "full_reference":true},
        "lods":lod_reports, "contact_envelope":contact,
        "replay":{"wardrobe":"wardrobe.json", "leg_overrides":"leg_overrides.json"},
        "unsupported":["arbitrary, generic or posed body", "multiple active legs or pieces", "shared waist", "cross-product donors", "accessories", "reflected pattern U", "render subdivision", "display scene", "anatomical corner chart", "physical collision/pressure validation"]});
    let wardrobe_bytes=wardrobe.to_json_pretty()?.into_bytes();
    let override_bytes=overrides.to_json_pretty()?.into_bytes();
    if let (Some(map),Some(faces))=(&chart_map,faces) {
        let map_bytes=map.input_bytes();
        let samples = map.samples(
            &compiled, &faces, &files[0].1, &wardrobe_bytes, &override_bytes, &map_bytes,
        )?;
        manifest["chart_reference"]=json!({"input":"chart_map.json","samples":"chart_samples.json","lod0_only":true});
        // Distinguish this sparse diagnostic from full anatomical chart mapping.
        let unsupported=manifest["unsupported"].as_array_mut().expect("generated unsupported list");
        if let Some(entry)=unsupported.iter_mut().find(|entry|entry.as_str()==Some("anatomical corner chart")) {
            *entry=json!("full anatomical chart and higher LOD correspondence");
        }
        if let Some(retained)=retained {
            let receipt=crate::chart_retained_lods::samples(&compiled,&retained,&samples,&map_bytes,
                [&files[0].1,&files[1].1,&files[2].1],side)?;
            manifest["chart_retained_lods"]=json!({"file":"chart_retained_lods.json","version":1,"v1_lod0_reference":"chart_samples.json"});
            files.push(("chart_retained_lods.json",receipt));
        } else if retained_lods {return Err("retained LOD observation missing from compiled garment".into());}
        files.push(("chart_map.json",map_bytes));
        files.push(("chart_samples.json",samples.into_bytes()));
    } else if chart_map.is_some() { return Err("chart observation missing from compiled garment".into()); }
    if let (Some(plan), Some(input)) = (zones, zone_input) {
        let mut receipt = plan.receipt;
        if receipt["version"] == 2 {
            use crate::regional_fit::sha;
            receipt["base_color_png_sha256"] = json!(sha(&bc));
            receipt["optics_png_sha256"] = json!(optics.as_deref().map(sha));
            receipt["sources"] = json!(files.iter()
                .filter(|(name, _)| name.ends_with(".glb") || name.starts_with("chart_"))
                .map(|(name, bytes)| (name.to_string(), sha(bytes)))
                .collect::<std::collections::BTreeMap<_, _>>());
        }
        receipt["outputs"] = json!(variants.iter().map(|(file, bytes)|
            json!({"file":file, "sha256":crate::regional_fit::sha(bytes)})).collect::<Vec<_>>());
        manifest["zone_bands"] = json!({"input":"zone_bands.json", "receipt":"zone_receipt.json"});
        files.extend(variants);
        files.push(("zone_bands.json", input.to_vec()));
        files.push(("zone_receipt.json", serde_json::to_vec_pretty(&receipt).map_err(|e|e.to_string())?));
    }
    if let Some(dye) = &dye {
        let mut receipt = dye.manifest();
        receipt["base_color_png_sha256"] = json!(crate::regional_fit::sha(&bc));
        manifest["dye_layers"] = receipt;
    }
    files.push(("body_preview.obj", crate::obj::build_obj(preview).text.into_bytes()));
    files.push(("wardrobe.json", wardrobe_bytes));
    files.push(("leg_overrides.json", override_bytes));
    files.push(("single_leg_manifest.json", serde_json::to_vec_pretty(&manifest).map_err(|e|e.to_string())?));
    // Preflight has finished. create_dir rejects a racing pre-existing destination.
    fs::create_dir(out).map_err(|e| format!("create single-leg output directory: {e}"))?;
    let fixed = files.iter().map(|(name, bytes)| (name.to_string(), bytes.as_slice()));
    let dye_files = dye.iter().flat_map(dye_layers::Delivery::files);
    let mut written = Vec::new();
    for (name, bytes) in fixed.chain(dye_files) {
        let path = out.join(&name);
        let result = if dye.is_some() || zone_input.is_some() {
            use std::io::Write as _;
            fs::File::create_new(&path).and_then(|mut file| {
                written.push(path);
                file.write_all(bytes)
            })
        } else {
            fs::write(path, bytes)
        };
        if let Err(err) = result {
            if dye.is_some() || zone_input.is_some() {
                for path in written {
                    let _ = fs::remove_file(path);
                }
                let _ = fs::remove_dir(out);
            }
            return Err(format!("write {name}: {err}"));
        }
    }
    Ok(())
}
