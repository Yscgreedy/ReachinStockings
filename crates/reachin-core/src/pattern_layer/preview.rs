//! Bounded design swatches. The grid, side and pure evaluator
//! are fixed for the lifetime of a cache. No entries cross process boundaries.
use super::{
    MaskDependency, PatternLayer, PatternLayers, PatternSample, PatternSource, PatternType, Scope,
};
use std::collections::BTreeMap;

pub const SIZE: usize = 64;
const PIXELS: usize = SIZE * SIZE;

/// Callers verify the complete document's resources before each update.
/// Sampling must be pure for a given version, asset identity and coordinate.
pub trait AssetSampler {
    fn version(&self) -> &'static str;
    fn sample(&self, asset: &super::MaskAsset, uv: [f64; 2]) -> Result<f32, String>;
}

struct Raster {
    version: Option<&'static str>,
    key: MaskDependency,
    values: Vec<f32>,
}

pub struct Preview {
    side: Scope,
    sample: fn(PatternType, [f64; 2]) -> f32,
    masks: BTreeMap<String, Raster>,
    ordered: Vec<PatternLayer>,
    pixels: Vec<PatternSample>,
}

#[derive(Default, serde::Serialize)]
pub struct Work {
    pub rebuilt: Vec<String>,
    pub reused: Vec<String>,
    pub sampler_calls: usize,
    pub recomposed: bool,
}

impl Preview {
    /// The sampler must be deterministic and return coverage in [0,1].
    pub fn new(side: Scope, sample: fn(PatternType, [f64; 2]) -> f32) -> Result<Self, String> {
        if side == Scope::Both {
            return Err("preview requires a concrete side".into());
        }
        Ok(Self {
            side,
            sample,
            masks: BTreeMap::new(),
            ordered: vec![],
            pixels: vec![],
        })
    }

    pub fn pixels(&self) -> &[PatternSample] {
        &self.pixels
    }

    pub fn update(&mut self, doc: &PatternLayers) -> Result<Work, String> {
        self.update_with_assets(doc, None)
    }

    pub fn update_with_assets(
        &mut self,
        doc: &PatternLayers,
        assets: Option<&dyn AssetSampler>,
    ) -> Result<Work, String> {
        let mut work = Work::default();
        let mut pending = BTreeMap::new();
        let mut active = Vec::new();
        for key in doc.dependencies().sampling {
            if !key.requests_enabled || !super::scope_within(key.layer_scope, self.side) {
                continue;
            }
            let version = match key.source {
                PatternSource::Builtin { .. } => None,
                PatternSource::Asset { .. } => Some(
                    assets
                        .ok_or_else(|| {
                            format!(
                                "layer {:?}: external mask unavailable in builtin preview",
                                key.layer_id
                            )
                        })?
                        .version(),
                ),
            };
            active.push(key.layer_id.clone());
            if self
                .masks
                .get(&key.layer_id)
                .is_some_and(|r| r.version == version && r.key == key)
            {
                work.reused.push(key.layer_id);
                continue;
            }
            let mut values = vec![0.0; PIXELS];
            for (i, value) in values.iter_mut().enumerate() {
                let uv = [i % SIZE, i / SIZE].map(|n| (n as f64 + 0.5) / SIZE as f64);
                if !key.region.contains(uv) {
                    continue;
                }
                if let Some(source) = key.transform.source_uv(uv) {
                    work.sampler_calls += 1;
                    *value = match (&key.source, &key.asset, assets) {
                        (PatternSource::Builtin { pattern }, _, _) => {
                            (self.sample)(*pattern, source)
                        }
                        (PatternSource::Asset { .. }, Some(asset), Some(sampler)) => {
                            sampler.sample(asset, source)?
                        }
                        _ => return Err("unresolved preview asset".into()),
                    };
                    if !(0.0..=1.0).contains(value) {
                        return Err(format!("layer {:?}: invalid mask coverage", key.layer_id));
                    }
                }
            }
            work.rebuilt.push(key.layer_id.clone());
            pending.insert(
                key.layer_id.clone(),
                Raster {
                    version,
                    key,
                    values,
                },
            );
        }
        // Commit only after all missing masks validated. The active IDs come
        // from dependencies() in sorted order, never the composition order.
        self.masks.retain(|id, _| active.binary_search(id).is_ok());
        self.masks.append(&mut pending);
        let ordered: Vec<_> = doc
            .layers()
            .iter()
            .filter(|layer| self.masks.contains_key(&layer.id))
            .cloned()
            .collect();
        if self.pixels.is_empty() || !work.rebuilt.is_empty() || self.ordered != ordered {
            work.recomposed = true;
            self.pixels = vec![PatternSample::default(); PIXELS];
            for layer in &ordered {
                for (pixel, &mask) in self.pixels.iter_mut().zip(&self.masks[&layer.id].values) {
                    pixel.apply(layer, mask.into());
                }
            }
            self.ordered = ordered;
        }
        Ok(work)
    }
}
