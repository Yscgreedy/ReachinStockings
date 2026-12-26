# Actual selected CC0 toe-front chart feasibility (#119B, #120 preparation)

#119A's synthetic fixed XY front chart cannot simply be used on a real foot
mesh. This read-only diagnostic asks which portions of the *existing* closed
toe cap admit registered local-forward correspondence with the actual bundled
reference surface. It does not fit a new cap or infer anatomical labels.

## Reproduce

Use the repository's official Rust toolchain (edition 2024), Python 3.11+ and
a locally built CPU-only C ABI library from an identified checkout. The tiny
standalone Rust tool compiles the exact existing #117 module, reads only its
three embedded aligned Y-up/metre CC0 fixtures, and reproduces their importer
positive-index f32 fan/centering convention. It rejects changed scale/orientation
rather than generalizing normalization or accepting external meshes. It creates
fresh canonical reference triangle OBJs and per-side observations.

```sh
rustc --edition=2024 -C opt-level=1 tools/toe_front_frames.rs -o /tmp/toe-front-frames
/tmp/toe-front-frames /tmp/toe-front-fixtures
python tools/toe_front_fixture.py --library /path/to/libreachin_ffi.so \
  --sha256 YOUR_VERIFIED_LIBRARY_SHA256 --build-id YOUR_BUILD_COMMIT \
  --fixtures /tmp/toe-front-fixtures
python tools/toe_front_overlap.py /tmp/toe-front-fixtures/standard
python tools/toe_front_overlap.py /tmp/toe-front-fixtures/athletic
python tools/toe_front_overlap.py /tmp/toe-front-fixtures/generic
python tools/toe_front_overlap.py /tmp/toe-front-fixtures/standard \
  --negative-standard-left-2mm
python -m unittest discover -s tools -p test_toe_front_overlap.py -v
```

Use a new directory and an explicit library SHA; no generated mesh is modified
or overwritten. The ABI snapshot selects each bundled mannequin, unskinned
prepared LOD0 (not a posed scene or raw generator snapshot), closed pantyhose,
s_end=.90, thigh_squish=0, no render triangle budget, no morph/exported LODs.
The recipe is the existing asset-v1 black nominal-tension fixture with these
controls and minimized bake options, not the #118 raw Recipe::default path.
The snapshot stores actual input hashes, SHA of the selected library and
recipe source, and caller-supplied build identity; it does not infer source
commit from the library bytes. The analyzer verifies all input hashes.
Reference and stocking are in the same canonical metre coordinates;
no nearest alignment, scaling or registration is performed.

The replay used the existing ABI library SHA
`6335ee94d5e879bf271b65d34f0ebd683e22adeb3151c8928ec2e1f0335b54db`,
from verified build `ef67532d0b212f4b16a01951ed0846a7c7e9802b` tree
`ee7d0d904febaad07479185e87483e0fed767699` (core same as #127
head `18a3909381962732f406d06342b6b378f842051c`). Comparing relevant
body/core/geometry/export/FFI paths and Cargo.lock with current
`1796814f6e6e036613591a338c08372421fcd616` showed only #125/#126
diagnostic modules/examples and their module registration added. This is
an identified baseline ABI build, **not** a rebuild of current main.

## Mathematical scope

For each #117 observation with nonzero confidence, at least two distal witnesses
and a candidate transition section, project body and stocking triangles onto
the local lateral/up plane. Clip each by that observation's forward section
and an explicit neutral low-body gate (11% of body height); accept only the
selected sagittal side. Keep outward-forward faces with positive projected
area, correcting orientation for left/right handedness. This is a diagnostic
subset, not an anatomical segmentation, complete cap, or whole-body view.

Each non-edge-on original triangle defines an affine forward-height function
over its clipped convex projection. Reject an entire front facet from
correspondence if it overlaps any other front facet of the same mesh in
positive projected area. This is deliberately conservative: a locally unique
portion of an ambiguous facet can still be discarded. Remaining cross-mesh
pairs are clipped into exact overlapping convex polygons with separate affine
functions; evaluate their forward-height *difference* at every polygon vertex.
These extrema bound the entire PL overlap, including nonmatching triangulation
interiors. Also clip the same polygon by the signed difference to measure
negative projected area (strictly below -1e-7 m) and the inclusive near-zero
sign band, including constant-gap polygons exactly at a boundary. Numeric area/sign
thresholds are 1e-12 m² and 1e-7 m, not fit tolerances. Computation is bounded
to 2000 front patches per mesh side.

Only the matched nonambiguous projection is reported. Back-facing or edge-on
facets, low-band/section exclusions, hidden/nonunique forward layers and
unmatched projection remain unassessed. Summed front facet areas count
overlaps before ambiguity exclusion: the denominator is **not** union area,
actual surface area or enclosed volume. This is a directional numerical
certificate of individual projected affine overlaps, not a continuous signed
Euclidean nearest distance, all-ray ordering, garment enclosure, global
self-intersection or physical pressure certificate. In particular, a low
forward difference does not mean contact or fabric thickness. #118 topology
readout is separate; open-top stocking parity cannot establish containment.

