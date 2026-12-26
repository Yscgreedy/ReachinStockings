# Offline filament visibility v1 (#144)

`reachin_geometry::yarn::visibility::Reference::new(&bundle, loop_mm, stretch, phase_mm)`
builds a reusable triangle BVH. None for loop length selects a straight
swatch. Query with `query(light, view, n)` in swatch coordinates, both vectors
pointing away from the surface. Cache Record by recipe, version, shape,
stretch, common phase offset in reference mm, normalized directions and n.
Indices 0/1/2 denote core, inner or single cover, outer cover. An absent
cover has zero weight and no statistics.

## Measures

- Each filament has n equal-area-distributed samples on its lateral surface.
  Halton base 2 selects a triangle by area and bases 3/5 select barycentrics.
  Trace both rays from the same point. For each direction, clear probability
  plus back-facing or tangent probability plus first blockers by layer sums
  to one. Same-layer hits include self-occlusion. Joint means both rays
  clear on the same sample. No cosine weighting or independence assumption.
- Core statistics are separate. Within each cover, normalize #143 atom
  masses by layer mass. split_cover redistributes an existing dynamic
  budget proportional to layer mass times joint visibility. Keep static
  opacity separate. Zero support returns None. The example calls the
  actual Optics V1 CPU evaluator and checks recomposition to 1e-12.
- For each direction, independently cast n orthographic rays from a tight
  rectangle around projected vertices in the basis returned by glam's
  any_orthonormal_vector and its cross with the direction (second axis
  d × u). Hole plus first hits sums to one. This includes exterior margins
  inside the rectangle. These probabilities depend on the aperture and
  should never scale V1 coverage. Record also reports rectangle area in mm².

Use existing octagonal strand rings with two triangles per side. Both
swatches are finite with open ends, no end discs and no repeated neighbours.
Helical phase advances continuously from a shared offset. For nonzero
reference origins each helical cover reduces that SAME origin using its own
represented f64 pitch before adding the local arc; this preserves winding
even when a large finite origin would otherwise erase millimetre increments.
See YARN_DIRECTIONS.md for the represented-coordinate precision contract.
No artificial reset at the ends. A loop is one translated course segment. End leakage
especially affects axial rays. Hits within 1e-9 mm are excluded. Overlapping
filaments remain in place, with opaque two-sided blockers. This captures
the existing geometric approximation without relaxation, optical transmission
or a periodic cloth solution.

Unsupported ACY/plain, invalid stretches, directions or phase, degenerate
faces, more than 62500 total ring stations or n outside 1..1048576 return
None. Keep legacy shading on failure. No runtime rendering changes.

## Audit

```sh
cargo test --locked --release -p reachin-geometry --lib yarn::
cargo test --locked --release -p reachin-geometry --example yarn_visibility
cargo run --locked --release -p reachin-geometry --example yarn_visibility > visibility.csv
```

See [reference CSV](../validation/yarn-visibility-v1/visibility.csv).
DCY 7F per layer, 8 D S 900 and 12 D Z 1800 turns/m, industrial-v1 core.
Straight 5 mm (CSV loop_mm zero) or 1.8 mm loop, stretch 1/1.5, phases
0/0.137 mm, view +Z, oblique and near-axial lights. All partitions pass
1e-10. Maximum absolute differences across 16 cases and all probability
columns vs the nested 16384 sample run are 0.07501 at 256, 0.01294 at
1024 and 0.00538 or less at 4096. These are sampling differences at fixed
mesh resolution. No bound on geometric bias or physical calibration follows.

For straight, stretch 1, phase 0, light (0,0.6,0.8), inner incoming and
outgoing fractions are 0.15832 and 0.15872. Joint is 0.09179. At 16384
samples the core's incoming blockers are 0.09570 inner and 0.05072 outer.
Analytic tests cover isolated, fully and half shadowed rods, grazing and
opposite directions. SCY tests check a full pitch phase shift.

Windows x64 release observed 24–40 ms build and 168–382 ms per 4096
query. Each result is 456 bytes (29184 bytes for 64 records, excluding
cache keys and temporary BVH). This is a CPU reference for later filtering
and scattering work.
