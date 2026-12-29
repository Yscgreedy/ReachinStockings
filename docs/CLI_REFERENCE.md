# `reachin-cli` Command Reference

Verified against `main` (`1b15254ae4074e572df4f11d10a9a108e410d5ed`) in [`crates/reachin-cli/src/main.rs`](../crates/reachin-cli/src/main.rs) (lines 839-1123). Run with `cargo run -p reachin-cli -- <command> ...`.

| Command | Dispatch line | Handler | Role |
| --- | --- | --- | --- |
| `export` | 926 | inline | Export a single preset, recipe, or industrial spec package |
| `export-all` | 1047 | inline | Export all built-in presets |
| `list-presets` | 914 | inline | List built-in stocking presets |
| `list-accessory-kits` | 920 | inline | List built-in accessory kits |
| `migrate-product` | 842 | `product_commands::run` | Migrate a recipe to a namespaced product document |
| `export-product` | 842 | `product_commands::run` | Export a product document package |
| `material-look` | 851 | `material_look::run` | `list` or `apply` material look profiles |
| `pattern-layers` | 855 | `pattern_layers::run` | Compose, edit, copy, or reorder retained pattern layers |
| `export-source-address` | 859 | `source_address::run` | Export an authored source-address map package |
| `export-charted-pair` | 866 | `charted_pair::run` | Export neutral charted-pair GLB, recipe, and receipt |
| `single-leg` | 873 | `single_leg::run` | Export a single-leg package with optional chart/dye layers |
| `single-leg-damage` | 877 | `damage_leg::run` | Export a single-leg package with local hole/thinning mark |
| `regional-fit` | 881 | `regional_fit::run` | Compute regional fit report for a single-leg package |
| `wear-targets` | 885 | `wear_targets::run` | Evaluate wear targets against a single-leg fit request |
| `yarn-sample` | 889 | `yarn_sample` | Export yarn sample data from an industrial spec |
| `validate-industrial` | 893 | `validate_industrial` | Validate an industrial spec or recipe (optional `--coupon-json`) |
| `dynamic-experiment` | 900 | `run_dynamic_experiment` | Run knee/ankle dynamic experiment (optional `--ablation`) |
| `decoupled-dynamics` | 907 | `run_decoupled_dynamics` | Run decoupled dynamics report (`--max-level 0\|1\|2`) |

Common export flags (`parse_common_flag`, lines 275-419): `--resolution`, `--normal <dx|gl>`, `--fit-basis <preview|target-neutral>`, `--style <photoreal|stylized|anime>`, `--body <path>`, `--body-axes`, `--body-units`, `--runs`, `--optics-v1`, `--gltf-sheen <legacy|weighted>`, `--accessory-kit`, `--accessories`, `--strict-topology`, `--display-scene`, `--display-camera`.

See also: [C ABI](C_ABI.md) · [`tools/README.md`](../tools/README.md).
