# `reachin-cli` Command Reference

The [top-level `main` dispatch](../crates/reachin-cli/src/main.rs) is canonical. This index tracks its 23 commands by command/handler, not by line number. Run with `cargo run --locked -p reachin-cli -- <command> ...`. With no command or an unknown command, the usage is printed and the process exits unsuccessfully; `product-library --help` has its own successful help entry.

| Command | Handler | Role |
| --- | --- | --- |
| `export` | inline | Export a single preset, recipe, or industrial spec package |
| `export-all` | inline | Export all built-in presets |
| `list-presets` | inline | List built-in stocking presets |
| `list-accessory-kits` | inline | List built-in accessory kits |
| `product-library` | `product_commands::run` → `library::run` | Add, index, copy (including batches), freeze and resolve local Product V1 revisions |
| `migrate-product` | `product_commands::run` | Migrate a recipe to a namespaced product document |
| `export-product` | `product_commands::run` | Export a product document package |
| `material-look` | `material_look::run` | `list` or `apply` material look profiles |
| `pattern-layers` | `pattern_layers::run` | Compose, edit, copy, or reorder retained design swatch pattern layers (builtin, PNG, limited SVG) |
| `export-source-address` | `source_address::run` | Export an authored neutral LOD0 source-address map package |
| `export-charted-pair` | `charted_pair::run` | Export neutral charted-pair GLB, recipe, and receipt |
| `single-leg` | `single_leg::run` | Export a single-leg package with optional chart/dye layers |
| `single-leg-damage` | `damage_leg::run` | Export a single-leg package with zero or one active local hole/thinning mark |
| `external-contact-query` | `external_contact_query::run` | Validate an authored external-collider set and query geometric point distances/SDF diagnostic estimates |
| `external-contact-static` | `external_contact_eval::run_static` | Evaluate supported occupied-thickness geometry and emit a conservative static JSON receipt |
| `external-contact-replay` | `external_contact_eval::run_replay` | Certify the selected endpoint-linear offline replay path or record refusal/rollback |
| `regional-fit` | `regional_fit::run` | Compute regional fit report for a single-leg package |
| `wear-targets` | `wear_targets::run` | Evaluate wear targets against a single-leg fit request |
| `yarn-sample` | `yarn_sample` | Export yarn sample data from an industrial spec, or an explicit V1 staple coupon asset |
| `validate-industrial` | `validate_industrial` | Validate an industrial spec or recipe (optional `--coupon-json`) |
| `dynamic-experiment` | `run_dynamic_experiment` | Run knee/ankle dynamic experiment (optional `--ablation`) |
| `decoupled-dynamics` | `run_decoupled_dynamics` | Run decoupled dynamics report (`--max-level 0\|1\|2`) |
| `adaptive-refinement` | `adaptive_refinement::run` | Run fixed-budget adaptive refinement benchmark and write `comparison_report.json` + `error_map.json` (opt-in `--write-linear-objs` for a bounded static OBJ comparison) (see [ADAPTIVE_REFINEMENT.md](ADAPTIVE_REFINEMENT.md)) |

## Export and body routing

Common export flags (the `parse_common_flag` helper): `--resolution <256..4096>`, `--normal <dx|gl>`, `--fit-basis <preview|target-neutral>`, `--style <photoreal|stylized|anime>`, `--runs <0..1>`, `--optics-v1`, `--gltf-sheen <legacy|weighted>`, `--accessory-kit` or `--accessories`, `--strict-topology`, `--display-scene` and optional `--display-camera`. Material overrides `--coat-weight`, `--coat-roughness`, `--specular-roughness`, `--specular-weight`, `--anisotropy`, `--axis-rotation`, `--micro-normal`, and `--roughness-variation` accept `auto` or a value in 0..1. The dispatcher and each command's usage list command-specific arguments.

