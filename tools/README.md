# `tools/` Script Index

Verified against `main` (`1b15254ae4074e572df4f11d10a9a108e410d5ed`). Covers all 83 scripts plus `fixtures/` (shared test fixtures).

## CI Gates & Packaging

- Contract & schema: `asset_contract.py`, `check_product_export.py`, `check_glb_delivery.cjs`, `check_openpbr_mapping_catalog.py`, `check_hosiery_samples.py`, `check_joint_lod.py`
- Calibration, optics & audit: `calibrate.py`, `filament_reference.py`, `identifiability.py`, `measure_optical_coupon.py`, `check_yarn_compression_cycle.py`, `compare_blender_studio.py`, `contact_surface_audit.py`
- Bundled by `plugins/blender/build_zip.py` (lines 29-30): `reachin_single_leg_package.py` (strict preflight and ephemeral vertex-ID transport), `import_single_leg_blender.py` (opt-in standard glTF single-leg import)

## Blender 5.3 Host Checks

- Charted pair & managed import: `check_blender53_charted_pair.py`, `check_blender53_managed_charted_pair.py`, `check_blender53_managed_axis.py`, `check_blender53_managed_knit_axis.py`, `check_blender53_managed_visual.py`, `check_blender53_legacy_color.py`
- Exchange, material & dye/damage: `check_blender53_exchange.py`, `check_blender53_material_response.py`, `check_blender53_dye_footprint.py`, `check_blender53_single_leg_damage.py`, `check_blender53_single_leg_dye.py`
- Engine & scene probes: `check_blender_engine_capabilities.py`, `check_blender_wrinkle_drive.py`, `check_display_scene_blender.py`, `check_openpbr_mapping_blender.py`

## Parity/Contract Checks

- Offline oracles & ledgers: `check_image_observations.py`, `check_ordered_wear_optics.py`, `check_regional_strain.py`, `check_wear_targets_223.py`, `check_yarn_mass_ledger.py`
- Legacy diffing: `compare_pattern_exports.py`

## Unit Tests

27 standalone/pytest test modules:

- Core, contract & calibration: `test_analytic_curvature.py`, `test_asset_contract.py`, `test_calibrate.py`, `test_check_product_export.py`, `test_check_hosiery_samples.py`, `test_check_image_observations.py`, `test_check_yarn_compression_cycle.py`, `test_compare_blender_studio.py`, `test_contact_surface_audit.py`
- Blender & optical checks: `test_blender_import_fit.py`, `test_blender_micro_normal.py`, `test_blender_single_leg.py`, `test_check_blender53_exchange.py`, `test_grazing.py`, `test_highlight_sweep_pairs.py`, `test_measure_dual_reference.py`, `test_measure_optical_coupon.py`, `test_render_binding_experiment.py`, `test_run_hosiery_blender.py`, `test_run_hosiery_samples.py`, `test_skin_metrics.py`
- Fixtures, curvature & toe: `test_local_curvature_feasibility.py`, `test_pattern_layer_fixture.py`, `test_stitch_chart_fixture.py`, `test_toe_contact_experiment.py`, `test_toe_front_overlap.py`, `test_toe_gap_diagnostic.py`

## Runners/Workers

- Batch drivers: `run_hosiery_blender.py`, `run_hosiery_samples.py`
- Blender workers & renderers: `blender_compare_worker.py`, `hosiery_blender_worker.py`, `render_grazing_blender.py`, `render_optical_coupon_blender.py`, `render_skin_coupling.py`

## One-off Diagnostics

- Curvature, grazing & skin: `analytic_curvature.py`, `grazing_fixture.py`, `local_curvature_feasibility.py`, `measure_dual_reference.py`, `measure_grazing.py`, `render_binding_experiment.py`, `shoe_contact_diagnostic.py`, `skin_metrics.py`
- Toe diagnostics: `toe_contact_experiment.py`, `toe_front_fixture.py`, `toe_front_overlap.py`, `toe_gap_diagnostic.py`
- Unmounted Rust standalone (not in Cargo workspace; compile via `rustc --edition=2024 tools/toe_front_frames.rs`): `toe_front_frames.rs`

See [docs/CLI_REFERENCE.md](../docs/CLI_REFERENCE.md) for `reachin-cli` subcommands and [docs/C_ABI.md](../docs/C_ABI.md) for the C ABI surface.
