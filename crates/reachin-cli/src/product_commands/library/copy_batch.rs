//! Versioned offline requests to copy one product into several pinned variants.
use std::{collections::BTreeSet, fs, io::Read, path::Path};

use reachin_core::{
    product::AssetRef,
    product_library::{ProductLibrary, Provenance},
};
use serde::Deserialize;

use super::key;

const PLAN_BYTE_LIMIT: usize = 256 * 1024;
const PLAN_ROW_LIMIT: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u32,
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    product: String,
    instance: String,
    material: Option<String>,
    source: String,
    license: String,
}

/// The caller owns a throwaway in-memory catalog and publishes only on success.
pub(super) fn apply(
    library: &mut ProductLibrary,
    from: &AssetRef,
    path: &Path,
) -> Result<(), String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take((PLAN_BYTE_LIMIT + 1) as u64).read_to_end(&mut bytes))
        .map_err(|e| format!("read copy plan: {e}"))?;
    if bytes.len() > PLAN_BYTE_LIMIT {
        return Err("copy plan exceeds 256 KiB".into());
    }
    let plan: Plan =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid copy plan: {e}"))?;
    if plan.version != 1 {
        return Err("unsupported copy plan version".into());
    }
    if !(1..=PLAN_ROW_LIMIT).contains(&plan.variants.len()) {
        return Err("copy plan requires 1 to 64 variants".into());
    }

    let mut used_ids = BTreeSet::new();
    for (index, variant) in plan.variants.into_iter().enumerate() {
        let result = (|| {
            let product = key(&variant.product)?;
            let instance = key(&variant.instance)?;
            if !used_ids.insert(product.id.clone()) || !used_ids.insert(instance.id.clone()) {
                return Err("duplicate destination asset ID within plan".into());
            }
            let material = variant.material.as_deref().map(key).transpose()?;
            library.copy_variant(
                from,
                product,
                instance,
                material.as_ref(),
                Provenance {
                    source: variant.source,
                    license: variant.license,
                },
            )
        })();
        result.map_err(|e| format!("copy plan variant {}: {e}", index + 1))?;
    }
    Ok(())
}
