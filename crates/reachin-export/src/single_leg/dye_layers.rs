//! First production PatternLayer consumer: dye-only mapped onto the exact UV
//! grid used by the selected garment GLB's BaseColor texture.
use std::{fmt, fs, io::Read, path::Path};

use reachin_core::{
    Recipe,
    leg_override::LegSide,
    pattern_layer::{MaskValue, PatternLayers, PatternSource, SamplePoint, preview::AssetSampler},
    wardrobe::Scope,
};
use reachin_textile::baker::DyeRaster;
use serde_json::{Value, json};

use crate::{pattern_png::PngMasks, regional_fit::sha};

const DOCUMENT: &str = "dye_layers.json";
const MAX_LAYERS: usize = 8;
const MAX_GRID: u32 = 1024;

pub(super) enum DyeError {
    Document(String),
    Binding,
    Scope,
    UnsupportedLayer(String),
    Budget,
    Resources(String),
    Sampling(String),
}

impl fmt::Display for DyeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Document(e) => write!(f, "dye_layers_document: {e}"),
            Self::Binding => write!(f, "dye_layers_binding: document piece does not match the selected piece"),
            Self::Scope => write!(f, "dye_layers_scope: incompatible piece scope or inactive document side"),
            Self::UnsupportedLayer(id) => write!(f, "dye_layers_unsupported_layer: {id:?} must use a PNG asset, explicit dye and zero craft intensity"),
            Self::Budget => write!(f, "dye_layers_budget: at most {MAX_LAYERS} layers/assets and {MAX_GRID} macro pixels per axis"),
            Self::Resources(e) => write!(f, "dye_layers_resources: {e}"),
            Self::Sampling(e) => write!(f, "dye_layers_sampling: {e}"),
        }
    }
}

pub(super) struct Delivery {
    pub raster: DyeRaster,
    document: Vec<u8>,
    masks: PngMasks,
    scope: Scope,
    size: u32,
    dye_texels: usize,
}

impl Delivery {
    pub fn compile(
        path: &Path,
        piece: &str,
        piece_scope: Scope,
        side: LegSide,
        recipe: &Recipe,
    ) -> Result<Self, DyeError> {
        let document = read_document(path)?;
        let doc: PatternLayers =
            serde_json::from_slice(&document).map_err(|e| DyeError::Document(e.to_string()))?;
        if doc.piece_id() != piece {
            return Err(DyeError::Binding);
        }
        let scope = match side {
            LegSide::Left => Scope::Left,
            LegSide::Right => Scope::Right,
        };
        let bound = doc.piece_scope();
        if (bound != Scope::Both && bound != scope)
            || (piece_scope != Scope::Both && bound != piece_scope)
        {
            return Err(DyeError::Scope);
        }
        let size = recipe.export.macro_resolution.max(256);
        if size > MAX_GRID || doc.layers().len() > MAX_LAYERS || doc.assets().len() > MAX_LAYERS {
            return Err(DyeError::Budget);
        }
        for layer in doc.layers().iter().filter(|layer| layer.enabled) {
            if !matches!(layer.source, PatternSource::Asset { .. })
                || layer.dye.is_none()
                || layer.craft_intensity != 0.0
            {
                return Err(DyeError::UnsupportedLayer(layer.id.clone()));
            }
        }
        let masks = PngMasks::retained(&doc, path).map_err(DyeError::Resources)?;
        let mut pixels = vec![[0.0; 4]; (size * size) as usize];
        let [start, end] = recipe.silhouette.coverage_bounds();
        let center = |i| (f64::from(i) + 0.5) / f64::from(size);
        let mut dye_texels = 0;
        for y in 0..size {
            // Same row convention as the production baker and glTF TEXCOORD_0:
            // PNG top-down design V equals 1 minus original garment mesh V.
            let garment_v = 1.0 - (y as f32 + 0.5) / size as f32;
            if !(start..=end).contains(&garment_v) {
                continue;
            }
            for x in 0..size {
                let point = SamplePoint { piece_id: piece, side: scope, design_uv: [center(x), center(y)] };
                let requests = doc.mask_requests(&point).map_err(DyeError::Sampling)?;
                if requests.is_empty() {
                    continue;
                }
                let values = requests.into_iter().map(|request| {
                    let asset = request.asset.as_ref().ok_or("validated dye request has no PNG asset")?;
                    let coverage = f64::from(masks.sample(asset, request.source_uv)?);
                    Ok(MaskValue { request, coverage })
                }).collect::<Result<Vec<_>, String>>().map_err(DyeError::Sampling)?;
                let sample = doc.evaluate(&point, &values).map_err(DyeError::Sampling)?;
                let [r, g, b] = sample.dye_premul_linear_rgb;
                let a = sample.dye_coverage;
                pixels[(y * size + x) as usize] = [r, g, b, a];
                dye_texels += usize::from(a > 0.0);
            }
        }
        let raster = DyeRaster::new(size, pixels).map_err(DyeError::Sampling)?;
        Ok(Self { raster, document, masks, scope, size, dye_texels })
    }

    pub fn manifest(&self) -> Value {
        let assets: Vec<_> = self.masks.files().map(|(path, bytes)| {
            json!({"file": path, "sha256": sha(bytes)})
        }).collect();
        json!({
            "version": 1,
            "document": DOCUMENT,
            "document_sha256": sha(&self.document),
            "resources": assets,
            "selected_side": self.scope,
            "material_channel": "base_color_rgb_only",
            "color_space": "premultiplied_linear_rec709_composition_then_srgb_png",
            "design_coordinate": "production_texcoord_0_top_down_texel_centers",
            "mask_sampler": self.masks.version(),
            "macro_grid": [self.size, self.size],
            "nonzero_dye_texels_in_cut_rows": self.dye_texels,
        })
    }

    pub fn files(&self) -> impl Iterator<Item = (String, &[u8])> {
        std::iter::once((DOCUMENT.to_string(), self.document.as_slice())).chain(self.masks.files())
    }
}

fn read_document(path: &Path) -> Result<Vec<u8>, DyeError> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    let metadata = fs::symlink_metadata(path).map_err(|e| DyeError::Document(e.to_string()))?;
    if !metadata.is_file() {
        return Err(DyeError::Document("expected a regular layer file".into()));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|e| DyeError::Document(e.to_string()))?;
    if bytes.len() as u64 > LIMIT {
        return Err(DyeError::Document("layer input exceeds 2 MiB".into()));
    }
    Ok(bytes)
}
