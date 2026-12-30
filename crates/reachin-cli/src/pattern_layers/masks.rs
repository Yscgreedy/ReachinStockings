use reachin_core::pattern_layer::{AssetKind, PatternLayers};
use reachin_export::pattern_masks::Masks;
use std::{collections::BTreeMap, path::Path};

pub(super) fn load<'a>(
    masks: &mut Masks,
    doc: &PatternLayers,
    path: &str,
    args: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
) -> Result<(), String> {
    let mut png_paths = BTreeMap::new();
    let mut svg_paths = BTreeMap::new();
    loop {
        let (kind, name, paths) = match args.peek().copied() {
            Some("--png") => (AssetKind::PngMask, "PNG", &mut png_paths),
            Some("--svg") => (AssetKind::SvgMask, "SVG", &mut svg_paths),
            _ => break,
        };
        args.next();
        let hash = args
            .next()
            .ok_or_else(|| format!("missing {name} SHA-256"))?;
        let file = args.next().ok_or_else(|| format!("missing {name} path"))?;
        if !doc
            .assets()
            .iter()
            .any(|a| a.kind == kind && a.content_sha256 == hash)
            || paths.insert(hash, Path::new(file)).is_some()
        {
            return Err(format!("unknown or duplicate {name} mapping"));
        }
    }
    masks.load(doc, Path::new(path), &png_paths, &svg_paths)
}
