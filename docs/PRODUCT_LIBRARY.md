# Local Product V1 library (#186)

Use `reachin_core::product_library::ProductLibrary` to store small, self-contained
projects in one JSON file. This opt-in Rust API leaves the Recipe, Product V1,
pattern cache and generated export package formats unchanged.

## Save and reopen

Starting with an existing checked Product V1 document, the following function
writes a single-project library. Choose a fresh destination since `fs::write`
overwrites existing files. File publication and crash recovery belong to the caller.

```rust
use reachin_core::{
    product::ProductDocument,
    product_library::{ProductLibrary, Provenance},
};
use std::{fs, path::Path};

fn save(doc: ProductDocument, origin: Provenance, path: &Path) -> Result<(), String> {
    let key = doc.instance.key.clone();
    let mut library = ProductLibrary::default();
    library.insert(doc, origin)?;
    fs::write(path, library.freeze(&key)?).map_err(|e| e.to_string())
}

fn reopen(path: &Path) -> Result<ProductDocument, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let library = ProductLibrary::from_json(&text)?;
    let (key, _) = library.instances().next().ok_or("empty library")?;
    library.resolve(key)
}
```

For a catalog, save `to_json()` and select an exact key from `instances()`.
Use `ProductDocument::migrate_json(namespace, recipe_json)` for legacy import.
Write the resolved document with `to_json_pretty()` for
`reachin-cli export-product --document product.json --out output`.
The CLI accepts Product V1. Passing the library envelope directly is unsupported.

## Identity, copies and replacement

* Library version 1 pins Product version 1. Assets are sorted by exact ID then
  positive revision. Names may repeat. IDs never change kind. Reusing a key
  requires identical serialized data, including scene, export and provenance
  for an instance. Revision order has no lookup semantics.
* Each instance references body, pose, wear state and product. Each product
  references material, knit, craft and rest pattern. Those seven leaves have
  no outgoing library references. Typed traversal rejects back edges, missing
  revisions and wrong kinds. Loading also rejects duplicate keys, orphan assets,
  unknown fields and unsupported versions. Use the writer's field shape.
* Insert a second checked document to add a different cut with shared material.
  Change keys for changed assets and every parent up to the instance. For a
  new yarn revision, update both material key and product reference. Insert
  this new project before referencing its material elsewhere. Standalone
  unreferenced materials cannot be imported.
* `copy_variant(&old_instance, new_product, new_instance, None, origin)`
  shares leaves. Supply `Some(&material_key)` to replace the entire material
  on the copy. Legacy industrial material includes relaxed measurements.
  Check them before reuse. Incompatible combinations fail before insertion.
* `freeze` emits exactly nine assets. Later library updates cannot rewrite the
  returned bytes. The package carries no signature or tamper protection.
  Use compiler dependency fingerprints for diagnostics only.

## Boundaries and evidence

Declare a nonblank source and license covering the whole imported closure,
including reused resources on copies. These are caller statements. Use
`unknown` when necessary and clear rights before redistribution. There is no
per-asset rights reconciliation. Typed fabric retains strand and density sources,
count systems (including NeCotton and dtex), kg/m³ and mm. Legacy industrial
units and nominal cotton tex remain as authored. No unit inference is performed.

External body bindings are refused. Check `compile_product` for unsupported
fields and host diagnostics before export. Nominal and typed cotton can reopen
without a solver route. No cross-machine or host validation, bundled body
redistribution, pattern masks, wardrobe, calibration, or independent yarn
catalog is included.

Run from the repository root with cached dependencies.

```sh
cargo test --locked --offline -p reachin-core --test product_library
cargo test --locked --offline -p reachin-cli --test product_library
```

The CLI test drops the original library, reads the snapshot from disk, exports
the resolved black fixture and compares the emitted Recipe to the input.
