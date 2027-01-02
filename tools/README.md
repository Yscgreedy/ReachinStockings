# `tools/` Script Index

Covers all 130 top-level scripts (`.py`/`.cjs`/`.rs`, including 40 `test_*.py` modules) plus `ci_main_shadow_policy.json`, 4 helper modules in `compare_blender_studio_lib/`, and 10 scripts in `reference_studio/` (3 test modules); fixtures are listed separately. A role in this index does not imply the script runs on every PR or that a synthetic fixture constitutes measured textile calibration.

## CI Gates & Packaging

- Contract & schema: `asset_contract.py`, `check_product_export.py`, `check_glb_delivery.cjs`, `check_openpbr_mapping_catalog.py`, `check_hosiery_samples.py`, `check_joint_lod.py`
- Active CI tier classification & main shadow reporting: `ci_change_classifier.py` (see [CI tiered skipping and Merge Queue](../docs/CI_TIERS.md)); `--github-output` enables active lane gating in `cpu-asset-checks.yml`, `windows-checks.yml`, and `blender-native.yml` (default without it remains `report-only`). Report-only main CI shadow observer: `ci_main_shadow.py` with pinned policy snapshot `ci_main_shadow_policy.json` (used by `main-ci-shadow.yml`).
- Calibration, optics & audit: `calibrate.py`, `filament_reference.py`, `identifiability.py`, `measure_optical_coupon.py`, [`check_inverse_coupon.py`](../docs/inverse-coupon.md), `check_yarn_compression_cycle.py`, `compare_blender_studio.py` (helpers in [`compare_blender_studio_lib/`](compare_blender_studio_lib/): `__init__.py`, `metrics.py`, `reporting.py`, `validation.py`), `contact_surface_audit.py`
- Bundled by `plugins/blender/build_zip.py` (lines 29-30): `reachin_single_leg_package.py` (strict preflight and ephemeral vertex-ID transport), `import_single_leg_blender.py` (opt-in standard glTF single-leg import)

## Blender 5.3 Host and Exchange Checks

- Charted pair & managed import: `check_blender53_charted_pair.py`, `check_blender53_managed_charted_pair.py`, `check_blender53_managed_axis.py`, `check_blender53_managed_knit_axis.py`, `check_blender53_managed_visual.py`, `check_blender53_legacy_color.py`
- Exchange, material & dye/damage: `check_blender53_exchange.py`, `check_blender53_material_response.py`, `check_blender53_dye_footprint.py`, `check_blender53_single_leg_damage.py`, `check_blender53_single_leg_dye.py`
- Engine & scene probes: `check_blender_engine_capabilities.py`, `check_blender_wrinkle_drive.py`, `check_display_scene_blender.py`, `check_openpbr_mapping_blender.py`
- Native craft, seam and certified same-leg stack: `check_blender53_craft_response.py`, `check_blender53_seam.py`, `build_certified_stack_blender.py`, `check_certified_stack_blender.py`, `stack253_blender_host.py` (internal host helper), `verify_blender53_seam.py`, `verify_native_craft_capture.py`
- Full-leg backing / Alpha / strain replay: `blender_backing_path_probe.py`, `blender_full_leg_alpha_closure.py` (diagnostic graph only), `replay_blender53_full_leg_strain.py`, `strain_face_response.py`

## Parity/Contract Checks

- Offline oracles & ledgers: `check_image_observations.py`, `observation_exr_decode.py`, `observation_handoff.py`, `check_ordered_wear_optics.py`, `check_regional_strain.py`, `check_wear_targets_223.py`, `check_yarn_mass_ledger.py`
- Legacy diffing: `compare_pattern_exports.py`

## Unit Tests

40 top-level test modules:

- Core, contract & calibration: `test_analytic_curvature.py`, `test_asset_contract.py`, `test_calibrate.py`, `test_check_product_export.py`, `test_check_hosiery_samples.py`, `test_check_image_observations.py`, `test_observation_handoff.py`, `test_check_yarn_compression_cycle.py`, `test_ci_change_classifier.py`, `test_ci_main_shadow.py`, `test_compare_blender_studio.py`, `test_contact_surface_audit.py`
- Blender & optical checks: `test_blender_import_fit.py`, `test_blender_micro_normal.py`, `test_blender_single_leg.py`, `test_check_blender53_exchange.py`, `test_grazing.py`, `test_highlight_sweep_pairs.py`, `test_measure_dual_reference.py`, `test_measure_optical_coupon.py`, `test_render_binding_experiment.py`, `test_run_hosiery_blender.py`, `test_run_hosiery_samples.py`, `test_skin_metrics.py`, `test_verify_blender53_seam.py`
- Fixtures, curvature & toe: `test_local_curvature_feasibility.py`, `test_pattern_layer_fixture.py`, `test_stitch_chart_fixture.py`, `test_toe_contact_experiment.py`, `test_toe_front_overlap.py`, `test_toe_gap_diagnostic.py`
- Backing, curved optics, skin, highlight and certified-stack diagnostics: `test_backing_path_metrics.py`, `test_certified_stack_blender.py`, `test_curved_optics.py`, `test_highlight_profiles.py`, `test_skin_lit_response_metrics.py`, `test_strain_gradient_metrics.py`, `test_strain_face_response.py`, `test_strain_replay_cli.py`

