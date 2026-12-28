use reachin_core::{leg_override::LegOverrides, wardrobe::Wardrobe};
use std::{fs, io::Read, path::PathBuf};

fn read(path: PathBuf, max: usize) -> Result<String, String> {
    let meta =
        fs::symlink_metadata(&path).map_err(|e| format!("inspect {}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > max as u64 {
        return Err(format!(
            "local damage requires a bounded regular input file: {}",
            path.display()
        ));
    }
    let mut bytes = vec![];
    fs::File::open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err(format!("input exceeds byte limit: {}", path.display()));
    }
    String::from_utf8(bytes).map_err(|_| "damage inputs must be UTF-8".into())
}

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let (mut wardrobe, mut overrides, mut chart, mut layer, mut output) =
        (None, None, None, None, None);
    let mut i = 0;
    while i < args.len() {
        let slot = match args[i].as_str() {
            "--wardrobe" => &mut wardrobe,
            "--overrides" => &mut overrides,
            "--chart-map" => &mut chart,
            "--damage-binding" => &mut layer,
            "--out" => &mut output,
            flag => return Err(format!("unknown local damage option {flag}")),
        };
        if slot.is_some() {
            return Err(format!("duplicate local damage option {}", args[i]));
        }
        let value = args
            .get(i + 1)
            .filter(|v| !v.starts_with("--"))
            .ok_or("missing local damage option value")?;
        *slot = Some(PathBuf::from(value));
        i += 2;
    }
    const MAX_REPLAY: usize = 2 * 1024 * 1024;
    let wd = Wardrobe::from_json(&read(wardrobe.ok_or("missing --wardrobe")?, MAX_REPLAY)?)?;
    let edits =
        LegOverrides::from_json(&read(overrides.ok_or("missing --overrides")?, MAX_REPLAY)?)?;
    let map = read(
        chart.ok_or("missing --chart-map")?,
        reachin_export::single_leg::MAX_CHART_MAP_BYTES,
    )?;
    let binding = read(
        layer.ok_or("missing --damage-binding")?,
        reachin_export::damage_leg::MAX_DAMAGE_DOCUMENT_BYTES,
    )?;
    reachin_export::damage_leg::export_local_damage(
        &wd,
        &edits,
        &map,
        binding.as_bytes(),
        &output.ok_or("missing --out")?,
    )
}
