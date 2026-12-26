# Covered filament directions v1 (#143)

Use `covered::directions::Directions::new(&bundle)` once per helical recipe.
The legacy 9 × 4 f32 Table remains the default. Plain and ACY return None.
ACY has radial nip excursions and no persistent handed helix. Its existing RMS
approximation stays in Table. No GPU binding, host or ABI change.

## Local frame and measure

Take X along the oriented loop spine, Y along sheet normal cross X, Z along
X cross Y, as in the circular straight swatch. For a #96 double-angle director,
choose a continuous oriented lift along the strand and transport its phase
origin with it. A director alone cannot determine axial phase. A returned
axis and its negative are equivalent. Compare with `axis_error` in radians.
Physical wrap phase has period 2π even though tangent lines have period π.

At reference mm u and axial stretch λ in [0.75, 2.75], the transverse offset
is R(ωu)(y,z)/√λ and axial position is λu. Here ω is signed radians per
reference mm (+Z hand, −S hand), and the packed cross section sets phase
zero. Store the two f32 components of ω(−z,y) per filament. Rotate by ωu,
divide by λ^(3/2), prepend 1 and normalize. Signed tilt is the angle from X
toward positive local azimuth, independent of phase. The two layers always
use the same u, including unequal pitches. Average over a chosen common
window by querying its axial midpoints. Independent phase draws break this
correlation. Numerically, each layer reduces the same origin and local
reference distance against its own represented f64 pitch `pitch(1.)` before
forming a bounded signed angle. `at_from_origin(λ, origin_mm, local_mm)` and
`sample_from_origin(λ, origin_mm, local_mm, q)` keep a short swatch arc separate
from a potentially very large finite origin. If the caller previously added
the two distances and rounded away the local increment, it cannot be recovered.
The period is the represented model pitch, not infinite-precision physical
pitch at arbitrary distances; nonfinite inputs are rejected.

`at(λ,u)` enumerates in swatch order after skipping core 0. Layer IDs start
at 1 and filament IDs restart at 0. Each layer receives its fraction of
total input cover denier, divided equally across its filaments as in moments.
`sample(λ,u,q)` selects one atom by inverse CDF for q in [0,1). Its weight is
the atom probability, so do not apply that probability a second time in a
sample average. The axial core is separate. Visibility (#144), footprint
filtering (#145), optical weighting (#146), bent spine curvature and section
flattening are outside this local model.

## Reproduction

```sh
cargo run --locked --release -p reachin-geometry --example yarn_directions > directions.csv
cargo test --locked --release -p reachin-geometry --example yarn_directions
```

The example emits CSV to stdout and version, size and construction timing to
stderr. The 5 mm industrial-v1 fixture uses SCY Z or DCY S/Z with a 40/60
input denier split. Test 7 or 24 filaments per layer, all combinations of
900 and 1800 turns/m and λ = 0.75, 1, 1.5, 2.75. One series holds total
input cover at 20 D. The second solves for finished 28 D by bisection
including core draft and layer feed, within 1e-9 D.

Integrate every straight swatch chord at uniform reference spacing (64
segments per fastest turn). Compare full axes at segment midpoints. Recover
hand from consecutive offsets and average chord inclinations per filament
(constant for an ideal helix). Within each layer report population SD and
dominant periodic Gaussian KDE peak (3° bandwidth, 0.1° grid). These are
diagnostics only. The representation retains every atom. Gates are 1e-10
absolute layer mass error, 0.013° axis and SD error and 0.101° peak error.

| Control | Layer rows | Max axis error | Max SD error | Max peak delta |
|---|---:|---:|---:|---:|
| Cover 20 D | 80 | 0.011505° | 0.001733° | 0.1° |
| Finished 28 D | 80 | 0.011507° | 0.001751° | 0.1° |

At λ = 1 with 24F per layer and 900/1800 DCY the first series gives
−12.1° and +47.0° peaks at 30.609530 D finished. The second gives −11.7°
and +45.8° with 18.212504 D input cover. The exact cancellation unit test
uses duplicated radii and opposite hands as a synthetic symmetry control.
Real concentric layers generally differ in radius.

On Windows x64 release, 7F/24F SCY occupy 104/240 bytes and DCY 192/464
bytes including handles, excluding allocator overhead. Observed batch
averages were 0.14–0.58 µs per build from an existing Bundle (1001 builds
per case, including temporary drops). Timing is informational. Chord
agreement checks geometry consistency only, without real fiber measurements.
