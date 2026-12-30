# AGENTS.md

Operational invariants for coding agents working on `Yscgreedy/ReachinStockings`.

## Repository & PR Policy

- Default trunk branch is `main`. Never push directly to `main`; open a feature branch and squash-merge via PR.
- Open PRs as Draft when full GPU, Windows MSVC, or Blender 5.3 acceptance cannot run locally.
- Preserve existing language conventions: keep user-facing docs in Chinese (or match the target file's language) and keep code identifiers, CLI flags, and C ABI symbols in English.
- Whenever adding a document under `docs/` or `validation/*/README.md`, add its link to `docs/README.md` in the same PR.

## Workspace & Boundary Invariants

Eight-member root Rust 2024 workspace (`Cargo.toml`, with `exclude = ["apps/reachin-studio"]`) plus standalone `apps/reachin-studio` Cargo workspace (`apps/reachin-studio/Cargo.toml` + `apps/reachin-studio/Cargo.lock`):

- `crates/reachin-core`: recipes, presets, industrial specs, knit/yarn models, product library, tension/strain, OpenPBR parameters, damage layers.
- `crates/reachin-body`: mannequins, coordinate alignment, reference rig, body semantics.
- `crates/reachin-geometry`: fitting, trimming, topology, stitch tracking, contact, dynamics, and the separate CPU `reachin-wardrobe` replay executable.
- `crates/reachin-textile`: CPU texture baking (`bake_with_field`), Optics V1, bundle/layer optics.
- `crates/reachin-export`: CPU static asset compilation and GLB/OBJ/MaterialX/PBR export. Must remain free of `wgpu` dependencies.
- `crates/reachin-ffi`: versioned C ABI shared library (`include/reachin_ffi.h`, 37 exported functions) for Blender and Unreal Engine. Keep host SDK and GPU device types out of the ABI.
- `crates/reachin-cli`: headless CLI (`docs/CLI_REFERENCE.md` lists all 19 dispatch commands).
- `crates/reachin-gpu`: `wgpu` real-time renderer, WGSL shaders, optical parity diagnostics.
- `apps/reachin-studio` (standalone workspace): desktop preview studio (macOS and Windows x64), isolating `nsh-*` dependencies from root `Cargo.lock`.

Core geometry uses right-handed Y-up coordinates in meters. Host adapters (`plugins/blender`, `plugins/unreal`) convert units, axes, winding, and tangent sign once at the boundary. See `docs/CLI_REFERENCE.md` and `tools/README.md` for CLI and script indexes.

## Task -> Minimal Read Set -> Verify

| Task | Minimal Read Set | Verify |
| :--- | :--- | :--- |
| Edit recipe / preset / OpenPBR core | `crates/reachin-core/src/`, `docs/OPENPBR_MAPPING.md` | `cargo test --locked -p reachin-core` |
| Change mannequin / alignment / rig | `crates/reachin-body/src/`, `docs/METAHUMAN_IMPORT.md` | `cargo test --locked -p reachin-body` |
| Adjust fitting / contact / dynamics | `crates/reachin-geometry/src/`, `docs/DYNAMICS.md` | `cargo test --locked -p reachin-geometry` |
| Update texture bake / Optics V1 | `crates/reachin-textile/src/`, `docs/OPTICS_V1.md` | `cargo test --locked -p reachin-textile` |
| Modify GLB / PBR / static export | `crates/reachin-export/src/`, `docs/EXPORT.md` | `cargo test --locked -p reachin-export` + the Node validator invocation in `cpu-asset-checks.yml` on a generated package |
| Change C ABI header or exports | `crates/reachin-ffi/include/reachin_ffi.h`, `crates/reachin-ffi/src/`, `docs/C_ABI.md` | C11 `-fsyntax-only` check + `cargo test --locked -p reachin-ffi` |
| Add or update CLI subcommand | `crates/reachin-cli/src/main.rs`, `docs/CLI_REFERENCE.md` | `cargo test --locked -p reachin-cli` |
| Edit Studio desktop app | `apps/reachin-studio/src/`, `docs/STUDIO.md` | `cargo test --locked --manifest-path apps/reachin-studio/Cargo.toml` |
| Pattern assets / product library | `crates/reachin-cli/src/pattern_layers/`, `crates/reachin-cli/src/product_commands/`, `validation/pattern-layer-v1/README.md`, `docs/PRODUCT_LIBRARY.md` | `cargo test --locked -p reachin-cli --test all -- pattern_layers:: product_library_commands::` |
| Wardrobe replay / cache | `crates/reachin-core/src/wardrobe_replay.rs`, `crates/reachin-geometry/src/bin/reachin-wardrobe.rs`, `validation/wardrobe-v1/README.md` | `cargo test --locked -p reachin-core --test all wardrobe_replay::` + `cargo test --locked -p reachin-geometry --test all -- wardrobe_cache:: wardrobe_cli::` |
| Update docs or `tools/` scripts | `docs/README.md`, `tools/README.md`, `.github/workflows/` | `python3 tools/check_hosiery_samples.py` + `tools/check_openpbr_mapping_catalog.py` |

## Verification Commands

Run the highest feasible tier before opening a PR. Root `--workspace` commands cover the eight core crates only; verify the standalone Studio workspace separately on its supported platforms:

```sh
python3 tools/check_hosiery_samples.py
cargo test --locked -p reachin-core -p reachin-body -p reachin-geometry -p reachin-textile -p reachin-export -p reachin-ffi -p reachin-cli
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo build --locked -p reachin-ffi
cargo test --locked --manifest-path apps/reachin-studio/Cargo.toml
cargo clippy --locked --manifest-path apps/reachin-studio/Cargo.toml --no-deps --all-targets -- -D warnings
```

- **Windows Studio build check**: `.\Launch-Studio.cmd --build-only` (invokes `cargo.exe build --locked --release --manifest-path apps\reachin-studio\Cargo.toml`)
- **C ABI header syntax check (Linux/macOS)**: `cc -std=c11 -Wall -Wextra -Werror -x c -fsyntax-only -I crates/reachin-ffi/include crates/reachin-ffi/include/reachin_ffi.h`
- **CPU-only environments**: run the 7-crate CPU test slice above plus `tools/check_openpbr_mapping_catalog.py` and relevant `python3 -m unittest` suites under `tools/`; record GPU, Windows, and Blender 5.3 checks as not run locally. Claim CI verification only after the relevant checks actually pass on the reviewed revision; distinguish synthetic or source-only diagnostics from host and measured-textile acceptance.

## Context Traps (Do Not Read Whole)

- `validation/source-address-v1/generic-neutral-address-map.json` (297.8 KiB) and `validation/chart-retained-lods-v1/interior-faces.json` (133.3 KiB): large frozen datasets; query with Python instead of loading whole.
- `crates/reachin-body/assets/mannequins/*.obj` (192.8-202.7 KiB each): static CC0 mesh snapshots (`cc0_female_lower.obj`, `cc0_female_athletic_lower.obj`, `cc0_female_generic_lower.obj`).
- `Cargo.lock` and `apps/reachin-studio/Cargo.lock`: generated lockfiles; update only via Cargo commands and never read whole in diffs.
- `crates/reachin-cli/tests/single_leg_cli.rs` (85.6 KiB) and legacy monoliths below: read targeted line ranges or symbols only.

## Generated & Frozen Red Lines

- Do not hand-edit `Cargo.lock` or `apps/reachin-studio/Cargo.lock`; update them only via Cargo commands. When a shared crate dependency change affects Studio, refresh the standalone lockfile through Cargo as needed and verify both workspaces with `--locked`. Independent lockfiles may resolve different registry versions; do not force version equality or gratuitous updates.
- Do not weaken or overwrite frozen validation baselines under `validation/` or JSON schemas under `docs/schemas/` and `docs/reachin-stockings-material-v1.schema.json` without updating the matching contract tests and documentation.
- Do not load `Cargo.lock`, `apps/reachin-studio/Cargo.lock`, or binary assets via full-patch diffs.

## File-Size Budget & Split-on-Touch Ratchet

- Target `400` to `800` lines for new non-generated source files.
- Enforce a hard ceiling of `1,500` lines (`60 KB`) for non-generated source files and `1,800` lines for test files.
- Apply **split-on-touch**: before adding features to any legacy monolith below, extract a cohesive sibling module in a behavior-preserving commit first.

The active-debt snapshot below reflects the reviewed governance integration of #369, #367, #370 and #371 plus the MetaHuman and recipe test extractions for #359, not the earlier main snapshot used for the workspace map. Re-measure touched files rather than applying the historical table after a split.

| Legacy Monolith | Lines | Size |
| :--- | ---: | ---: |
| `crates/reachin-gpu/src/renderer.rs` | 5,758 | 234.7 KiB |
| `apps/reachin-studio/src/ui.rs` | 3,868 | 153.5 KiB |
| `crates/reachin-geometry/src/mesher.rs` | 2,596 | 103.1 KiB |
| `crates/reachin-gpu/src/shaders/stocking.wgsl` | 2,575 | 121.0 KiB |
| `crates/reachin-geometry/src/dynamics.rs` | 2,472 | 90.3 KiB |
| `crates/reachin-ffi/src/lib.rs` | 1,937 | 65.1 KiB |
| `crates/reachin-geometry/src/render_binding.rs` | 1,729 | 70.8 KiB |
| `tools/compare_blender_studio.py` | 1,495 | 65.0 KiB |

Completed splits (not active debt): `crates/reachin-export/src/lib.rs` (875 lines / 34.0 KiB), `crates/reachin-textile/src/baker.rs` (1,061 lines / 44.1 KiB), `crates/reachin-body/src/metahuman.rs` (1,415 lines / 50.3 KiB) and `crates/reachin-core/src/recipe.rs` (1,248 lines / 39.8 KiB). Their extracted test modules now live under `crates/reachin-export/src/tests/`, `crates/reachin-textile/src/baker/tests.rs`, `crates/reachin-body/src/metahuman/tests.rs` and `crates/reachin-core/src/recipe/tests.rs`.

## Active CI Gates

- **Unconditional entry / active tiered skipping**: `.github/workflows/cpu-asset-checks.yml` (strict fan-in `asset-tests`), `.github/workflows/windows-checks.yml` (strict fan-in `windows-studio-and-exports`), and `.github/workflows/blender-native.yml` (strict fan-in `addon`). `tools/ci_change_classifier.py --github-output` actively gates `pull_request` lanes under the dependency-scoped rules approved in [ADR-001 Phase 2.2](docs/adr/ADR-001-studio-ui-architecture.md#53-分阶段-ci-分级隔离与传递闭包约束). Retain all affected shared-crate gates; global, unknown, contract and non-doc `validation/` inputs conservatively force full run. `merge_group` and `push` (`main`) always run full checks (`FULL_RUN=true`), as does manual `workflow_dispatch` where declared (Native currently has no manual trigger). A disabled/skipped lane is not a passed test. This personal repository has no native Merge Queue; do not defer relevant pre-merge checks to main or introduce generalized PR fast-only gating without equivalent enforced pre-merge coverage. Observe natural narrow PRs before making measured latency or coverage claims. See [CI tiered skipping and Merge Queue](docs/CI_TIERS.md).
- **Path-filtered on PR**: `calibration-design.yml`, `craft-regions.yml`, `decoupled-dynamics.yml`, `dynamic-offline-audit.yml`, `guarded-dynamics.yml`, `joint-lod.yml`, `publish-blender-carrier.yml`, `wrinkle-handoff.yml`.
- **Scheduled and manual dispatch**: `check-blender-source-availability.yml` (weekly). `cpu-asset-checks.yml`, `windows-checks.yml`, `dynamic-offline-audit.yml` and `publish-blender-carrier.yml` also support `workflow_dispatch`; check each workflow's paths and event before interpreting its absence.
