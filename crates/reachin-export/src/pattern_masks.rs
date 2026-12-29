//! Shared bounded coverage for design swatches and retained dye delivery.
mod svg;
use reachin_core::pattern_layer::{AssetKind, MaskAsset, PatternLayers, preview::AssetSampler};
use crate::{pattern_png::PngMasks, regional_fit::sha};
use std::{collections::BTreeMap, fs, io::Read, path::Path, rc::Rc};

#[derive(Default)]
pub struct Masks {
    png: PngMasks,
    svg: BTreeMap<String, Rc<svg::Mask>>,
}

fn filename(hash: &str) -> String {
    format!("svg-mask-v1-{hash}.svg")
}

fn read_svg(path: &Path, hash: &str) -> Result<Vec<u8>, String> {
    const LIMIT: u64 = 64 * 1024;
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| format!("SVG unavailable {}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err("expected regular SVG file".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("SVG exceeds 64 KiB".into());
    }
    if sha(&bytes) != hash {
        return Err("SVG SHA-256 mismatch".into());
    }
    Ok(bytes)
}

impl Masks {
    pub(crate) fn retained(doc: &PatternLayers, path: &Path) -> Result<Self, String> {
        let mut masks = Self::default();
        masks.load(doc, path, &BTreeMap::new(), &BTreeMap::new())?;
        Ok(masks)
    }

    pub(crate) fn dimensions(&self, asset: &MaskAsset) -> Result<[u32; 2], String> {
        match asset.kind {
            AssetKind::PngMask => self.png.dimensions(asset),
            AssetKind::SvgMask if self.svg.contains_key(&asset.content_sha256) => {
                Ok([svg::SIDE as u32; 2])
            }
            _ => Err("missing verified mask".into()),
        }
    }

    // Keep PNG-only delivery byte-compatible. Preview version() must stay
    // constant across unrelated changes to the document's resource set.
    pub(crate) fn receipt_version(&self) -> &'static str {
        if self.svg.is_empty() {
            self.png.version()
        } else {
            self.version()
        }
    }

    pub(crate) fn resources(&self) -> Vec<serde_json::Value> {
        use serde_json::json;
        let png = self.png.files().map(|(file, bytes)| {
            json!({"file": file, "sha256": sha(bytes)})
        });
        let svg = self.svg.iter().map(|(hash, mask)| {
            json!({
                "file": filename(hash), "sha256": hash,
                "rasterizer": "svg-mask-v1", "encoding": "linear_coverage",
                "coverage_grid": [svg::SIDE, svg::SIDE],
                "coverage_u8_sha256": sha(&mask.pixels),
            })
        });
        png.chain(svg).collect()
    }

    /// Explicit mappings are for swatch authoring only.
    pub fn load(
        &mut self,
        doc: &PatternLayers,
        path: &Path,
        png_paths: &BTreeMap<&str, &Path>,
        svg_paths: &BTreeMap<&str, &Path>,
    ) -> Result<(), String> {
        if svg_paths.keys().any(|hash| {
            !doc.assets().iter().any(|a| a.kind == AssetKind::SvgMask && &a.content_sha256 == hash)
        }) {
            return Err("unknown SVG mapping".into());
        }
        let mut png_assets = Vec::new();
        let mut svg_assets = BTreeMap::new();
        for asset in doc.assets() {
            match asset.kind {
                AssetKind::PngMask => png_assets.push(asset.clone()),
                AssetKind::SvgMask => {
                    svg_assets.insert(&asset.content_sha256, &asset.key);
                }
                kind => return Err(format!("unsupported mask kind {kind:?}")),
            }
        }
        if svg_assets.is_empty() {
            self.png.load(doc, path, png_paths)?;
            self.svg.clear();
            return Ok(());
        }
        if svg_assets.len() > 8 {
            return Err("SVG exceeds 8 distinct resources".into());
        }
        if png_assets
            .iter()
            .any(|a| svg_assets.contains_key(&a.content_sha256))
        {
            return Err("unsupported mask kind conflict: same SHA-256 declared PNG and SVG".into());
        }
        let mut next = BTreeMap::new();
        for (hash, key) in svg_assets {
            let sibling = path.with_file_name(filename(hash));
            let file = svg_paths.get(hash.as_str()).copied().unwrap_or(&sibling);
            // Recheck even on a cache hit, including unreferenced declarations.
            let bytes = read_svg(file, hash).map_err(|e| format!("{key:?}: {e}"))?;
            let mask = match self.svg.get(hash) {
                Some(mask) => Rc::clone(mask),
                None => Rc::new(svg::Mask::decode(bytes).map_err(|e| format!("{key:?}: {e}"))?),
            };
            next.insert(hash.clone(), mask);
        }
        // Keep the shared PNG-only loader strict for other consumers.
        let png_doc = PatternLayers::try_new(
            doc.piece_id().to_owned(),
            doc.piece_scope(),
            png_assets,
            vec![],
        )?;
        self.png.load(&png_doc, path, png_paths)?;
        self.svg = next;
        Ok(())
    }

    pub fn files(&self) -> impl Iterator<Item = (String, &[u8])> {
        self.png.files().chain(
            self.svg
                .iter()
                .map(|(hash, mask)| (filename(hash), mask.original.as_slice())),
        )
    }
}

impl AssetSampler for Masks {
    fn version(&self) -> &'static str {
        "png-mask-v1+rgb-luminance-v1+svg-mask-v1"
    }
    fn sample(&self, asset: &MaskAsset, uv: [f64; 2]) -> Result<f32, String> {
        match asset.kind {
            AssetKind::PngMask => self.png.sample(asset, uv),
            AssetKind::SvgMask => self
                .svg
                .get(&asset.content_sha256)
                .map(|m| m.sample(uv))
                .ok_or_else(|| "missing verified SVG".into()),
            kind => Err(format!("unsupported mask kind {kind:?}")),
        }
    }
}
