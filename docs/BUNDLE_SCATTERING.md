# Layered filament experiment (#146)

Start Studio with REACHIN_BUNDLE_SCATTERING=1 to opt in. Unset for the
original rendering. The renderer also exposes set_bundle_scattering(bool).
Only the measured-geometry photoreal filament path changes. Unsupported
recipes and failed coupon construction keep the original shader path.
GGX, fuzz, softboxes, coat, accessories and host exports remain unchanged.

## CPU reference

For a straight local yarn, query yarn::visibility::Reference at the required
stretch, phase and outward light and view rays. Use reachin_gpu::bundle::modes
with the same Bundle and Record. Pass its full vector to
reachin_textile::optics::bundle::sample with the #62 Filament and matching
rays in T,B,N coordinates (+X yarn at axis_rad zero). This uses #143 signed
helical inclinations unrolled in the tangent plane. It does not reconstruct
the 3D azimuth of individual highlights. The common material is synthetic.

- Split covered mass by the core fraction of observed first hits. Apportion
  the remainder by #143 input denier per filament. Direct holes are exactly
  1 − coverage. Never multiply by the sample bounding rectangle coverage.
- For each atom, use #62 dielectric entry, two-interface Beer transmission
  and one internal return. Scale optical depth along ray d by
  min(4, 1/sqrt(1−(axis·d)²)). This bounded chord proxy is a modeling choice.
  Reflection escape is joint/incoming. Transmission escape uses outgoing
  divided by front-facing fraction as an exit proxy. Zero support gives zero.
  The latter does not trace refracted rays through neighbouring filaments.
- Sum weighted escaped budgets. Charge absorption, blocking and omitted
  higher-order scattering to residual. The angular channel uses the incident
  reflection budget times the truncated cylinder lobe including N·L.
  Do not add that density to the view budget. Inputs use #62 unit front
  rays, finite tilt, unit-interval escape factors, mass sum within 1e-4 and
  IOR 1 to 10. Studio uses conditional specular with surface_cover once.
  The CPU and compute coupons instead include coverage directly.

## Preview approximation

One axial core and one mean tilt per cover. A 96-byte uniform caches a
straight coupon at stretch 1 and phase zero. Build five visibility records
with 512 samples per strand, normal plus symmetric ±30° and ±60° along
and across the yarn. Interpolate R escape in projected half-difference
length and squared transverse fraction. Clamp outside the last node.
Use the mirrored view for the view budget and each actual light for the
direct lobe. Freeze T escape and core share at normal view. The rest of
Studio still applies local coverage, tension, roughness, dye and lighting.
Rebuild synchronously on industrial edits or toggles. This can stall the
first frame. No persistent recipe or ABI changes.

## Reproduce

```powershell
$env:REACHIN_REQUIRE_TEST_GPU="1"
$env:REACHIN_BUNDLE_PAIR="$PWD/target/bundle146.png"
cargo test --locked --release -p reachin-gpu --lib bundle_tests -- --nocapture --test-threads=1
cargo test --locked --release -p reachin-gpu --lib filament_
cargo test --locked --release -p reachin-textile --lib
```

The optional pair shows single axis on the left, layered on the right.
#100 flat coupon material [121,66,0], IOR 1.54, roughness 0.35, #62
spread 0.048. DCY 7F per layer at S 900 / Z 1800 tpm, 8/12 D.

With visibility frozen at L=(0,0.6,0.8), V=+Z to isolate compression,
sweep −89° to +89° by 0.5° in XZ with the other ray at +30°.
Widths count above-half bins. One peak above half maximum in each scan.

| Modes | View peak / width | Light peak / width | Normal-view total T |
|---|---|---|---|
| Legacy single axis | −30° / 15° | −29.5° / 14.5° | 0.76145 |
| All 15 | −30° / 17° | −29.5° / 16.5° | 0.62431 |
| Three | −30° / 16.5° | −29.5° / 16.5° | 0.62431 |

The single-axis control uses the same chord proxy with unit escape.
Peak density fell from 0.05770 to 0.03665 in the view scan. Integrated
reflection (64×128 solid angle bins) was 0.01356 and 0.01237 at 0° and
60° incidence, below respective budgets 0.01716 and 0.03093.

Maximum absolute errors on this fixture only, directional density / total T

- Same frozen visibility, three vs 15 modes, 714 rays — 0.000076 / 0.000099.
- Preview vs per-ray BVH with 1024 samples, 20 rays each at 0°, 45°, 90°
  azimuth — 0.000770 / 0.006001, 0.003271 / 0.008524, 0.002388 / 0.003304.
  Includes sampling and compression differences. The largest discrepancy
  was oblique. Other pitches, stretch and phases need separate evaluation.
- Production WGSL helpers vs CPU preview, 2142 rays — below 2.3e-7 across
  all outputs. RTX 4060 Laptop Vulkan, 512² fixed offscreen repeats exact
  for five frames and after disabling. Observed warm readback averages
  2.17 ms enabled vs 2.21–2.22 ms disabled, too close to infer a speedup.
  First enable including cache build took 198 ms in that run.

No claim of real material fit (#19), full scene parity (#22), footprint
filtering (#145) or distinct optical constants per layer (#147).
