//! Production dye on the selected garment GLB's BaseColor UV grid.
use std::{fmt, fs, io::Read, path::Path};

use reachin_core::{
    Recipe,
    leg_override::LegSide,
    pattern_layer::{
        MaskValue, PatternLayers, PatternSource, Region, SamplePoint, preview::AssetSampler,
    },
    wardrobe::Scope,
};
use reachin_textile::baker::DyeRaster;
use serde_json::{Value, json};

use crate::{pattern_png::PngMasks, regional_fit::sha};

const DOCUMENT: &str = "dye_layers.json";
const MAX_LAYERS: usize = 8;
const MAX_GRID: u32 = 1024;
const MAX_AREA_GRID: u32 = 2048;
const MAX_AREA_WORK: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(crate) enum Filter {
    Center,
    Area,
}

#[derive(Debug)]
pub(crate) enum DyeError {
    Document(String),
    Binding,
    Scope,
    UnsupportedLayer(String),
    Budget,
    AreaPlacement(String),
    AreaBudget,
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
            Self::AreaPlacement(id) => write!(f, "dye_layers_area_placement: applicable layer {id:?} must have full region, unit scale, zero offset and zero rotation"),
            Self::AreaBudget => write!(f, "dye_layers_area_budget: common grid at most {MAX_AREA_GRID} cells per axis and {MAX_AREA_WORK} cell-layer work units"),
            Self::Resources(e) => write!(f, "dye_layers_resources: {e}"),
            Self::Sampling(e) => write!(f, "dye_layers_sampling: {e}"),
        }
    }
}

/// Common refinement of the production grid and every applicable source axis.
/// With identity placement and optional reflection at 1/2, nearest PNG picks
/// are constant in every open cell, including with Repeat. All breakpoints
/// are integer grid lines, so a single interior sample per cell suffices.
struct AreaGrid {
    cells: [u32; 2],
    per_texel: [u32; 2],
}

impl AreaGrid {
    fn new(
        size: u32,
        doc: &PatternLayers,
        masks: &PngMasks,
        scope: Scope,
    ) -> Result<Self, DyeError> {
        let mut cells = [size; 2];
        for layer in doc
            .layers()
            .iter()
            .filter(|layer| layer.enabled && (layer.scope == scope || layer.scope == Scope::Both))
        {
            let t = layer.transform;
            if !matches!(layer.region, Region::Full {})
                || t.scale != [1.0; 2]
                || t.offset != [0.0; 2]
                || t.rotation_deg != 0.0
            {
                return Err(DyeError::AreaPlacement(layer.id.clone()));
            }
            let PatternSource::Asset { key } = &layer.source else {
                return Err(DyeError::UnsupportedLayer(layer.id.clone()));
            };
            let asset = doc.assets().iter().find(|asset| asset.key == *key)
                .ok_or_else(|| DyeError::Resources("missing validated PNG asset".into()))?;
            for (axis, source) in cells.iter_mut().zip(masks.dimensions(asset).map_err(DyeError::Resources)?) {
                *axis = common_axis(*axis, source).ok_or(DyeError::AreaBudget)?;
            }
        }
        // Both mask_requests and evaluate scan the declared stack, including
        // disabled/other-side layers. Charge the full depth, not only hits.
        if u64::from(cells[0]) * u64::from(cells[1]) * doc.layers().len().max(1) as u64 > MAX_AREA_WORK {
            return Err(DyeError::AreaBudget);
        }
        Ok(Self { cells, per_texel: cells.map(|axis| axis / size) })
    }

    fn sample(
        &self,
        x: u32,
        y: u32,
        mut dye: impl FnMut([f64; 2]) -> Result<[f64; 4], DyeError>,
    ) -> Result<[f64; 4], DyeError> {
        let [nx, ny] = self.per_texel;
        let mut sum = [0.0; 4];
        for cy in y * ny..(y + 1) * ny {
            for cx in x * nx..(x + 1) * nx {
                let uv = [center(cx, self.cells[0]), center(cy, self.cells[1])];
                for (total, channel) in sum.iter_mut().zip(dye(uv)?) {
                    *total += channel;
                }
            }
        }
        Ok(sum.map(|v| v / f64::from(nx * ny)))
    }
}

fn common_axis(a: u32, b: u32) -> Option<u32> {
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    let common = (a / x).checked_mul(b)?;
    (common <= MAX_AREA_GRID).then_some(common)
}

fn center(i: u32, n: u32) -> f64 {
    (f64::from(i) + 0.5) / f64::from(n)
}

