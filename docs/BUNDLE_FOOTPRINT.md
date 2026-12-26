# Pixel filtering of layered scattering (#145)

In Studio set both REACHIN_BUNDLE_SCATTERING=1 and REACHIN_BUNDLE_FILTER=1
before launch. The latter alone has no effect. Both default off. With only
the former, the original [#146 experiment](BUNDLE_SCATTERING.md) remains
available. The filter requires measured chart geometry, photoreal shading,
weave 0 or 1 and a valid helical bundle. Unsupported inputs keep existing
shader fallbacks including the 9×4 table. Static exports, V1 and the
independent artistic glint pass are unchanged.

## Model

This is a known synthetic distribution for testing scale behavior. It uses
the #143 denier-weighted RMS tilt deviation about each #146 cover mean at
unit stretch, 0.044302 and 0.066359 radians on the DCY coupon. Each layer
has two axes at mean ± deviation. The core has zero deviation. Angles use
the same unrolled chart as #146, and reversing the whole director leaves
the optical response invariant. No thinning of the layer masses.

Use #88's periodic product of sines in undeformed stitch coordinates,
equivalently s = (cos(4πy) − cos(4πx))/2. The signed direction pair has
weights (1±s)/2 within each layer. This phase law is synthetic and is
independent of the physical turns per metre. Evaluate the #144-derived
reflection visibility table in each displaced frame before summing the
two contributions. Transmission retains #146's normal-view escape and
direction-dependent chord. Straight-through holes enter once.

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

## Repeat the audit

```powershell
$env:REACHIN_REQUIRE_TEST_GPU="1"
cargo test --locked --release -p reachin-gpu --lib footprint -- --nocapture --test-threads=1
cargo test --locked --release -p reachin-gpu --lib bundle_tests -- --test-threads=1
cargo test --locked --release -p reachin-gpu --lib filament_ -- --test-threads=1
cargo check --locked --release -p reachin-studio
```

The first two commands overlap. The fixed path in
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

## Studio cost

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

The two deviations took 1.32 µs per build over 1000 builds. The 96-byte
visibility table and 1600-byte uniform are unchanged. Two previously
reserved f32 components carry 8 bytes of values per uniform with zero
additional upload or texture traffic. No hardware bandwidth counters were
sampled. Filtering evaluates two sets of lobes and budgets. Toggling it
does not rebuild visibility. The synthetic error metrics above apply to
linear material outputs only. The frame test checks the actual Studio
renderer for cost, repeatability and fallback.
