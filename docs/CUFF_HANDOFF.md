# Cuff handoff: static diagnostic V1

This is an opt-in, offline inspection tool for issue #49. It does not alter
geometry, exports, the C ABI, or host scenes. It is **not** a measurement of
pressure, thickness, true skin clearance, or soft tissue deformation.

Run from the repository root (output goes to stdout):

    cargo run --locked -q -p reachin-export --example cuff_handoff -- \
      validation/asset-v1/black.rsk.json --compare-neutral > cuff-handoff.json

For caller-provided anatomy, add --mesh path.json with arrays named
positions (XYZ) and triangle_indices (zero-based, three per face).
The recipe's body_input defines those raw axes and units. The tool never opens
a body path from the recipe; only the explicitly supplied mesh file is read.

## How to interpret the report

- Coordinate space is the static bind mesh, right-handed, +Y up, +Z forward,
  +X character-left, meters. For explicit input, the report includes the
  column-major source-to-canonical matrix. Bundled alignment can be present,
  independently of selected body kind, and identifies the embedded basis.
  The optional file's path is never written. UVs are bottom-left, **not** the flipped GLB texture coordinates.
- triangle_indices and vertices are in the prepared static LOD0 render
  domain. Raw source indices come from exact positional, UV, chart, normal,
  stretch and skin checks on the preserved prefix and each triangle corner.
  Copies at tangent splits retain their raw source IDs; seam endpoints with
  distinct UVs are not welded. Consumers must verify topology, positions and
  UV convention before attaching fields to another mesh. The diagnostic does
  not map to body-mesh vertex IDs.
- in_cuff is the geometric chart mask [max(s_start,s_end-welt_height),s_end]
  when the cut has a welt and the width is positive. s is the generator's
  longitudinal chart parameter, not distance in meters. The mask exists even
  when contact is disabled; no-welt cuts have null interval and false mask.
  A valid interval with no sampled vertices reports no_cuff_samples.
- The solver displacement is read from the LOD0 solver result at each cuff
  source vertex, in meters **above the existing mesher envelope**. It is
  neither the normal offset already built into the mesh nor the true gap to
  skin. The per-vertex original envelope offset (including possible
  roll/clearance) is not separately available: null, not zero. A zero
  displacement is a valid solver value when contact status is available.
  Missing/rejected solve, disabled contact and off-cuff samples are null.
- --compare-neutral measures **preview position minus target-neutral position**
  at cuff vertices only. It regenerates the opposite fit basis from the same
  recipe and body. Only matching raw topology, UV, longitudinal chart and skin
  are paired. This geometry difference can include changes in the solver,
  not just analytical squish, and is not a morph or a pressure estimate.
  With accessories, a generation error or incompatible topology, no endpoint
  delta is published. Hosts should not add this to already deformed geometry.
- Generation and mapping errors fail the command; an unavailable optional
  comparison is reported as such without invalidating the primary fit.

Tests:

    cargo test --locked -p reachin-export --test cuff_handoff

For the Blender selected-body fit safeguard and its native, pre-indented-body
negative control, see the [Blender cuff fixture](../plugins/blender/README.md#袜口与已塑形人体49).
