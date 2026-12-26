# Forefoot gap baseline and diagnostic (#118A)

This diagnostic records geometry of the **current envelope**, not a corrected
toe box. It does not change the solver, materials, LODs, or a user's meshes.
Separation is not material thickness; proximity is not pressure or comfort.

## Reproduce neutral inputs and observations

From a checkout with the Rust toolchain and a standard Python 3 interpreter:

```sh
cargo run --locked --release -p reachin-geometry --example toe_gap_inputs -- /tmp/reachin-toe-gap
python3 tools/toe_gap_diagnostic.py \
  --body /tmp/reachin-toe-gap/standard/body.obj \
  --stocking /tmp/reachin-toe-gap/standard/stocking-lod0.obj \
  --regions /tmp/reachin-toe-gap/standard/regions.json \
  --samples 512 --near-mm 2 --output /tmp/reachin-toe-gap/standard-lod0.json
python3 -m unittest discover -s tools -p test_toe_gap_diagnostic.py -v
```

The exporter snapshots the bundled standard, generic, and athletic CC0
mannequins, with the raw neutral (unskinned) geometry of closed-toe pantyhose,
`s_end=.90`, and `thigh_squish=0`. It dumps the effective authored recipe,
unaltered reference body, and each of the three generated stocking LODs. It
never overwrites an existing output directory. Preserve the checkout commit and
SHA-256 of the recipe, raw fixtures, and region manifest with a replay. The
analyzer always computes the three input hashes from actual bytes; add
`--body-sha256`, `--stocking-sha256`, and `--regions-sha256` to require specific
snapshot hashes. It does not infer a build commit from a file hash.

The analyzer accepts triangle-only OBJ with metre-space positions and positive,
1-based position-only indices. Input meshes must be registered in the same
coordinate frame; no auto-alignment, rescaling, or repair is attempted. The
optional `dorsal_probes` field in a region manifest contains objects such as
`{"name":"labelled_gap","x_m":0.10,"z_m":0.17}`. At those author-chosen locations
it reports the uppermost intersection along Y separately for each shell. A
missing intersection is `null`. Use these section probes on registered
forefoot geometry, not as anatomical detection or an inter-toe cap constraint.

## Two measurement tracks

- **Historical:** nearest point on the full body for each unweighted,
  whole-face stocking centroid. Each neutral band starts 1 mm ahead of the
  legacy 66%-of-foot-length cut. The original global X side and low Y band
  restrict forefoot faces. This is a legacy ROI, not a physical partition.
  The forward tip difference uses the greatest Z vertex of each selected
  face set; it is not a longitudinal thickness.
- **Area-stratified:** choose equally weighted area strata, then sample
  deterministic interior barycentrics. Independently measure stocking-to-body
  and body-to-stocking with nearest triangles on the **whole** target surface.
  Only complete faces strictly inside each authored region are sampled; no
  boundary clipping. Compare at the same sample count and region definition.
  Near fraction is unsigned and uses an explicitly reported threshold; 2 mm is
  a descriptive engineering readout, not a fit acceptance limit.

A nondegenerate, closed, consistently directed edge topology after exact
position welding is a prerequisite for attempting sign. Three deterministic
oblique parity rays must agree, and edge hits/ambiguous coincident hits are
reported as unknown. Distances remain unsigned when that prerequisite fails.
An exactly open waistband, for example, means signed body-to-stocking
classification cannot be assumed. Both a count of classified samples and an
unknown breakdown accompany signed summaries. Negative **stocking-to-body**
distance means the sampled point lies inside the target by this test.
A negative **reverse** sample only means the body point is inside the
stocking; that is not penetration. The test is discrete and conservative
about uncertainty, not proof of disjoint surfaces, clean topology, no
self-intersection, or continuous pose clearance.

## Observations recovered from the prior native baseline

The cloud replay used the prior actual ABI build at
`68b7bada5030e672b54ae138c9aab4556ffdcbbd`, library SHA-256
`59b0b20a2cfc7bc4862e289eb5d6780a7cb1fae3494015363de9aedb75e5bf9e`.
The geometry and body crates and the recipe/tension/industrial source are
byte-identical to the inspected source `3d219beebbdf1b08b34a07799919eaddd578342e`;
this was checked with `git diff --quiet` over those paths. The body side of the
replay used the original bundled CC0 OBJ fan triangulation and reproduced
canonical f32 recentering. The stocking side used real native ABI prepared
positions and indices (possibly split at tangent seams), not the new raw
generator entry point. The replay used neutral geometry controls above,
the existing approved `validation/asset-v1/black.rsk.json` nominal-tension
fixture with those controls applied, and minimized bake options. These are
**historical observations**, not a newly frozen mesh baseline or acceptance
threshold. The executor restarted before all per-mesh artifacts could be
preserved. Only rows already observed in tool output are included here:

| CC0 | LOD | Sock triangles | Left centroid p50 / p95 mm | Right centroid p50 / p95 mm | Forward tip L / R mm |
|---|---:|---:|---:|---:|---:|
| standard | 0 | 6390 | 5.028 / 9.128 | 5.037 / 9.224 | 4.089 / 4.092 |
| standard | 1 | 3834 | 4.415 / 7.788 | 4.472 / 7.434 | 4.089 / 4.092 |
| standard | 2 | 3356 | 4.391 / 7.547 | 4.472 / 7.476 | 4.089 / 4.092 |
| generic | 0 | 6736 | 4.709 / 8.677 | 4.687 / 9.165 | 4.026 / 4.002 |
| generic | 1 | 4042 | 4.008 / 7.169 | 3.882 / 7.012 | 4.026 / 4.026 |

The portable tests distinguish an inflated envelope, a buried closed shell
with no surface crossing, a continuous bridge sagging into a deliberate
inter-toe slot, and the unchanged neighboring section. They additionally
exercise unequal-face-area sampling, seam copies and unknown sign on an open
target, empty-region policy, analytic nearest distances, and input SHA and
no-overwrite behavior.

The Rust raw snapshot example is staged, not yet compiled or run in this cloud
session. Complete #118 separately with exact fresh raw fixtures, athlete
readback, #117 anatomical subregions, contour/section visualization, and
A-pose/seated/crossed/heel measurements; preserve the existing native
toe-envelope intersection checks. No shoe liner or measured material
calibration is included in #118A.
