//! Opt-in delivery of the baked micro line field to the managed Blender importer.

use crate::{
    encode_png, regional_fit::sha, static_assets::StaticLod, templates::BLENDER_IMPORT_PY,
};
use reachin_core::{Recipe, WeaveType};
use reachin_textile::BakedTextureSet;
use serde_json::{Value, json};

pub const FILE: &str = "textures/MicroKnitAxis.png";

pub fn validate_recipe(recipe: &Recipe) -> Result<(), String> {
    if !matches!(
        recipe.textile.weave_type,
        WeaveType::PlainSheerNylon | WeaveType::MicroRib
    ) || !recipe.accessories.is_empty()
    {
        return Err(
            "Blender knit axis requires PlainSheerNylon or MicroRib without accessories".into(),
        );
    }
    Ok(())
}

pub struct Delivery {
    pub png: Vec<u8>,
    resolution: u32,
}

impl Delivery {
    pub fn bake(textures: &BakedTextureSet, lod0: &StaticLod) -> Result<Self, String> {
        if !lod0.has_tangents() {
            return Err("Blender knit axis requires an explicit LOD0 MikkTSpace basis".into());
        }
        let axis = textures
            .micro_knit_axis
            .as_ref()
            .ok_or("The textile bake did not produce a micro knit-axis field")?;
        let micro = &textures.micro_detail_normal;
        if axis.width != axis.height
            || !(64..=1024).contains(&axis.width)
            || (axis.width, axis.height) != (micro.width, micro.height)
            || axis.pixels.len() != (axis.width * axis.height * 4) as usize
        {
            return Err("Micro knit-axis field and micro normal grids must match".into());
        }
        Ok(Self {
            png: encode_png(axis)?,
            resolution: axis.width,
        })
    }

    pub fn manifest(&self, glb_sha: &str, micro: &[u8], openpbr: &[u8], recipe: &[u8]) -> Value {
        json!({
            "version": 1,
            "file": FILE,
            "encoding": "rgba8_core_uv_line_moment",
            "resolution": self.resolution,
            "sha256": {
                "stocking_lod0.glb": glb_sha,
                "openpbr_material.json": sha(openpbr),
                "recipe.rsk.json": sha(recipe),
                "textures/MicroDetail_Normal.png": sha(micro),
                FILE: sha(&self.png),
            },
        })
    }
}

pub fn import_script() -> String {
    // Assemble only the opted-in importer; default packages retain the exact
    // canonical template. Both host paths compile the same shader source.
    let shared = include_str!("../../../plugins/blender/reachin_stockings/knit_axis.py");
    let managed = include_str!("blender_knit_axis.py");
    let importer = BLENDER_IMPORT_PY
        .replacen(
            "\nopenpbr = {}\n",
            "\ncheck_knit_axis_input_sizes(here)\nopenpbr = {}\n",
            1,
        )
        .replacen(
            "\nexisting_images = {img.as_pointer() for img in bpy.data.images}\n",
            "\nknit_axis = preflight_knit_axis(manifest, color_plan)\nexisting_images = {img.as_pointer() for img in bpy.data.images}\n",
            1,
        )
        .replacen(
            "\nif bsdf is not None:\n",
            "\nif bsdf is None:\n    raise ValueError(\"Blender knit axis requires the imported Principled BSDF\")\nif bsdf is not None:\n",
            1,
        )
        .replacen(
            "\n    optics = load_optics_v1(manifest, alpha, color_plan)\n",
            "\n    optics = load_optics_v1(manifest, alpha, color_plan)\n    if (\"optics\" in manifest) != (optics is not None):\n        raise ValueError(\"Blender knit axis: verified optical path could not be realized\")\n",
            1,
        )
        .replacen(
            "\n    # 16-bit SubD displacement map wiring.\n",
            "\n    bind_managed_knit_axis(knit_axis, color_plan, mat, bsdf, mapping.outputs[\"Vector\"], glb_axis_mode)\n\n    # 16-bit SubD displacement map wiring.\n",
            1,
        );
    format!(
        "{importer_header}\n\n{shared}\n\n{managed}\n\n{importer}",
        importer_header = "# ReachinStockings opted-in Blender 5.3+ knit-axis import",
    )
}
