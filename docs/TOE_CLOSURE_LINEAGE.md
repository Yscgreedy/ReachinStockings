# Existing toe closure ridge provenance (#120A, partial)

The conformal toe cap already creates an ordered ridge in
`toe_box::process_single_foot`: the shared medial corner on the last cap ring,
intermediate generated ridge vertices, then the shared lateral corner. Both
arc strips are stitched to it. Only the intermediate generated vertices use
`s_param=0`; the shared endpoints do not. #50 craft-region weights and signed
UV directions remain separate, as does #117's foot-local landmark diagnostic.
A scalar/position match alone cannot recover this chain.

This optional diagnostic is not a sewing pattern, a seam thickness, pressure,
a measured anatomical path, or a deformation proposal. It observes the
existing constructor's actual IDs and preserves its global X side/order
semantics; generic can build an old ridge even when #117 returns an unsupported
distal transition. Do not conflate that with reliable local-frame landmarks.

## Optional API

The existing `generate_stocking_assets_for_body(recipe, body)` signature
and default output are unchanged. Opt in with:

```rust
use reachin_geometry::generate_stocking_assets_with_toe_closure_diagnostic;

let (assets, diagnostic) =
    generate_stocking_assets_with_toe_closure_diagnostic(&recipe, body.as_ref());
```

The additional structured report captures only successful actual constructor
ridges and their raw generated LOD0/1/2 vertex domains. It has explicit
unsupported procedural-apex, skipped coverage, no captured ridge, and
observed ridge statuses. The last does not mean a complete seam survived.
Attempted sides without a returned ridge are listed. Open toe and clipped
partial-coverage paths retain their original behavior; an observed pre-cut
ridge with missing points does not become a complete retained seam.

- The pre-cut wrapped vertex IDs are only valid for this invocation, not
  identities across changed recipes, independent rebuilds, meshes or poses.
  Check simple ordered source IDs and actual source-ring edge coverage after
  both sides are constructed.
- The existing clipping pass keys destination vertices by original corner with
  UV-wrap boolean or boundary intersection. The optional trace records those
  keys when the actual destination is created. Two UV copies can retain the
  same source ID; boundary interpolation never masquerades as an original
  endpoint. No welding by position, UV or `s_param`.
- Existing decimation records the exact source's surviving destination or
  its collapse-to-root destination from the actual replay and compaction.
  Collapsed aliases are **not** exact source copies and are not seam
  replacements. A clipped-out/unused source has no LOD0 copies; a later lost
  copy has a missing count. No closest-point reconstruction.
- For each LOD distinguish edge coverage (each original adjacent pair has an
  actual edge between some of its exact copies) from a *single* continuous
  ordered index-domain path (one connected sequence through exact copies).
  UV-copy splits can retain all physical-provenance edges yet lack a single
  chart-index chain; never choose arbitrary coincident copies to join it.
  `exact_vertices`, `collapsed_to`, and `lod0_uv_wrapped_copy_count` report
  the actual alternatives. The diagnostic does not add or move vertices.
- Existing contact solving and smooth-normal recomputation do not reorder
  indices; skin pose transforms positions with existing weights and retains
  identity, not geometry clearance. This report is raw generated mesh
  provenance, not independent posed/enclosure validation.

## Measured actual bundled geometry

```sh
cargo test --locked -p reachin-geometry --lib toe_closure -j1 -- \
  --test-threads=1 --nocapture
```

Real closed pantyhose s_end=.90, thigh_squish=0 (Recipe::default with these
explicit controls) on all three bundled CC0 models. The observed and ordinary
calls have bit-identical vertex streams including normals/UV/tangent/skin,
identical triangles/quads/morph deltas, raw LOD0/1/2 and preview body.
The tests also compare actual open-toe LOD0, verify missing ancestry for a
partially clipped constructor ridge and exact nonzero-s_param shared endpoints,
and check explicit cut crossings, duplicate identities, conflicting corner
provenance and source-edge adjacency. This is parity between optional and
ordinary paths in this build, not a full packaged-render regression.

| Body / legacy side | Source ridge points | LOD0 exact source points / copy vertices | LOD0 exact adjacent pairs | LOD0 single index chain | LOD1 and LOD2 exact points | LOD1/2 collapsed destinations |
| --- | ---: | ---: | ---: | --- | ---: | ---: |
| standard +X | 36 | 36 / 37 | 35 | yes | 34 | 2 |
| standard -X | 37 | 37 / 38 | 36 | no | 36 | 1 |
| generic +X | 37 | 37 / 38 | 36 | no | 36 | 1 |
| generic -X | 36 | 36 / 37 | 35 | yes | 35 | 1 |
| athletic +X | 36 | 36 / 37 | 35 | yes | 34 | 2 |
| athletic -X | 37 | 37 / 38 | 36 | no | 36 | 1 |

All six raw source chains exist, all LOD0 original points have exact
destinations, and one additional copy occurs per side. Only three of six
LOD0 index-domain paths are uninterrupted. Each lower LOD loses one or two
original points into collapsed roots and has **no** complete exact ordered
index chain. The current policy pins many s-boundary/UV vertices but doesn't
pin the full ridge including endpoints. A future #120 geometry feature
cannot assume the existing lower LOD mesh retains that seam. It must explicitly
transport or preserve its ordered provenance; this patch deliberately does
not change decimation or pinning.

## Export/pose continuation and unresolved #120

`reachin-export::tangent_domains::split_with_report` uses the same corner
order and splits per source vertex and base/released tangent domain. For such
a confirmed corner-order-preserving pass the provided
`toe_closure::copies_from_preserved_corner_order` maps the exact source index
to all destination copies and rejects a destination claimed by conflicting
source indices. This pure helper does not infer corner correspondence for
reordered faces, subdivision, missing ancestry, or coincident positions.
The caller must establish actual corner order; matching lengths alone is
insufficient. No GLB/export/ABI calls use the helper yet, and native prepared
tangent-domain or posed output has not been tested in this change.

#127 render subdivision has explicit dyadic source-triangle/barycentric
references: a future export-side seam path must trace the relevant **ordered
edges** and their generated samples, preserving chart copies rather than
assuming identical corner counts. Likewise a separately generated released/
squished endpoint needs its own verified ordered identity/mesh correspondence,
not inference from position. Pose and independently rebuilt mesh identity must
be distinguished.

Before introducing geometric height, derive explicit optional seam styles
and units/transition widths, independent from #50 optical density/normal
details. Preserve current baseline material and geometry, avoid double
displacement, map the path through real export/host and LOD domains, then
require #119/#118 collision/enclosure, normal/UV/skin/material correctness on
neutral and bent/highheel poses. #19 owns measured textile dimensions.
No seam mesh or material displacement is added here; #120 remains open.
