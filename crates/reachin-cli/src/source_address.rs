//! Explicit retained optical address artifact, never a material export.
use reachin_core::Recipe;
use reachin_export::charted_pair::address::{MAX_MAP_BYTES, export_source_address};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

fn bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > limit {
        return Err("source-address input exceeds its byte limit".into());
    }
    Ok(data)
}
pub(super) fn run(args: &[String]) -> Result<(), String> {
    let mut recipe = None;
    let mut map = None;
    let mut out = None;
    if !args.len().is_multiple_of(2) {
        return Err("source-address expects flag/value pairs".into());
    }
    for pair in args.as_chunks::<2>().0 {
        match pair[0].as_str() {
            "--recipe" if recipe.is_none() => recipe = Some(PathBuf::from(&pair[1])),
            "--map" if map.is_none() => map = Some(PathBuf::from(&pair[1])),
            "--out" if out.is_none() => out = Some(PathBuf::from(&pair[1])),
            other => {
                return Err(format!(
                    "unknown, duplicate or unsupported source-address flag {other}"
                ));
            }
        }
    }
    let recipe = recipe.ok_or("missing --recipe")?;
    let map = map.ok_or("missing --map")?;
    let out = out.ok_or("missing --out")?;
    let raw = bounded(&recipe, 1_048_576)?;
    let recipe = Recipe::from_json(std::str::from_utf8(&raw).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let map = bounded(&map, MAX_MAP_BYTES)?;
    let receipt = export_source_address(&recipe, &map, &out)?;
    println!(
        "Source address: {} certified geometric raw faces; no material applied; {}",
        receipt["proof"]["raw_source_faces"],
        out.display()
    );
    Ok(())
}
