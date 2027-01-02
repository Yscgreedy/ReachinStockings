//! Dedicated opt-in command; ordinary export options are intentionally not
//! inherited, so no external body, LOD replacement or implicit recipe edit.
use std::{fs::File, io::Read, path::PathBuf};

use reachin_core::Recipe;
use reachin_export::charted_pair::{ChartRoughness, export_charted_pair};

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let mut recipe = None;
    let mut out = None;
    let mut control = ChartRoughness::default();
    if !args.len().is_multiple_of(2) {
        return Err("charted pair expects flag/value pairs".into());
    }
    for pair in args.as_chunks::<2>().0 {
        let flag = pair[0].as_str();
        let value = &pair[1];
        match flag {
            "--recipe" if recipe.is_none() => recipe = Some(PathBuf::from(value)),
            "--out" if out.is_none() => out = Some(PathBuf::from(value)),
            "--left-specular-roughness" if control.left.is_none() => {
                control.left = Some(
                    super::parse_unit_override(flag, value)?
                        .ok_or("charted pair roughness expects an explicit value in 0..=1")?,
                );
            }
            "--right-specular-roughness" if control.right.is_none() => {
                control.right = Some(
                    super::parse_unit_override(flag, value)?
                        .ok_or("charted pair roughness expects an explicit value in 0..=1")?,
                );
            }
            _ => {
                return Err(format!(
                    "unknown, duplicate or unsupported charted pair option {flag}"
                ));
            }
        }
    }
    let path = recipe.ok_or("missing --recipe")?;
    let out = out.ok_or("missing --out")?;
    let mut raw = String::new();
    const MAX_RECIPE: u64 = 1_048_576;
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_RECIPE + 1)
        .read_to_string(&mut raw)
        .map_err(|e| e.to_string())?;
    if raw.len() as u64 > MAX_RECIPE {
        return Err("charted pair recipe exceeds 1 MiB".into());
    }
    let recipe = Recipe::from_json(&raw).map_err(|e| e.to_string())?;
    let receipt = export_charted_pair(&recipe, control, &out)?;
    println!(
        "Charted pair LOD0: {} triangles; 3 isolated material domains; {}",
        receipt["triangles"],
        out.display()
    );
    Ok(())
}
