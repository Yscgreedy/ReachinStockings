# 参考坐标诊断

用导出的配方检查投影坐标。松弛态几何需要独立的参考面。

Run the opt-in diagnostic on an exported recipe (or another supported local stocking recipe):

```sh
cargo run --release -p reachin-export --example reference_chart -- path/to/recipe.rsk.json
```

The command writes JSON to standard output only. It uses the selected body, industrial reference and fit basis, and regenerates the same **static LOD0 bind shape** as the engineering export; it does not apply the preview pose or run dynamic simulation. For a recipe requiring an external body, provide its body path in the local recipe, using the same current working directory as the exporter for relative paths.

(J) is the ratio of deformed triangle area to projected relaxed UV triangle area. The report separates raw face samples from the seam-aware smoothed vertex metric. Fractions and quantiles count only valid samples; empty denominators return null. Face fractions weighted by worn area help distinguish a highly tessellated patch from one affecting a large part of the garment. The bands are approximate ranges in the normalized longitudinal chart coordinate (s); faces use their centroid, vertices their own (s). They are not anatomy masks, and the uppermost band includes (s=1). Quantiles use the sample at `floor(q × (n−1))`.

The reported optical proxy limits (0.75 to 2.8) are the range used to clamp area stretch in the current optical code. The report counts samples strictly outside that range before clamping. This is not the fraction of pixels clipped in a particular render: the camera, shading branches, interpolated metrics, weave and simulation state may differ. Invalid reference UV triangles and invalid deformed triangles are counted separately rather than assigned zero stretch.

A projected cylinder chart is not a measured relaxed garment pattern. Extreme values around a toe cap, floor, crotch or pelvis can reflect projection distortion or tube sizing as well as stretch. Projected triangle areas can overlap and do not measure cloth area or mass. Use the numbers to find regions worth inspecting, not to increase the clamp or retune yarn parameters.

## Explicit geometric source-address artifact V1

`export-source-address` checks an **authored secondary optical-address chart**
on the exact neutral closed-pair LOD0 source. It does not author a knitting
pattern, bake a material, modify a GLB, or apply a Blender/UE graph. In
particular, the old periodic pattern/material UV is unchanged. A geometric
sampling parameterization is not a relaxed textile chart: a later consumer
must still supply valid material-reference dimensions and compute metrics in
the material coordinates, never interpret address-chart distortion as strain.

```sh
# Retain the neutral source identity and original face/corner mapping.
reachin-cli export-charted-pair --recipe neutral-lod0.rsk.json --out charted
# Supply an explicit source-bound map (authoring is deliberately external).
reachin-cli export-source-address --recipe charted/recipe.rsk.json \
    --map authored-address-map.json --out verified-address
```

The same neutral bundled CC0 plain-sheer closed-pantyhose, LOD0-only, no shape,
display scene, legacy decoration or layer constraints as the charted-pair
export apply. A V1 map has exactly these fields:

- `schema`: `reachin-source-address-map.v1`.
- `source`: the six exact fields `body`, `resolved_recipe_sha256`,
  `raw_vertex_sha256`, `raw_index_sha256`, `body_vertices_sha256` and
  `body_indices_sha256` from the matching charted-pair source receipt. The
  actual neutral geometry is regenerated and all six values must match.
  These are exact byte hashes, not a claim that floating geometry generation
  is bitwise portable across platforms. A map authored for a different
  regenerated source is stale and must be refused, even if its topology is
  numerically similar. The bundled integration test verifies the golden
  ordered source topology and body ID, then explicitly reauthors the fixture's
  source identity from the pinned source generated on that test platform
  before validation. The production command never rewrites or silently
  rebinds the supplied map. Ordinals identify raw generated garment faces,
  not arbitrary host body faces or persistent IDs across remeshing.
- `charts`: 1–16 records in strictly increasing unique `id` order
  (lowercase letters, decimal digits, underscore/hyphen; max 64 bytes).
  Each record contains `id`, `resolution` (256, 512 or 1024 square),
  `uv_q24` (ordered integer coordinate pairs in [0, 2²⁴]²), and `faces`
  (records of seven unsigned integers
  `[raw_face_ordinal, raw_corner_0, raw_corner_1, raw_corner_2,
  chart_corner_0, chart_corner_1, chart_corner_2]`). The faces are in strictly
  increasing raw ordinal order. UV2 coordinates are fixed point with a
  2²⁴ denominator, exactly representable in binary32. Chart IDs are distinct
  **address-tile identities**, not new physical `PatchChart` owner kinds.
- `seams`: strictly ordered unique pairs of increasing canonical raw
  representative vertex IDs. They must equal all two-face physical edges
  where the chart ID or either chart-vertex endpoint changes. An exact
  coordinate copy is grouped only when neutral normals, weights, joint IDs,
  stretch, longitudinal parameter and pattern V agree, and pattern U is a
  periodic integer copy (within its explicit f32 addition rounding tolerance).
  The representative is the lowest raw ID in that group. This is a frozen
  neutral identity contract, not permission to proximity-weld a posed mesh.

The validator admits only connected triangulated disks with one simple
boundary, one connected edge-link path per boundary vertex or cycle per
interior vertex, and consistent positive Q24 triangle orientation. Exact integer
separating-axis/contact tests reject interior overlap or even a foreign
boundary touch: adjacent triangles may share only their declared identical
chart corner/edge. Every original source face is bound exactly once in its
original corner order. Every face has a unique rational interior inverse
witness and at least one uniquely owned texel centre at the chart's declared
resolution; sampled barycentrics reconstruct that centre exactly with integer
arithmetic. Separate chart IDs allow local coordinate reuse but no alias
within a tile. An unsampled face, incorrect seam, unsupported source, stale
digest or bound violation is an error, not a hidden extrapolation or a
different atlas. The reader caps maps at 4 MiB, total faces at 32,768, total
texels at 8,388,608, pair visits at 4,000,000 and raster bounding-box visits
at 32,000,000.

The new directory contains only the resolved `recipe.rsk.json`, byte-exact
retained `address-map.json`, and deterministic
`address-receipt.json`. The receipt records source copy groups, original
pattern UV array and f32 hash, verified seams, per-chart rational inverse
and sample counts, texel owner hash and geometric condition number quantiles
(including the count above 100). Existing paths are never overwritten;
validation happens before directory reservation. Ordinary disk errors after
reservation can leave a partial *new* directory.

The bundled [public Generic-address fixture](../validation/source-address-v1/generic-neutral-address-map.json)
uses the MIST validation recipe, Generic mannequin, neutral LOD0,
macro 256/micro 64, with independently authored secondary address tiles on
all 7,096 source faces. It verifies 2,526,778 unique centre addresses within
3,276,800 allocated texels (two 256 tiles and three 1024 tiles) and all
original pattern-UV corners. The wider forefoot and shared transition address
charts are not anatomical, manufacturing or measured rest patterns. This
fixture has some one-centre triangles and severe geometric toe condition
(>5,300 maximum); neither centre coverage nor the address certificate proves
mip/filtering quality, physical strain, posed compatibility or a host-native
material response. No rho/physical metric is inferred from UV2. A later
material delivery must explicitly bind a separate address UV and define
padding/filtering and valid material-reference semantics. The historical
recipe/export/default ABI remains unchanged.