## Actual observed neutral LOD0 feasibility

Three bundled body reference meshes are real repository geometry (CC0 authored
mannequins, not measured human subjects); the existing ABI generated 6390,
6736 and 6562 stocking faces for standard, generic and athletic. Prior #117
frame confidences and transition brackets matched the existing standard/
athletic observations; generic has UnsupportedDistalTransition on both
sides and remains unknown. No body vertices are changed.

| Body / side | Body front facets / ambiguous | Unique matched area (mm² projected) | Matched / summed body front area | Min registered gap (mm) | Max registered gap (mm) |
| --- | ---: | ---: | ---: | ---: | ---: |
| standard L | 1177 / 714 | 1171.846 | 43.91% | +0.116 | 48.789 |
| standard R | 1177 / 714 | 1171.943 | 43.91% | +0.645 | 48.630 |
| athletic L | 1180 / 707 | 1188.046 | 44.50% | +0.081 | 48.640 |
| athletic R | 1180 / 707 | 1188.136 | 44.50% | +0.651 | 48.496 |
| generic L/R | not evaluated | unknown | unknown | unknown | unknown |

Zero negative projected area on the matched subsets is **not** zero
penetration for a cap; much of the raw summed front projection is ambiguous
or unassessed. Open stocking boundaries and exact-position export seam copies
are reported. Moreover the direction-based maximum ~49 mm reflects oblique
registered geometry, not the #118 nearest-point gap or an over-inflation
estimate. A single full-front chart is therefore not admissible for these
inputs. Never tighten the current envelope using these distances alone.

Fixture source SHA-256s: standard `382e0bb7be331b40f95e9e203bf219b665accd4a36f9710c3edd354b4d663463`;
generic `e143b4fabfaa48baa9209f6ddbc00a65076097d46d54fdb953b0270a2125040d`;
athletic `e7a4df527fc3711973c9a34876b3b10e25634ef3ca257684297441c605fc8d01`.

Negative control (standard left-side stocking vertices shifted 2 mm in
negative local-forward direction, only in memory): minimum +0.116 →
-1.884 mm on the same matched projection, 28.384 mm² negative projected area.
Ten portable tests cover known constant gap, two incompatible diagonals with
+1 mm at every original input vertex but -9 mm at their shared interior
intersection, ambiguous layers, incomplete/edge contact, mirror winding,
negative area/sign band (including the exact sign-boundary non-double-count
regression), section clipping and invalid/fallback frames.
The diagnostic is not a correction or automatic go/no-go fit gate.

## Next partition and #120 seam prerequisites

1. Use #117 local frames and reference-section/peak witnesses to propose
   small overlapping admissible patches, with explicit contact vs span
   ownership and protected transition. Validate projection uniqueness and
   witness consistency in multiple **local** directions (e.g. dorsum
   +up, sole -up, medial/lateral, tip +forward) and require coordinate/
   direction consistency before calling a patch uniquely registered.
   Do not merge directional gap values into an invented Euclidean measure.
   Record ambiguous/unmatched domains and reject changes there.
2. A real closed toe likely spans non-single-valued surfaces; use a 3D
   collision-aware contact/bridge formulation with preserved transition and
   old SupportHull fallback, not independent snapping of front/deep-toe
   nearest vertices. Test actual #118 sampled signed nearest distributions and
   continuous 3D triangle/edge intersection + enclosure including uncertain
   domains, both sides, moving pose and LOD; retain arbitrary-pose rollback.
3. #120: existing toe ridge explicitly inserts s_param=0 internal vertices
   with a +0.5 mm geometric support extra offset; shared medial/lateral ends
   belong to the final transverse ring and have different params. Current
   prepared snapshots report 268/270/268 zero-param vertices for standard/
   generic/athletic but only 69 distinct exact positions in each **whole**
   stocking: the scalar is not a unique seam path and derivative / tangent
   splits create duplicates. A seam must be identified by actual ordered
   ridge-chain provenance at construction (including endpoints), mapped
   through compaction, LOD transfer, UV splits, tangent prep and skinning,
   then tied to side-local medial→lateral labels. #50 region/direction
   data is craft-weight/UV evidence, not measured thickness or seam geometry.
   First deliver a no-geometry seam descriptor with explicit widths,
   independent optical density and geometric height channels, unchanged
   default exports and stable node/edge mapping; only then opt-in seam
   geometries on #119-approved envelopes. No duplicate material displacement
   or invented measured dimensions. Require real neutral/posed clearance
   and continuity before claiming #120 completion.

This is evidence for partition design and rejection of a full single-chart
solver on present models. #117/#118/#119/#120 stay open; this experiment does
not alter production paths or close any issue.
