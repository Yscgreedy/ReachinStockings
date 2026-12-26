use std::{fs, path::PathBuf};
use reachin_core::{leg_override::LegOverrides, wardrobe::Wardrobe};

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let mut wardrobe = None;
    let mut overrides = None;
    let mut out = None;
    let mut i = 0;
    while i < args.len() {
        let slot = match args[i].as_str() {
            "--wardrobe" => &mut wardrobe,
            "--overrides" => &mut overrides,
            "--out" => &mut out,
            flag => return Err(format!("unknown single-leg option {flag}")),
        };
        if slot.is_some() { return Err(format!("duplicate single-leg option {}", args[i])); }
        let value = args.get(i+1).filter(|s| !s.starts_with("--")).ok_or("missing single-leg option value")?;
        *slot = Some(PathBuf::from(value));
        i += 2;
    }
    let read = |path: Option<PathBuf>, flag: &str| {
        fs::read_to_string(path.ok_or_else(|| format!("missing {flag}"))?).map_err(|e|format!("read {flag}: {e}"))
    };
    let wardrobe = Wardrobe::from_json(&read(wardrobe,"--wardrobe")?)?;
    let edits = LegOverrides::from_json(&read(overrides,"--overrides")?)?;
    reachin_export::single_leg::export_single_leg_package(&wardrobe, &edits, &out.ok_or("missing --out")?)
}
