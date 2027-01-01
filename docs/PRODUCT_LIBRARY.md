# Local Product V1 library (#186)

Use `reachin_core::product_library::ProductLibrary` to store small, self-contained
projects in one JSON file. This opt-in CLI and Rust API leaves the Recipe, Product V1,
pattern cache and generated export package formats unchanged.

## CLI walkthrough

### Reuse a frozen project in another catalog

`reachin-cli product-library import-frozen --library catalog.json --snapshot donor.json --out joined.json`
imports one canonical, legacy-compatible freeze (1 MiB maximum) into a fresh
catalog, preserving its full Product V1 closure and declared source and license.
The command verifies byte-identical re-freezing. Conflicting identities fail.
Use `index` on the joined file, then `copy --material` to reuse that exact
material on a different cut. The recipient keeps its body, rest pattern and
knit (including textile denier). Declare rights for the new combination.
Neither input is modified. No measurement or redistribution rights are implied.

### Build a catalog

Run from the repository root with `reachin-cli` on PATH and fresh output names.
This example imports the existing black fixture. Its second revision is a
synthetic edit in denier for testing. No measurement or license is implied.

```sh
reachin-cli migrate-product --recipe validation/asset-v1/black.rsk.json --namespace base > base.json
reachin-cli product-library add --document base.json --source fixture --license unknown --out one.json
reachin-cli product-library freeze --library one.json --instance base/instance@1 --out original.json

# Prepare a second Product V1 document, updating both ends of each changed link.
python3 - <<'PYTHON'
import json
with open("base.json", encoding="utf-8") as f:
    doc = json.load(f)
for role in ("instance", "product", "material"):
    doc[role]["key"]["revision"] = 2
doc["instance"]["data"]["product"]["revision"] = 2
doc["product"]["data"]["material"]["revision"] = 2
doc["material"]["data"]["legacy"]["industrial"]["components"][1]["linear_density"] = 16.0
with open("revision.json", "x", encoding="utf-8") as f:
    json.dump(doc, f)
PYTHON

reachin-cli product-library add --library one.json --document revision.json --source "synthetic edit" --license unknown --out two.json
reachin-cli product-library index --library two.json
reachin-cli product-library copy --library two.json --from base/instance@1 --product trial/product@1 --instance trial/instance@1 --material base/material@2 --source "synthetic edit" --license unknown --out three.json
reachin-cli product-library freeze --library three.json --instance trial/instance@1 --out trial.json
reachin-cli product-library resolve --library trial.json --instance trial/instance@1 --out resolved.json
reachin-cli export-product --document resolved.json --out trial-export
```

`index` writes a versioned JSON report to stdout. Join `projects[].material` to
`materials[].material` to see the original typed units and construction. Copy
the exact selector from the report. The last `@` separates the ID from a
positive decimal revision. Project rows include the instance, product,
provenance, CLI capability and compiler diagnostics. A valid unsupported
product can be archived. It cannot be exported via an implicit fallback.

Omit `--material` to copy with the original material. Both destination keys
must be fresh. Use `resolve` on `original.json` with `base/instance@1` to recover
the original product independently. The index is a report, not a library file.

All `product-library --out` operations validate first, write a new sibling and
link it to a fresh output path. Use a local filesystem supporting hard links.
An existing destination is never replaced. Directory durability after power
loss is outside this guarantee. The shell redirection for `migrate-product`
above requires a fresh filename to avoid shell truncation.

### Copy several material variants at once

To compare pinned yarn or material revisions on one cut, save this copy plan
as `plan.json` after the catalog walkthrough:

```json
{
  "version": 1,
  "variants": [
    {
      "product": "trial/original-product@1",
      "instance": "trial/original-instance@1",
      "source": "black fixture control",
      "license": "unknown"
    },
    {
      "product": "trial/edited-product@1",
      "instance": "trial/edited-instance@1",
      "material": "base/material@2",
      "source": "synthetic edit",
      "license": "unknown"
    }
  ]
}
```

```sh
reachin-cli product-library copy-batch --library two.json --from base/instance@1 --plan plan.json --out variants.json
reachin-cli product-library index --library variants.json
```

A version 1 plan contains 1–64 rows and at most 256 KiB of UTF-8 JSON; extra or
duplicate fields are rejected. Every row copies the same input instance, keeps
its body, rest pattern, and knit, and selects an already-present exact
material revision. Omit `material` (or set it to `null`) to keep the original.
Both destination keys must be unused and IDs must not repeat within the
plan, even at different revisions. Declare nonblank source and license for
each complete variant. With any invalid row, nothing is published. The
input catalog, copy plan, and any existing output stay unchanged. Each
result can be independently frozen or resolved as before; this is not a
batch render or an inferred material migration.

## Rust API for save and reopen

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
cargo test --locked --offline -p reachin-core --test all product_library::
cargo test --locked --offline -p reachin-cli --test all -- product_library:: product_library_commands::
```

The CLI test drops the original library, reads the snapshot from disk, exports
the resolved black fixture and compares the emitted Recipe to the input.

## Studio: editable recipe copy from a frozen snapshot

In the default native Rust Studio's Export tab, choose **导入冻结产品为编辑副本…**
and select a canonical single-project file produced by `product-library freeze`.
The existing CLI `snapshot-recipe` and Studio use the same checked conversion:
1 MiB maximum, exact singleton canonical bytes, resolved pinned revisions, supported
legacy compilation only and no normalization of the accepted Recipe. The status
reports instance/material revisions, the input SHA-256 and declared provenance
(source/license). These are not signatures or independent proof of rights.

Studio loads the resolved legacy Recipe into its normal viewport/controller.
This is an editable **copy**, not a live library link: editing does not update
a frozen project, and saving a Recipe does not preserve all Product V1 metadata
or write a new product-library revision. Neither the TSX developer shell nor UE
is claimed to provide this import control.

While the frozen-derived copy is active, save only to a **new** .rsk.json path.
Reopen that file with the normal Recipe opener to resume ordinary overwrite
behavior. Within the same Studio process, previously imported source canonical
paths and unchanged byte-identical aliases are still refused by the Recipe save
entrypoints. Ordinary Recipe sessions that have never imported a frozen snapshot
keep the existing save behavior. This protection is not persisted across restart
and is not a guarantee against concurrent/adversarial filesystem substitution.

The controller regression imports two locally generated black-fixture revisions
with distinct material density and optical denier, checks the same receipt as the
CLI conversion and unchanged viewport Recipe, rejects invalid/noncanonical,
multiple-root, unsupported and oversized sources without replacing the working
design, edits and saves a fresh Recipe, and reopens it. Both source snapshots
remain unchanged, including refusal of their hard-link alias. Actual native
dialog interaction, cross-machine rights and physical material calibration are
outside that regression.