fn composite(
    doc: &PatternLayers,
    masks: &PngMasks,
    point: &SamplePoint<'_>,
) -> Result<[f64; 4], DyeError> {
    let requests = doc.mask_requests(point).map_err(DyeError::Sampling)?;
    if requests.is_empty() {
        return Ok([0.0; 4]);
    }
    let values = requests.into_iter().map(|request| {
        let asset = request.asset.as_ref().ok_or("validated dye request has no PNG asset")?;
        let coverage = f64::from(masks.sample(asset, request.source_uv)?);
        Ok(MaskValue { request, coverage })
    }).collect::<Result<Vec<_>, String>>().map_err(DyeError::Sampling)?;
    let sample = doc.evaluate(point, &values).map_err(DyeError::Sampling)?;
    let [r, g, b] = sample.dye_premul_linear_rgb;
    Ok([r, g, b, sample.dye_coverage])
}

pub(crate) struct Delivery {
    pub raster: DyeRaster,
    document: Vec<u8>,
    masks: PngMasks,
    scope: Scope,
    size: u32,
    dye_texels: usize,
    area: Option<AreaGrid>,
}

impl Delivery {
    pub fn compile(
        path: &Path,
        piece: &str,
        piece_scope: Scope,
        side: LegSide,
        recipe: &Recipe,
        filter: Filter,
    ) -> Result<Self, DyeError> {
        Self::compile_bound(path, piece, piece_scope, side, recipe, filter, None)
    }

    pub fn compile_bound(
        path: &Path,
        piece: &str,
        piece_scope: Scope,
        side: LegSide,
        recipe: &Recipe,
        filter: Filter,
        expected_document_sha256: Option<&str>,
    ) -> Result<Self, DyeError> {
        let document = read_document(path)?;
        if expected_document_sha256.is_some_and(|expected| sha(&document) != expected) {
            return Err(DyeError::Document("retained dye document SHA-256 mismatch".into()));
        }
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
        let area = match filter {
            Filter::Center => None,
            Filter::Area => Some(AreaGrid::new(size, &doc, &masks, scope)?),
        };
        let mut pixels = vec![[0.0; 4]; (size * size) as usize];
        let [start, end] = recipe.silhouette.coverage_bounds();
        let mut dye_texels = 0;
        let dye_at = |design_uv| composite(&doc, &masks, &SamplePoint { piece_id: piece, side: scope, design_uv });
        for y in 0..size {
            // PNG design V is 1 - garment mesh V. Keep the existing cut-row
            // eligibility; this opt-in filters dye, not the garment edge.
            let garment_v = 1.0 - (y as f32 + 0.5) / size as f32;
            if !(start..=end).contains(&garment_v) {
                continue;
            }
            for x in 0..size {
                let rgba = if let Some(grid) = &area {
                    grid.sample(x, y, dye_at)?
                } else {
                    dye_at([center(x, size), center(y, size)])?
                };
                pixels[(y * size + x) as usize] = rgba;
                dye_texels += usize::from(rgba[3] > 0.0);
            }
        }
        let raster = DyeRaster::new(size, pixels).map_err(DyeError::Sampling)?;
        Ok(Self { raster, document, masks, scope, size, dye_texels, area })
    }

    pub fn manifest(&self) -> Value {
        let assets: Vec<_> = self.masks.files().map(|(path, bytes)| {
            json!({"file": path, "sha256": sha(bytes)})
        }).collect();
        let mut manifest = json!({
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
        });
        if let Some(area) = &self.area {
            manifest["design_coordinate"] = json!("production_texcoord_0_top_down_texel_footprints");
            manifest["dye_filter"] = json!({
                "version": 1,
                "mode": "area",
                "common_cell_grid": area.cells,
                "cells_per_texel": area.per_texel,
                "replay_cli_args": ["--dye-filter", "area"],
            });
        }
        manifest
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_integer_grid_integrates_different_source_axes() {
        assert_eq!(common_axis(256, 512), Some(512));
        assert_eq!(common_axis(512, 384), Some(1536));
        assert_eq!(common_axis(256, 257), None);
        let grid = AreaGrid { cells: [6, 4], per_texel: [3, 2] };
        // The middle second of three x bins and one of two y bins intersect
        // the lower-left production texel in one cell out of six.
        let rgba = grid.sample(0, 0, |[u, v]| {
            let a = f64::from((1.0 / 3.0..2.0 / 3.0).contains(&u) && v >= 0.25);
            Ok([a, 0.0, 0.0, a])
        }).unwrap();
        assert_eq!(rgba, [1.0 / 6.0, 0.0, 0.0, 1.0 / 6.0]);
    }
}
