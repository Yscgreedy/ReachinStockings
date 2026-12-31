//! Local, append-only Product V1 library. See docs/PRODUCT_LIBRARY.md.
use crate::{
    ExportProfile, Recipe,
    product_compiler::{Compilation, DependencyFingerprints, compile_product},
    product::{
        Asset, AssetRef, Body, Craft, Knit, Material, PRODUCT_VERSION, Pose, ProductDef,
        ProductDocument, RestPattern, Scene, UniqueJson, WearInstance, WearState,
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Caller declarations for this import, including its embedded resources.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub source: String,
    pub license: String,
}

/// Shared checked conversion used by the CLI and native Studio. Hashes identify
/// exact bytes; they are not signatures or permission evidence.
pub const FROZEN_SNAPSHOT_LIMIT: usize = 1024 * 1024;

pub struct FrozenRecipeSnapshot {
    pub recipe: Recipe,
    pub recipe_json: String,
    pub snapshot_sha256: String,
    pub recipe_sha256: String,
    pub instance: AssetRef,
    pub product: AssetRef,
    pub material: AssetRef,
    pub provenance: Provenance,
    pub dependencies: DependencyFingerprints,
}

pub fn snapshot_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl FrozenRecipeSnapshot {
    pub fn checked(text: &str) -> Result<Self, String> {
        if text.len() > FROZEN_SNAPSHOT_LIMIT {
            return Err("snapshot exceeds 1 MiB".into());
        }
        let library = ProductLibrary::from_json(text)?;
        let mut roots = library.instances();
        let (instance, provenance) = roots.next().ok_or("empty snapshot")?;
        if roots.next().is_some() || library.freeze(instance)? != text {
            return Err("expected one canonical product-library freeze output".into());
        }
        let doc = library.resolve(instance)?;
        let Compilation::Legacy { report, recipe } = compile_product(&doc)? else {
            return Err("snapshot has no supported legacy recipe".into());
        };
        let mut checked = (*recipe).clone();
        checked.sanitize();
        if checked != *recipe {
            return Err("snapshot recipe would need normalization".into());
        }
        let recipe_json = doc.to_recipe_json()?;
        if Recipe::from_json(&recipe_json).map_err(|e| e.to_string())? != *recipe {
            return Err("snapshot legacy recipe mismatch".into());
        }
        Ok(Self {
            recipe: *recipe,
            snapshot_sha256: snapshot_sha256(text.as_bytes()),
            recipe_sha256: snapshot_sha256(recipe_json.as_bytes()),
            recipe_json,
            instance: instance.clone(),
            product: doc.product.key,
            material: doc.material.key,
            provenance: provenance.clone(),
            dependencies: report.dependencies,
        })
    }

    /// Keep the original snapshot-recipe CLI receipt contract.
    pub fn receipt(&self) -> serde_json::Value {
        serde_json::json!({
            "version": 1,
            "snapshot_sha256": self.snapshot_sha256,
            "recipe_sha256": self.recipe_sha256,
            "instance": self.instance,
            "product": self.product,
            "material": self.material,
            "provenance": self.provenance,
            "dependencies": self.dependencies,
            "recipe_json": self.recipe_json,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    instance: WearInstance,
    scene: Scene,
    export: ExportProfile,
    provenance: Provenance,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Resource {
    Root(Box<Root>),
    Product(ProductDef),
    Material(Box<Material>),
    Knit(Box<Knit>),
    Craft(Craft),
    RestPattern(RestPattern),
    Body(Body),
    Pose(Pose),
    WearState(WearState),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    library_version: u32,
    product_version: u32,
    assets: Vec<Asset<Resource>>,
}

/// An instance key pins the entire project, including scene and export settings.
/// IDs are global across kinds. No operation resolves "latest".
#[derive(Default, Debug, PartialEq)]
pub struct ProductLibrary {
    assets: BTreeMap<AssetRef, Resource>,
}

impl ProductLibrary {
    /// Insert one complete project atomically. Identical shared assets are interned.
    pub fn insert(&mut self, doc: ProductDocument, provenance: Provenance) -> Result<(), String> {
        doc.to_json_pretty()?;
        if provenance.source.trim().is_empty() || provenance.license.trim().is_empty() {
            return Err("source and license declarations required".into());
        }
        let body = &doc.body.data;
        if body.mesh_path.is_some() || body.mesh_required || body.input.is_some() {
            return Err("external body bindings are not portable".into());
        }
        let pending = [
            (
                doc.instance.key,
                Resource::Root(Box::new(Root {
                    instance: doc.instance.data,
                    scene: doc.scene,
                    export: doc.export,
                    provenance,
                })),
            ),
            (doc.product.key, Resource::Product(doc.product.data)),
            (
                doc.material.key,
                Resource::Material(Box::new(doc.material.data)),
            ),
            (doc.knit.key, Resource::Knit(Box::new(doc.knit.data))),
            (doc.craft.key, Resource::Craft(doc.craft.data)),
            (
                doc.rest_pattern.key,
                Resource::RestPattern(doc.rest_pattern.data),
            ),
            (doc.body.key, Resource::Body(doc.body.data)),
            (doc.pose.key, Resource::Pose(doc.pose.data)),
            (doc.wear_state.key, Resource::WearState(doc.wear_state.data)),
        ];
        for (key, value) in &pending {
            let first = AssetRef {
                id: key.id.clone(),
                revision: 0,
            };
            if let Some((other, existing)) = self.assets.range(first..).next()
                && other.id == key.id
                && std::mem::discriminant(existing) != std::mem::discriminant(value)
            {
                return Err(format!("resource kind changed for {}", key.id));
            }
            if let Some(old) = self.assets.get(key)
                && serde_json::to_vec(old).map_err(|e| e.to_string())?
                    != serde_json::to_vec(value).map_err(|e| e.to_string())?
            {
                return Err(format!("immutable revision conflict: {key:?}"));
            }
        }
        self.assets.extend(pending);
        Ok(())
    }

    fn get(&self, key: &AssetRef) -> Result<&Resource, String> {
        self.assets
            .get(key)
            .ok_or_else(|| format!("missing exact revision {key:?}"))
    }

    fn root(&self, key: &AssetRef) -> Result<&Root, String> {
        match self.get(key)? {
            Resource::Root(root) => Ok(root),
            _ => Err(format!("expected instance {key:?}")),
        }
    }

    pub fn instances(&self) -> impl Iterator<Item = (&AssetRef, &Provenance)> {
        self.assets.iter().filter_map(|(key, value)| match value {
            Resource::Root(root) => Some((key, &root.provenance)),
            _ => None,
        })
    }

    /// Fixed depth: root -> product -> leaves. Back edges fail the kind check.
    pub fn resolve(&self, key: &AssetRef) -> Result<ProductDocument, String> {
        let root = self.root(key)?;
        let instance = &root.instance;
        macro_rules! asset {
            ($key:expr, $kind:ident) => {{
                let key = &$key;
                let Resource::$kind(data) = self.get(key)? else {
                    return Err(format!(
                        "expected {} at {key:?} (wrong kind or cycle)",
                        stringify!($kind)
                    ));
                };
                Asset {
                    key: key.clone(),
                    data: data.clone(),
                }
            }};
        }
        let product = asset!(instance.product, Product);
        let refs = &product.data;
        let material = asset!(refs.material, Material);
        let knit = asset!(refs.knit, Knit);
        let doc = ProductDocument {
            version: PRODUCT_VERSION,
            instance: Asset {
                key: key.clone(),
                data: instance.clone(),
            },
            material: Asset {
                key: material.key,
                data: *material.data,
            },
            knit: Asset {
                key: knit.key,
                data: *knit.data,
            },
            craft: asset!(refs.craft, Craft),
            rest_pattern: asset!(refs.rest_pattern, RestPattern),
            body: asset!(instance.body, Body),
            pose: asset!(instance.pose, Pose),
            wear_state: asset!(instance.wear_state, WearState),
            product,
            scene: root.scene.clone(),
            export: root.export.clone(),
        };
        doc.validate()?;
        Ok(doc)
    }

    /// Copy a project, optionally replacing the complete material with an exact
    /// library reference. Both destination keys must be unused.
    pub fn copy_variant(
        &mut self,
        from: &AssetRef,
        product: AssetRef,
        instance: AssetRef,
        replacement: Option<&AssetRef>,
        provenance: Provenance,
    ) -> Result<(), String> {
        if self.assets.contains_key(&product) || self.assets.contains_key(&instance) {
            return Err("copy requires fresh product and instance keys".into());
        }
        let mut doc = self.resolve(from)?;
        doc.product.key = product.clone();
        doc.instance.key = instance;
        doc.instance.data.product = product;
        if let Some(key) = replacement {
            let Resource::Material(material) = self.get(key)? else {
                return Err(format!("expected material {key:?}"));
            };
            doc.material = Asset {
                key: key.clone(),
                data: *material.clone(),
            };
            doc.product.data.material = key.clone();
        }
        self.insert(doc, provenance)
    }

    /// A standalone library containing only this root and its transitive closure.
    pub fn freeze(&self, key: &AssetRef) -> Result<String, String> {
        let mut snapshot = Self::default();
        snapshot.insert(self.resolve(key)?, self.root(key)?.provenance.clone())?;
        snapshot.to_json()
    }

    pub fn to_json(&self) -> Result<String, String> {
        let package = Package {
            library_version: 1,
            product_version: PRODUCT_VERSION,
            assets: self
                .assets
                .iter()
                .map(|(key, data)| Asset {
                    key: key.clone(),
                    data: data.clone(),
                })
                .collect(),
        };
        serde_json::to_string_pretty(&package).map_err(|e| e.to_string())
    }

    /// Rebuild from checked closures. Reject orphaned resources and fields that
    /// permissive nested legacy types would otherwise silently discard.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let UniqueJson(source) = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let package = Package::deserialize(&source).map_err(|e| e.to_string())?;
        if package.library_version != 1 || package.product_version != PRODUCT_VERSION {
            return Err("unsupported library or product version".into());
        }
        let encoded = serde_json::to_vec(&package).map_err(|e| e.to_string())?;
        if serde_json::from_slice::<serde_json::Value>(&encoded).map_err(|e| e.to_string())?
            != source
        {
            return Err("unknown or lossy library fields".into());
        }
        let mut raw = Self::default();
        for asset in package.assets {
            if raw.assets.insert(asset.key, asset.data).is_some() {
                return Err("duplicate library key".into());
            }
        }
        let mut checked = Self::default();
        for (key, provenance) in raw.instances() {
            checked.insert(raw.resolve(key)?, provenance.clone())?;
        }
        if checked.assets.len() != raw.assets.len() {
            return Err("unreachable library asset".into());
        }
        Ok(checked)
    }
}
