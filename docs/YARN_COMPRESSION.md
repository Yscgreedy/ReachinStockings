# Constrained yarn coupons (#148)

Use reachin_geometry::yarn::compression::solve for a finite straight
swatch or a single loop. The original analytic swatch remains the default.
Inspect the immutable core-then-cover strand slice with `strands()` and
copy the reported metrics (including next slip history) with `metrics()`.
The geometry, layer weights and visibility phase belong to the same solve.
A failed solve returns Err without updating history; nonfinite or degenerate
radii, reference volumes and output metrics are rejected. Call swatch with a
valid geometry and the last valid stretch for a low-cost fallback. No
garment solve, production shader or automatic pressure estimate is enabled.

## Coordinates and loading

- Reference mm run along the drafted spine. Use the industrial core draft
  once in Bundle. The audit uses industrial-v1 with 17 dtex PU at draft 3,
  20 D PA66 Z 1800 turns/m and 7 or 24 filaments. The nominal input cover
  mass is held fixed. The helical feed differs between counts. The straight
  length is 5 mm and the loop length is 1.8 mm.
- For #20 use axial_extension with relaxed stitch tangent d normalized in
  physical U,V coordinates. Square extension is dᵀ FᵀF d with diagonal
  hoop² and axial² and off-diagonal hoop × axial × shear. Use one local
  extension per coupon (0.75–2.75). The in-plane metric alone cannot
  recover thickness confinement or tangential loading. Supply compression,
  relative end drive, friction scale and previous slip separately.
- Compression c is prescribed fractional closure of the full symmetric
  envelope around the stretched spine (0–0.4). Plates follow the local
  binormal. Lateral expansion is free. No contact pressure is inferred.

## Three mechanisms

1. Section flattening uses common ellipse aspect a = 1 − 0.75c. Scale local
   lateral and normal coordinates by 1/√a and √a. This preserves area.
2. Repack in the inverse-scaled section where the ellipses become circles.
   Alternate plate clips and pair separation up to 512 sweeps at each
   station. Hold the core fixed and split cover pair corrections equally.
   Recompute each radius from its original volume and new polyline length,
   repeating up to 12 passes with a 1e-8 mm radius tolerance. Volume means
   ellipse area times arc length, independent of the octagonal drawing mesh.
   Reject residual plate or transformed disk errors above 1e-4 mm or
   relative volume error above 1e-9. Reordering RMS is the cover center
   correction relative to pure flattening at the same phase.
3. Axial slip is one shared cover displacement relative to the core. Clamp
   previous slip into [pull − friction_mm × c, pull + friction_mm × c].
   This rate-independent spring and dry slider approximation advances
   material coordinates along each helix. Both pull and history are in
   reference mm within ±1. Friction_mm ranges from 0 to 1 and represents
   a displacement threshold, not a measured Coulomb coefficient. At zero
   compression the cover follows the imposed drive. The test cycle at
   c=0.16 and friction_mm=0.15 gives 0.056 mm slip for 0.08 mm drive,
   retains 0.024 mm when drive returns to zero and resets on unloading.

Station contact does not certify 3D swept-tube clearance. Visibility uses
the actual displaced polylines with rings normal to each filament, whereas
contact uses the spine frame. No strand-specific axial slip, independent
DCY layer drift, plasticity, bending equilibrium, time integration or
neighbouring loops. Cap the solve at 64 covers' individual filaments and
62500 total stations. Coherent SCY/DCY only. Results below cover SCY.
Coefficients and drive histories are synthetic pending #19.

## Reproduction and observations

```sh
cargo test --locked --release -p reachin-geometry --lib yarn::
cargo run --locked --release -p reachin-geometry --example yarn_compression > cycle.csv
```

[84 samples](../validation/yarn-compression-v1/cycle.csv) span straight
(loop_mm=0) and loop, two counts, three resolutions and seven load states.
Refinement multiplies the default 64 segments/turn and 384 loop minimum.
Ratio uses mean width divided by mean thickness. Fill is mean filament
area divided by the local bounding box area at each station. Tilt is
cover-denier-weighted RMS acute chord angle to the spine in degrees.
Joint fractions use #144, light (0,0.6,0.8), view +Z, 4096 samples per
strand. Base 7 face selection avoids locking base 2 to repeated 16-face
rings under doubling. Aperture integration and the original #144 query
are unchanged.

At 4× resolution and stretch 1, closing the envelope by 16% raised the
straight 7F ratio from 1.0002 to 1.1910 and 24F from 1.0001 to 1.1623.
Repacking RMS was 0.002004 and 0.000968 mm respectively. The maximum
transformed overlap was 5.75e-8 mm, plate error 5.01e-8 mm and relative
volume error below 7e-16 across the cycle.

| Max absolute change over matching states | 1× to 2× | 2× to 4× |
|---|---:|---:|
| Ratio | 0.001534 | 0.001006 |
| Fill | 0.000972 | 0.000862 |
| RMS angle (deg) | 0.18703 | 0.07346 |
| Core joint | 0.01294 | 0.00806 |
| Cover joint | 0.00252 | 0.00552 |
| Straight-through aperture | 0.00098 | 0.00098 |

Visibility includes finite-sampling noise. The cover statistic does not
converge monotonically. Avoid interpreting changes of that scale as
physically resolved optical differences.
