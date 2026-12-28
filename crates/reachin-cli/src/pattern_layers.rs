use reachin_core::{
    pattern_layer::{
        PatternLayers,
        preview::{Preview, SIZE},
    },
    wardrobe::Scope,
};
use reachin_export::pattern_png::PngMasks;
use reachin_textile::baker::builtin_design_mask;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
};

fn load(path: &str) -> Result<PatternLayers, String> {
    let mut bytes = Vec::new();
    const LIMIT: u64 = 2 * 1024 * 1024;
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() as u64 > LIMIT {
        return Err("layer input exceeds 2 MiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("{path}: {e}"))
}

fn load_masks<'a>(
    masks: &mut PngMasks,
    doc: &PatternLayers,
    path: &str,
    args: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
) -> Result<(), String> {
    let mut paths = BTreeMap::new();
    while args.next_if_eq(&"--png").is_some() {
        let hash = args.next().ok_or("missing PNG SHA-256")?;
        let file = args.next().ok_or("missing PNG path")?;
        if !doc.assets().iter().any(|a| a.content_sha256 == hash)
            || paths.insert(hash, Path::new(file)).is_some()
        {
            return Err("unknown or duplicate PNG mapping".into());
        }
    }
    masks.load(doc, Path::new(path), &paths)
}

fn png(color: png::ColorType, data: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, SIZE as u32, SIZE as u32);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(data)?;
        writer.finish()?;
    }
    Ok(bytes)
}

fn maps(view: &Preview) -> Result<[Vec<u8>; 3], png::EncodingError> {
    let mut mask = Vec::new();
    let mut dye = Vec::new();
    let mut craft = Vec::new();
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for p in view.pixels() {
        mask.push(byte(p.mask_coverage));
        dye.extend(p.dye_premul_linear_rgb.map(byte));
        dye.push(byte(p.dye_coverage));
        craft.extend(p.craft_intent.map(byte));
    }
    Ok([
        png(png::ColorType::Grayscale, &mask)?,
        png(png::ColorType::Rgba, &dye)?,
        png(png::ColorType::Rgba, &craft)?,
    ])
}

fn save(
    out: &Path,
    doc: &PatternLayers,
    left: &Preview,
    right: &Preview,
    masks: &PngMasks,
) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?;
    // Guard against precision loss at a region edge on reopen.
    let reopened: PatternLayers = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
    if &reopened != doc {
        return Err("layer values cannot roundtrip exactly".into());
    }
    let mut files = vec![("layers.json".to_string(), json)];
    for (side, view) in [("left", left), ("right", right)] {
        let images = maps(view).map_err(|e| e.to_string())?;
        for (channel, data) in ["mask", "dye", "craft"].into_iter().zip(images) {
            files.push((format!("{side}-{channel}.png"), data));
        }
    }
    // A save is a new revision. Never replace a prior package, even an empty directory.
    fs::create_dir(out).map_err(|e| format!("create {}: {e}", out.display()))?;
    let mut created = Vec::new();
    for (name, data) in files
        .iter()
        .map(|(n, d)| (n.clone(), d.as_slice()))
        .chain(masks.files())
    {
        let path = out.join(name);
        let result = fs::File::create_new(&path).and_then(|mut f| {
            created.push(path);
            f.write_all(data)?;
            f.sync_all()
        });
        if let Err(e) = result {
            for file in created {
                let _ = fs::remove_file(file);
            }
            let _ = fs::remove_dir(out);
            return Err(format!("save {}: {e}", out.display()));
        }
    }
    Ok(())
}

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let mut args = args.iter().map(String::as_str).peekable();
    if args.next() != Some("--input") {
        return Err("expected --input first".into());
    }
    let path = args.next().ok_or("missing layer input")?;
    let mut doc = load(path)?;
    let mut masks = PngMasks::default();
    load_masks(&mut masks, &doc, path, &mut args)?;
    let mut left = Preview::new(Scope::Left, builtin_design_mask)?;
    let mut right = Preview::new(Scope::Right, builtin_design_mask)?;
    let mut steps = Vec::new();
    loop {
        let l = left.update_with_assets(&doc, Some(&masks))?;
        let r = right.update_with_assets(&doc, Some(&masks))?;
        steps.push(serde_json::json!({"left":l,"right":r}));
        match args.next().ok_or("missing --out")? {
            "--out" => {
                let out = args.next().ok_or("missing output directory")?;
                if args.next().is_some() {
                    return Err("--out must be last".into());
                }
                save(Path::new(out), &doc, &left, &right, &masks)?;
                println!("{}", serde_json::json!({"steps":steps,"size":SIZE}));
                return Ok(());
            }
            "--edit" => {
                let path = args.next().ok_or("missing edit path")?;
                let edit = load(path)?;
                if edit.piece_id() != doc.piece_id() || edit.piece_scope() != doc.piece_scope() {
                    return Err("edit must keep piece identity and scope".into());
                }
                load_masks(&mut masks, &edit, path, &mut args)?;
                doc = edit;
            }
            "--copy" => doc.copy_layer(
                args.next().ok_or("missing source ID")?,
                args.next().ok_or("missing new ID")?.to_string(),
            )?,
            "--order" => {
                let ids: Vec<String> =
                    serde_json::from_str(args.next().ok_or("missing order array")?)
                        .map_err(|e| e.to_string())?;
                doc.reorder(&ids)?;
            }
            other => return Err(format!("unknown pattern-layers option {other}")),
        }
    }
}