- `export` / `export-all`: for an external body, use `--body <path.obj|path.glb>`; `export` can also load a recipe with an external body. Explicit `--body-axes <y_up_positive_z|y_up_negative_z|z_up_positive_y|z_up_negative_y>` and `--body-units <m|dm|cm|mm>` must be supplied together; `--body-axes auto` is used alone. See [body import](METAHUMAN_IMPORT.md).
- `export --toe-contact` requires the [guarded closed pantyhose scope](toe-contact-export.md); it is not a common flag, does not change the default package, and cannot be combined with `--blender-knit-axis`.
- `export --contact-render-surface` is the opt-in [static 4× calf/knee reconstruction](EXPORT.md#曲面重建对照). Use bundled Standard relaxed closed pantyhose, target-neutral fit, no morph or accessory delivery, and a new output directory. It cannot be combined with either flag above for Blender knit axis or toe contact.
- `export-product`: use the ProductDocument body binding; `--external-body` only supplies its required external resource and must match the authored mesh path when present. It cannot replace a bundled body or override the axes/units; `--body`, `--body-axes`, and `--body-units` are rejected here.
- `single-leg` / `single-leg-damage`: use the exact wardrobe and leg-overrides package described in [the single-leg V1 contract](../validation/single-leg-v1/README.md). The body library (`reachin-body`) is not a separate CLI executable.
- `single-leg --chart-map MAP --chart-retained-lods --zone-bands FILE` emits [face-constant roughness (V1) or one-face RGB tint (V2) companions](PRODUCT_ZONES.md) for exact Standard knee or ankle faces. Import `zone_lod*.glb` directly with a standard glTF importer; the managed single-leg Blender package importer rejects this opt-in directory. For managed import, export to a new directory without `--zone-bands`.

## External contact receipts

`external-contact-query --input request.json` is the [authored geometry point query](EXTERNAL_CONTACT_INPUT.md); estimated SDF values remain diagnostics, not certificates. `external-contact-static` and `external-contact-replay` take their own versioned `--input` JSON shape; see [static/replay input limits and scope](EXTERNAL_CONTACT.md). All three leave the input unchanged and emit one deterministic JSON receipt on a successful request. Argument/input/processing errors exit nonzero with no stdout; an accepted request's JSON can still report geometric infeasibility or a rolled-back step. Clearance certificates and diagnostic area/displacement do not measure pressure or physical slip.

## Yarn sample assets

- Existing `yarn-sample --spec SPEC --out DIR [--stretch 0.75..2.75]` remains unchanged.
- `yarn-sample --staple COUPON --out NEW_DIR` exports actual finite body/hair tube surfaces of the explicit [V1 staple coupon](../validation/staple-v1/README.md) to `staple.obj` (meters, right-handed Y-up, X yarn axis). It also writes per-object radius/mass metadata and exact input bytes. No default garment change, stretch override, or plating geometry is implied. Import the OBJ as a mesh in a DCC; this is a representative coupon, not full-yarn geometry or calibrated cloth appearance.

## Pattern layers and local library

- `pattern-layers --input <layers.json> [--png <SHA256> <path> | --svg <SHA256> <path>]... --out <new-dir>` builds the documented design swatch. Source assets are SHA-bound, including on edits and cold reopen. SVG is a bounded static polygon mask subset, also accepted by single-leg and native Blender dye bindings, without general SVG/XML support; see [pattern-layer V1](../validation/pattern-layer-v1/README.md).
- `product-library --help` lists `add/import-frozen/index/copy/copy-batch/freeze/resolve/snapshot-recipe`. Exact `id@revision` selectors, declared source/license, and fresh no-overwrite output paths (a local filesystem supporting hard links) apply. `index` emits JSON; `freeze` creates a standalone library, and `resolve` writes a Product V1 document. See [ProductLibrary](PRODUCT_LIBRARY.md); this is not a remote catalog or rights-clearance service.
- `product-library snapshot-recipe < trial.json` reads up to 1 MiB of canonical single-instance freeze bytes from stdin. It emits one JSON object with exact legacy recipe text, typed keys, provenance, dependency fingerprints and SHA-256 digests. Unsupported or lossy conversions fail without stdout. See the [Blender workflow](../plugins/blender/README.md).

## Separate CPU wardrobe replay binary

Run `cargo run --locked -p reachin-geometry --bin reachin-wardrobe -- <mode> <file>`.

| Mode | Input | Output (stdout) |
| --- | --- | --- |
| `from-recipe` | V1 recipe JSON | Migrated wardrobe session JSON |
| `replay` | Wardrobe session/history JSON | Per-step actual CPU cache hits, generation counts, and LOD0 digest with a warm reopen in the same process |
| `single-recipe` | Wardrobe session/history JSON | Single-recipe JSON, only when the session can be reduced without loss |

Use `--help` on this binary for its standalone help. Its bounded, independent LOD0 previews are not fitted multilayer garments, persistent mesh caches, or host exports. See [wardrobe V1 replay](../validation/wardrobe-v1/README.md).

See also: [C ABI](C_ABI.md) · [`tools/README.md`](../tools/README.md).
