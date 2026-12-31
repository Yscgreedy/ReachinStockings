# 单丝微闪合成样片（#22）

用合成输入单独检查微闪响应，实物标定另见[标定协议](CALIBRATION.md)。

The angular parity probe in [OPTICAL_REFERENCE](OPTICAL_REFERENCE.md) covers
the fiber reflection budget and directional lobe. This additional test calls
the separate, actual production shader function [`eval_filament_glint`](../crates/reachin-gpu/src/shaders/stocking/geometry_patterns.wgsl)
directly. It does not substitute a new lobe, modify the renderer, or measure
absolute reflectance.

Run from the repository root:

    cargo test --locked -p reachin-gpu --example filament_glint -- cpu_
    cargo test --locked -p reachin-gpu --example filament_glint -- --nocapture

For a standalone run with the selected adapter:

    cargo run --locked -p reachin-gpu --example filament_glint

Set REACHIN_REQUIRE_GLINT_ADAPTER=1 to require actual execution (software
adapters permitted), or REACHIN_REQUIRE_GLINT_HARDWARE=1 to require a physical
integrated/discrete GPU. Without either, no adapter reports
skipped_no_adapter with null bands. Software results never count as hardware.

## 合成样片与适用范围

- Flat normal +Z, tangent +X, bitangent +Y, fixed incoming angle +30°, view
  sweeps −75° to +75° in one-degree steps. Input rays are computed once in
  host f32. The sheen, oiliness and estimated DPF softness are read from the
  frozen black recipe used by #60; this is not a mesh sample or measured
  fabric.
- Sixteen deterministic material cells (4×4, within each hashed lattice cell)
  at five independent footprint controls:

| Band | Footprint, cell units | Macro weight |
| --- | ---: | ---: |
| near | 0.02 | 1 |
| mid | 0.18 | 0.65 |
| far | 0.36 | 0 |
| footprint_only_cutoff | 0.36 | 1 |
| macro_only_cutoff | 0.02 | 0 |

These are controlled shader inputs, not measured screen-space footprints or
specified camera distances. The two cutoff controls distinguish the separate
footprint and macro fade: either alone must produce exact zero. A move inside
the same hashed facet and a second fixed dispatch must produce the same
output. Spatial variation across *different* cells is intentional and is
reported separately, not mistaken for temporal flicker.

The independent f64 evaluator uses the actual facet hash values provided by
the GPU. It compares glint values at all 12,080 directions/cells/bands using
absolute tolerance 1e−4 + 0.002 × expected, to allow f32 acos and normalization.
This checks the angular and filter envelope *conditional on the hash*, not
cross-backend hash identity. Instead, the exact zero origin, diverse cell
hash triplets, and both active and suppressed spark gates must survive.
Near and mid bands must show angular variation and differences between
adjacent active facets. CPU negative controls cover invalid response,
non-finite samples, collapsed hashes, distant leakage, and subcell instability.

The printed GLINT_PROBE JSON records peak/mean, nonzero count, maximum
one-degree change at a fixed material point, and maximum difference between
adjacent hashed cells at zero degrees, and maximum adjacent-active-cell
difference across the complete sweep. It also records adapter type, explicit
hardware status and actual CPU/GPU comparison error. These are linear shader
signal statistics, not image flicker measurements or an SLA for frame time.
The existing full-scene near/mid/far tests in [`filament_tests.rs`](../crates/reachin-gpu/src/renderer/filament_tests.rs) still cover
motion and spatial filtering in the complete preview. Real paired
thin-hosiery angular R/T measurements are still unavailable (see
[CALIBRATION](CALIBRATION.md)). #22 remains open for those scientific and
full-scene acceptance requirements.