## Runners/Workers

- Batch drivers: `run_hosiery_blender.py`, `run_hosiery_samples.py`, `toe_gap_suite.py` (see [multi-pose/multi-LOD toe gap benchmark](../docs/TOE_GAP_BENCHMARK.md))
- Blender workers & renderers: `blender_compare_worker.py`, `hosiery_blender_worker.py`, `render_grazing_blender.py`, `render_optical_coupon_blender.py`, `render_skin_coupling.py`
- Controlled appearance capture: `blender_bonn_nylon_coupons.py`, `blender_highlight_profiles.py`, `capture_material_repeat.py`, `render_curved_optics_blender.py`, `render_skin_lit_response.py`

## One-off Diagnostics

- Curvature, grazing & skin: `analytic_curvature.py`, `grazing_fixture.py`, `local_curvature_feasibility.py`, `measure_dual_reference.py`, `measure_grazing.py`, `render_binding_experiment.py`, `shoe_contact_diagnostic.py`, `skin_metrics.py`
- Toe diagnostics: `toe_contact_experiment.py`, `toe_front_fixture.py`, `toe_front_overlap.py`, `toe_gap_diagnostic.py`, `toe_gap_suite.py`
- Archived #135 reproduction: [toe-front frame fixture helper](archive/toe_front_frames.rs), a standalone Rust input generator for the three bundled CC0 bodies only. See the [recorded experiment and commands](../docs/TOE_FRONT_OVERLAP_QA.md); it is not in Cargo or a CI/production entry point.
- Offline backing, optical and strain readers: `backing_path_metrics.py`, `curved_optics_exr.py`, `curved_optics_fixture.py`, `highlight_profiles.py`, `material_repeat_proof.py`, `measure_bonn_nylon_lobe.py`, `measure_certified_stack.py`, `measure_reference_studio_highlights.py`, `skin_lit_response_metrics.py`, `strain_gradient_metrics.py`. Some depend on separately supplied, authorized research data or captures; no download or public rights are implied.
- Fixture identity and packed craft contract: `native_craft_fixture.py`, `stack253_fixture.py`.

## Reference studio and retained fixtures

- [`reference_studio/`](reference_studio/): `reference_studio/capture.py`, `reference_studio/audit.py`, `reference_studio/host_checks.py`, `reference_studio/masks.py`, `reference_studio/prepare_control.py`, `reference_studio/demo.py` (synthetic smoke), and `reference_studio/test_audit.py`, `reference_studio/test_capture_evidence.py`. Read [the dual-reference baseline](../docs/DUAL_REFERENCE_BASELINE.md) before interpreting captures.
- [Public neutral geometry budget control](reference_studio/GEOMETRY_BUDGET.md): `reference_studio/geometry_budget.py` and `reference_studio/test_geometry_budget.py`. Adjacent-tier ordinary GLB A/B/A, independent of the frozen posed references.
- Frozen JSON fixtures: `fixtures/shoe_contact_reference_v1.json`, `fixtures/stack253_chart_u_v1.json`, `reference_studio/fixtures/CHARCOAL82D.json`, `reference_studio/fixtures/MIST55D.json`.

See [docs/CLI_REFERENCE.md](../docs/CLI_REFERENCE.md) for `reachin-cli` subcommands and [docs/C_ABI.md](../docs/C_ABI.md) for the C ABI surface.

## Synthetic backing diagnostic (#240 / #185)

From the workspace root with Python 3.12 and jsonschema, use new paths for input generation and output.

```sh
python3 tools/check_image_observations.py --make-synthetic /tmp/analytic-240
python3 tools/observation_handoff.py --manifest /tmp/analytic-240/manifest.json --out /tmp/backing-240.json
python3 -m unittest discover -s tools -p test_observation_handoff.py
```

Only the generated analytic fixture is accepted. The tool pins the manifest before opening referenced files, then applies [V1](../validation/image-observation-v1/README.md) to the supplied source bytes and crops. Even reformatting the manifest can invalidate the pin. For sensitivity tests, generate a control via `make_synthetic(path, paired_gains=(.317, .481))` and supply `--control-gains .317 .481` to reproduce its identity. These values select a known synthetic control. This is not blind calibration.

Gains within [0, 0.6] do not guarantee independent training and holdout images. With `--control-gains .035 .23`, the front white-backed sample and the raking black-backed sample produce identical image bytes for the same repeat. V1 rejects reuse across lighting groups, so the handoff exits unsuccessfully without writing a report.

For each registered CHARCOAL pair and region the tool subtracts the black backing mean from the white backing mean in scene-linear Rec.709 RGB. It estimates the additive sample gain from the front group's two repeats × two regions × three channels. The entire raking group is held out for mean absolute error. Bare differences are separate controls. The shifted example yields 0.317 and 0.164 respectively. These numbers cannot supply the independent material probes of [inverse_coupon](../docs/inverse-coupon.md). Recipe fitting stays rejected and transmission stays null.

This diagnostic refuses all local photo and EXR inputs. The V1 local default checks declarations, file hashes, signatures and sidecars without decoding original pixels. Its separate opt-in EXR receipt path checks actual crops but cannot certify exposure or material response.
