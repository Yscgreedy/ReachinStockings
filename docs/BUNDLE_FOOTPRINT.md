# 分层散射的像素过滤（#145）

在 Studio 的「材质 → 渲染 → 纤维束散射 · 实验预览」依次开启「分层反射与透射」和「方向分布过滤」。两项默认关闭，`REACHIN_BUNDLE_SCATTERING=1` 和 `REACHIN_BUNDLE_FILTER=1` 仅设置启动时的初始开关值；单独启用过滤无效。只开启分层散射时保留 [#146 原实验](BUNDLE_SCATTERING.md)。该路径只影响视口，不修改配方或静态导出。

In Studio enable both switches under 材质 → 渲染 → 纤维束散射 · 实验预览,
or set REACHIN_BUNDLE_SCATTERING=1 and REACHIN_BUNDLE_FILTER=1 before launch. The latter alone has no effect. Both default off. With only
the former, the original [#146 experiment](BUNDLE_SCATTERING.md) remains
available. The filter requires measured chart geometry, photoreal shading,
weave 0 or 1 and a valid helical bundle. Unsupported inputs keep existing
shader fallbacks including the 9×4 table. Static exports, V1 and the
independent artistic glint pass are unchanged.

## 过滤模型

This is a known synthetic distribution for testing scale behavior. It uses
the #143 denier-weighted RMS tilt deviation about each #146 cover mean at
unit stretch, 0.044302 and 0.066359 radians on the DCY coupon. Each layer
has two axes at mean ± deviation. The core has zero deviation. Angles use
the same unrolled chart as #146, and reversing the whole director leaves
the optical response invariant. No thinning of the layer masses.

Use #88's periodic product of sines in undeformed stitch coordinates,
equivalently s = (cos(4πy) − cos(4πx))/2. The signed direction pair has
weights (1±s)/2 within each layer. This phase law is synthetic and is
independent of the physical turns per metre. For each signed endpoint, use the two common-frame nodes at the signed inner
and outer tilt deviations (symmetric about their midpoint). Evaluate both
complete #146 effective-support tables and mix them with equal nonnegative
weights. Then apply each layer's independent tilt offset, including zero for
the core. This is a synthetic equal-sample quadrature proxy, not physical
per-component displaced geometry or measured support. The common preview
lookup averages both lifts of the unoriented director; reversing the chart
lift must not change the support or either signed endpoint. Selecting independent
layer rows from different normalized views can invent support, so the same
weights must apply to every layer and no escaped coefficient is renormalized.
Transmission and reflection use #146's role-conditioned coefficients and
bounded chord; the straight-through hole enters once.

For a locally affine footprint, convolve with a Gaussian of standard
deviation 0.6 screen pixels. Each cosine in coordinate k is multiplied by
exp(−0.5 (4π × 0.6)² (dx_k² + dy_k²)). Use both screen derivatives, so a
foreshortened axis can average out while its perpendicular remains sharp.
At 0.02, 0.19 and 0.52 stitches per pixel the attenuation of that harmonic
is about 0.989, 0.358 and 0.00046. These illustrate near, middle and far
scales. No discrete LOD transition occurs. At distance the response is
the equal mixture of the two visible contributions. The integration is
exact for this synthetic law with locally fixed lighting, normals and
coverage. There is no claim of convergence to a measured phase distribution
or elimination of aliasing from the rest of the renderer.

The CPU and WGSL reduce each represented f32 stitch center to a centered
unit-cell phase before multiplying by 4π. Both original screen derivatives
remain unwrapped: a multi-stitch footprint must still attenuate the harmonic.
The integer shift is periodic and avoids large-angle precision drift or
angle overflow for finite represented coordinates. At half-integer ties the
cosine is even, so either centered sign is equivalent. This does not recover
fractional stitch coordinates already lost in f32 chart construction (e.g.
beyond the representable fractional spacing), and does not change filter-off
or default rendering. The added CPU and production-shader controls cover
positive/negative translated stitches at 400, 2160 and 10⁶ where the test
fraction is exactly represented, seam/tie and asymmetric sheared footprints,
full-stitch derivatives, and finite extreme coordinates. These new controls
require fresh execution; the original metrics below are historical.

## 复验步骤

```powershell
$env:REACHIN_REQUIRE_TEST_GPU="1"
cargo test --locked --release -p reachin-gpu --lib footprint -- --nocapture --test-threads=1
cargo test --locked --release -p reachin-gpu --lib bundle_tests -- --test-threads=1
cargo test --locked --release -p reachin-gpu --lib filament_ -- --test-threads=1
cargo check --locked --release --manifest-path apps/reachin-studio/Cargo.toml
```

The first two commands overlap. The original owner measurements below used
the previous #146 support model; the revised coherent quadrature, phase
reduction and new controls require fresh results without weakening the
thresholds. The fixed path in
[footprint.rs](../crates/reachin-gpu/src/renderer/bundle_tests/footprint.rs)
has 15 rows of 357 samples using the #100 flat coupon and #146 DCY recipe.
Reference integration uses the two endpoint responses and a separable
192×192 Gaussian midpoint rule out to ±6σ. Symmetry removes odd terms.
The angular sweeps at two scales and three footprint inclinations
(0°, 55°, 80°) use −89° to +89° at 0.5° with a fixed 30° light.
Zoom starts at 0.008 stitches/pixel and doubles every 51 steps. Motion
moves 1/32 pixel per step at width 0.19. The spatial beat test moves one
pixel per step at width 0.49, close to one harmonic cycle per pixel.

Linear grayscale Y = directional response + 0.18 × total transmission.
Compute residuals against quadrature. Zoom and motion report maximum
adjacent residual change. Spatial moiré reports RMS after removing the row
mean. Point control uses the same two groups sampled at the pixel center.

| Metric | Point | Filtered | Filtered limit |
|---|---:|---:|---:|
| Zoom jump | 6.48e-6 | 2.98e-8 | 5e-6 |
| Motion flicker | 8.19e-5 | 2.98e-8 | 5e-6 |
| Spatial beat | 5.04e-4 | 8.11e-9 | 5e-6 |

Worst absolute row mean drift was 1.59e-8 (limit 1e-6). All six peaks
matched −30° and 33 half-height bins, within one bin allowed for both.
Maximum CPU vs quadrature error was 8.95e-8 (limit 2e-6). Maximum GPU vs
CPU optical error was 5.97e-8 (limit 5e-6), including peak amplitude.
The budgets sum to one within 2e-6.

## Studio 历史开销（#153 原始模型）

RTX 4060 Laptop, Vulkan, release, 512² with readback. The 33-frame path
uses distance 0.065 × 2^(i/8) with a sinusoidal 0.0002 rad yaw perturbation.
Frames 0, 16 and 32 repeated exactly 16 times. Toggling off restored the
whole original sequence. Warm means in ms from one local run follow.
These include readback and comparison and are not GPU timestamps.

| Distance | Off before | On | Off after |
|---|---:|---:|---:|
| 0.065 | 1.55 | 1.60 | 1.35 |
| 0.26 | 1.41 | 1.53 | 1.31 |
| 1.04 | 1.26 | 1.29 | 1.20 |

The historical deviations took 1.32 µs per build over 1000 builds. The repaired
#146 visibility table (`crate::bundle::Preview`) is 240 bytes and its `Uniforms`
layout was 1744 bytes; #145 adds no bytes beyond that updated layout. (Current
`Uniforms` is 1760 bytes after the subsequent `highlight` field at offset 1744,
asserted in `crates/reachin-gpu/src/renderer/tests.rs`.) Two previously reserved f32 components
carry 8 bytes of values per uniform with no additional texture traffic. No hardware bandwidth counters were
sampled. Filtering evaluates two sets of lobes and budgets. Toggling it
does not rebuild visibility. The synthetic error metrics above apply to
linear material outputs only. The frame test checks the actual Studio
renderer for cost, repeatability and fallback.
