use std::{fs, io::Read, path::PathBuf};
use reachin_core::{leg_override::LegOverrides, wardrobe::Wardrobe};

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let mut wardrobe = None;
    let mut overrides = None;
    let mut out = None;
    let mut chart_map = None;
    let mut zones = None;
    let mut dye_layers = None;
    let mut area_filter = false;
    let mut retained_lods=false;
    let mut i = 0;
    while i < args.len() {
        if args[i]=="--chart-retained-lods" {
            if retained_lods {return Err("duplicate single-leg option --chart-retained-lods".into());}
            retained_lods=true;i+=1;continue;
        }
        if args[i] == "--dye-filter" {
            if area_filter {
                return Err("duplicate single-leg option --dye-filter".into());
            }
            let value = args.get(i + 1).filter(|s| !s.starts_with("--"))
                .ok_or("missing single-leg option value")?;
            if value != "area" {
                return Err("--dye-filter supports only area; omit for legacy center sampling".into());
            }
            area_filter = true;
            i += 2;
            continue;
        }
        let slot = match args[i].as_str() {
            "--wardrobe" => &mut wardrobe,
            "--overrides" => &mut overrides,
            "--out" => &mut out,
            "--zone-bands" => &mut zones,
            "--chart-map" => &mut chart_map,
            "--dye-layers" => &mut dye_layers,
            flag => return Err(format!("unknown single-leg option {flag}")),
        };
        if slot.is_some() { return Err(format!("duplicate single-leg option {}", args[i])); }
        let value = args.get(i+1).filter(|s| !s.starts_with("--")).ok_or("missing single-leg option value")?;
        *slot = Some(PathBuf::from(value));
        i += 2;
    }
    if zones.is_some() && !retained_lods {
        return Err("--zone-bands requires --chart-retained-lods".into());
    }
    if retained_lods && chart_map.is_none() {return Err("--chart-retained-lods requires --chart-map".into());}
    if dye_layers.is_some() && retained_lods {
        return Err("--dye-layers with --chart-retained-lods is not supported".into());
    }
    if area_filter && dye_layers.is_none() {
        return Err("--dye-filter requires --dye-layers".into());
    }
    let read = |path: Option<PathBuf>, flag: &str| {
        fs::read_to_string(path.ok_or_else(|| format!("missing {flag}"))?).map_err(|e|format!("read {flag}: {e}"))
    };
    let wardrobe = Wardrobe::from_json(&read(wardrobe,"--wardrobe")?)?;
    let edits = LegOverrides::from_json(&read(overrides,"--overrides")?)?;
    let out=out.ok_or("missing --out")?;
    if let Some(path) = dye_layers {
        if let Some(chart)=chart_map {
            let bytes=read_chart_map(chart)?;
            reachin_export::single_leg::export_single_leg_package_with_chart_and_dye(&wardrobe,&edits,&out,&bytes,&path,area_filter)
        } else if area_filter {
            reachin_export::single_leg::export_single_leg_package_with_area_filtered_dye(&wardrobe, &edits, &out, &path)
        } else {
            reachin_export::single_leg::export_single_leg_package_with_dye_layers(&wardrobe, &edits, &out, &path)
        }
    } else if let Some(path)=chart_map {
        let bytes=read_chart_map(path)?;
        if let Some(path) = zones {
            let mut input = Vec::new();
            fs::File::open(path).and_then(|f| f.take(65537).read_to_end(&mut input))
                .map_err(|e| format!("read --zone-bands: {e}"))?;
            reachin_export::single_leg::export_single_leg_package_with_zone_bands(&wardrobe, &edits, &out, &bytes, &input)
        } else if retained_lods {
            reachin_export::single_leg::export_single_leg_package_with_retained_lods(&wardrobe,&edits,&out,&bytes)
        } else {
            reachin_export::single_leg::export_single_leg_package_with_chart_map(&wardrobe,&edits,&out,&bytes)
        }
    } else {
        reachin_export::single_leg::export_single_leg_package(&wardrobe,&edits,&out)
    }
}

fn read_chart_map(path:PathBuf)->Result<String,String>{
    use reachin_export::single_leg::MAX_CHART_MAP_BYTES;
    let file=fs::File::open(path).map_err(|e|format!("read --chart-map: {e}"))?;
    let mut bytes=Vec::new();
    file.take(MAX_CHART_MAP_BYTES as u64+1).read_to_end(&mut bytes).map_err(|e|format!("read --chart-map: {e}"))?;
    if bytes.len()>MAX_CHART_MAP_BYTES {return Err("chart map exceeds input byte limit".into());}
    String::from_utf8(bytes).map_err(|e|format!("chart map must be UTF-8: {e}"))
}
