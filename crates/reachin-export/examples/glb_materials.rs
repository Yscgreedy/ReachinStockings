//! Read the material payload from a single GLB, without loading any sidecars.

use std::{env, fs};

use reachin_export::glb_material::{MaterialDelivery, read_glb_materials};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = env::args_os().nth(1) else {
        return Err("usage: glb_materials <path/to/stocking.glb>".into());
    };
    let bytes = fs::read(path)?;
    let materials: Vec<_> = read_glb_materials(&bytes)?
        .into_iter()
        .enumerate()
        .map(|(index, material)| match material {
            MaterialDelivery::Embedded(data) => json!({
                "index": index,
                "status": "embedded",
                "payload": data.metadata,
                "optics_resolution": data.optics.as_ref().map(|map| [map.width, map.height]),
            }),
            MaterialDelivery::StandardGltf { reason } => json!({
                "index": index,
                "status": "standard_gltf",
                "diagnostic": reason,
            }),
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&materials)?);
    Ok(())
}
