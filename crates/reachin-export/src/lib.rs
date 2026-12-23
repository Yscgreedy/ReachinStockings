//! Engineering asset exporter: glTF 2.0/GLB (with UE5/MetaHuman skeleton, skin weights,
//! squish morph target & embedded PBR PNGs), all-quad SubD OBJ, standalone PNG textures,
//! Blender import script, and UE5 Custom HLSL Material Function reference.

pub mod glb;
pub mod obj;
pub mod templates;

use std::{
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
};

use reachin_body::{BodyProfile, ReferenceMannequin};
use reachin_core::Recipe;
use reachin_geometry::generate_stocking_assets;
use reachin_textile::{BakedImage, bake_textile_maps};

/// Summary returned after exporting a full asset package.
#[derive(Debug, Clone)]
pub struct ExportReport {
    pub out_dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub lod0_tris: usize,
    pub lod0_quads: usize,
    pub lod1_tris: usize,
    pub lod2_tris: usize,
}

fn encode_png(img: &BakedImage) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(BufWriter::new(&mut buf), img.width, img.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png header error: {e}"))?;
        writer
            .write_image_data(&img.pixels)
            .map_err(|e| format!("png write error: {e}"))?;
    }
    Ok(buf)
}

/// Export a complete game + offline CG asset package for `recipe` into `out_dir`.
pub fn export_package(recipe: &Recipe, out_dir: &Path) -> Result<ExportReport, String> {
    let tex_dir = out_dir.join("textures");
    fs::create_dir_all(&tex_dir).map_err(|e| format!("create dir failed: {e}"))?;

    let assets = generate_stocking_assets(recipe);
    let body = ReferenceMannequin::new();
    let skeleton = body.skeleton();
    let textures = bake_textile_maps(recipe);

    let bc_png = encode_png(&textures.base_color)?;
    let n_png = encode_png(&textures.normal)?;
    let orm_png = encode_png(&textures.orm)?;
    let dsa_png = encode_png(&textures.denier_stretch_alpha)?;
    let micro_png = encode_png(&textures.micro_detail_normal)?;

    let mut files = Vec::new();

    // 1. Standalone PBR/NPR textures.
    for (name, bytes) in [
        ("BaseColor.png", &bc_png),
        ("Normal.png", &n_png),
        ("ORM.png", &orm_png),
        ("DenierStretchAlpha.png", &dsa_png),
        ("MicroDetail_Normal.png", &micro_png),
    ] {
        let p = tex_dir.join(name);
        fs::write(&p, bytes).map_err(|e| format!("write {name} failed: {e}"))?;
        files.push(p);
    }

    // 2. Rigged GLB files with embedded PBR textures & squish morph target.
    let write_glb = |filename: &str, mesh| -> Result<PathBuf, String> {
        let bytes = glb::build_glb(
            mesh,
            skeleton,
            recipe.export.export_body_squish_morph,
            &bc_png,
            &n_png,
            &orm_png,
        );
        let p = out_dir.join(filename);
        fs::write(&p, bytes).map_err(|e| format!("write {filename} failed: {e}"))?;
        Ok(p)
    };

    files.push(write_glb("stocking_lod0.glb", &assets.lod0)?);
    if recipe.export.export_lods {
        files.push(write_glb("stocking_lod1.glb", &assets.lod1)?);
        files.push(write_glb("stocking_lod2.glb", &assets.lod2)?);
    }

    // 3. Offline CG all-quad SubD-ready OBJ.
    let obj_path = out_dir.join("stocking_subd.obj");
    fs::write(&obj_path, obj::build_quad_obj(&assets.lod0))
        .map_err(|e| format!("write obj failed: {e}"))?;
    files.push(obj_path);

    // 4. Deterministic Recipe IR snapshot.
    let recipe_path = out_dir.join("recipe.rsk.json");
    let recipe_json = recipe
        .to_json_pretty()
        .map_err(|e| format!("serialize recipe failed: {e}"))?;
    fs::write(&recipe_path, recipe_json).map_err(|e| format!("write recipe failed: {e}"))?;
    files.push(recipe_path);

    // 5. Engine bridge templates.
    let blender_path = out_dir.join("import_blender.py");
    fs::write(&blender_path, templates::BLENDER_IMPORT_PY)
        .map_err(|e| format!("write blender script failed: {e}"))?;
    files.push(blender_path);

    let ue5_path = out_dir.join("UE5_Stocking_Material.hlsl");
    fs::write(&ue5_path, templates::UE5_STOCKING_HLSL)
        .map_err(|e| format!("write ue5 hlsl failed: {e}"))?;
    files.push(ue5_path);

    Ok(ExportReport {
        out_dir: out_dir.to_path_buf(),
        files,
        lod0_tris: assets.lod0.tri_count(),
        lod0_quads: assets.lod0.quad_count(),
        lod1_tris: assets.lod1.tri_count(),
        lod2_tris: assets.lod2.tri_count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::find_preset;

    #[test]
    fn export_package_writes_valid_glb_obj_and_pngs() {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.export.macro_resolution = 256;
        recipe.export.micro_resolution = 64;

        let dir = std::env::temp_dir().join("reachin_export_unit_test");
        let _ = fs::remove_dir_all(&dir);
        let report = export_package(&recipe, &dir).expect("export must succeed");

        assert!(report.files.len() >= 10);
        let glb_bytes = fs::read(dir.join("stocking_lod0.glb")).unwrap();
        assert_eq!(&glb_bytes[0..4], b"glTF");
        let version = u32::from_le_bytes(glb_bytes[4..8].try_into().unwrap());
        assert_eq!(version, 2);

        let obj_text = fs::read_to_string(dir.join("stocking_subd.obj")).unwrap();
        assert!(obj_text.lines().any(|l| l.starts_with("f ") && l.split_whitespace().count() == 5));

        let _ = fs::remove_dir_all(&dir);
    }
}
