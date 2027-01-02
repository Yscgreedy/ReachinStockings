# Quadrilateral control extraction and sparse material probes (#422 T1)

This page starts with the isolated T1 CPU diagnostic extracted from historical
[#425](https://github.com/Yscgreedy/ReachinStockings/pull/425) at
`a6c2a59e04af5f5cd6e7a7379a0976d4bf055506`. That original PR was closed after
bounded pieces landed separately. T1 does **not** change the default mesh, UVs,
LODs, rig, solver, rendered image, exports or ABI.

The opt-in C1–C4 garment material atlas and toe pins are now separate from T1
([#466](https://github.com/Yscgreedy/ReachinStockings/pull/466)); the bounded
C5 caller-patch verifier ([#457](https://github.com/Yscgreedy/ReachinStockings/pull/457))
is not an automatic garment-wide locator and does not resolve shared-region
drift. The D1/D2 CPU binding/audit and E1–E5 Studio/GPU preview slices also
landed ([#467](https://github.com/Yscgreedy/ReachinStockings/pull/467),
[#468](https://github.com/Yscgreedy/ReachinStockings/pull/468)), without
changing defaults or certifying complete contact and cross-host rendering.
See [#422](https://github.com/Yscgreedy/ReachinStockings/issues/422) for the remaining scope.

- **A1**: `mesher::quad_probe` compares the two triangle diagonals and the
  independent Q1 bilinear derivative reference at fixed, interior material
  points. The parameterized 24×32 ring fixture for both legs, 4 points per
  cell, must accept exactly 6,144/6,144 samples. The real bundled default crop
  is a triangle-only path, not this ring fixture. The probe records face
  gradients, not vertex averages, pixels or physical cloth accuracy.
- **B1**: `quad_control::extract` retains only explicitly authored cyclic
  quads and their oriented source triangle ordinals, diagonal, chart and
  side. It refuses invalid indices, ambiguous diagonal incidence, domain
  mismatch, irregular/folded material or surface cells and multiple claims;
  unused source triangles remain in source order. No spatial welding,
  inferred quadrangulation, or source mesh mutation.
- **Sparse material field**: `material_field::MaterialField` accepts an
  explicit `StitchChart`, caller-supplied source triangle/quad references
  and exact original vertex order, revalidating a public quad receipt against its immutable extraction source once before binding (including diagonal incidence and source geometry/material UV; posed/render UV remain independent). Where unrelated face-domain declarations are not available it conservatively refuses competing regular geometric claims. It returns position, local derivatives and
  nominal strain at the same requested material address. It does not select
  by nearest position or render UV or invent a reference chart. Ambiguous
  shared edges, missing addresses, stale source controls or invalid surfaces
  are refused. The one triangle-only bundled mesh test has a synthetic,
  expressly declared local chart; this is not garment-wide address coverage.

Run on the pinned repository lockfile:

```sh
cargo test --locked -p reachin-geometry --lib mesher::quad_probe -- --nocapture
cargo test --locked -p reachin-geometry --lib quad_control::tests
cargo test --locked -p reachin-geometry --lib material_field::tests
cargo test --locked -p reachin-geometry
```

These four A1, six B1, five original sparse tests and two stale-source regressions are diagnostic controls, not a
claim of an improved appearance or a chosen production diagonal. Later A2
and B2–B7 CPU probes are described below. Real bundled crop authored-diagonal
correspondence, raster/texel and pixel response remain outside the A2 proof;
C–E garment-wide mapping, physical contact and host acceptance are not proven
by T1.


## A2 subset: production vertex aggregate vs face gradient

The test-only companion `parametric_ring_vertex_aggregate_vs_face_gradient_report`
uses the same fixed 24×32 dual-leg ring and 6,144 interior material addresses
as A1. It requires the exact original AC index stream and constructs BD
over the same entire set of authored cells, keeping source vertices, UVs,
seam copies and reference scale unchanged. Both streams must have valid
triangles under unit and recipe metrics. It calls the actual production
`strain::vertex_metrics` area-weighted aggregation on each whole stream
and interpolates those vertex values using the enclosing triangle's
barycentric weights and the same unit conversion as `RestField`.
It reports point-equally-weighted mean absolute four-channel differences:
face AC–BD, vertex AC–BD, vertex–face per split, and vertex–Q1 per split.
The analytic affine and non-affine controls check the aggregate samples,
and invalid/extra triangles or diagonal-ambiguous points are refused.

The default bundled crop witness explicitly reports its actual source
triangles outside the authored-diagonal correspondence scope; it does not
invent pairings. This subset is neither a raster/texel (overlap averaging,
coverage or fallback), image/pixel, cross-resolution, nor posed comparison.
No production algorithm or default is changed; A2 remains partial.

### Posed and cross-resolution A2 probes

Additional test-only probes in `mesher::quad_probe` extend the same parametric
ring builder and whole-mesh AC/BD `strain::vertex_metrics` pipeline without
changing any production algorithm or default:

- **`posed_parametric_ring_vertex_aggregate_report`**: deforms the fixed 24×32
  dual-leg ring via `reachin_body::evaluate_pose` and linear-blend skinning
  (`skin_palette::{palette_mat4s, skin_point}`) using the generated vertices'
  joints and weights, while keeping UVs, seam copies, connectivity, and the
  reference scale fixed. Checks all 6,144 interior material addresses for
  `APose` (near-identity bind-pose control, `max_disp < 1e-4 m`), `WalkStride`
  (`max_disp ≈ 0.272 m`), and `Seated` (`max_disp ≈ 0.354 m`), reporting finite
  face AC–BD, vertex AC–BD, vertex–face, and vertex–Q1 four-channel mean
  absolute differences plus non-zero Q1 deformation deltas relative to rest for
  the bent poses.
- **`cross_resolution_parametric_ring_vertex_aggregate_report`**: evaluates the
  same body range (`s ∈ [0.25, 0.65]`) at 12×16 (1,536 points), 24×32 (6,144
  points), and 48×64 (24,576 points) dual-leg cells with 4 fixed interior
  points per cell. All declared points pass with finite metrics. On this
  fixture, hoop and shear face AC–BD spreads decrease with refinement while
  axial vertex–face and vertex–Q1 spreads grow sharply at 48×64 (no global
  diagonal winner is claimed).
- **`posed_degenerate_triangle_is_rejected`**: confirms that collapsing posed
  triangle vertices (or zeroing all posed positions) is explicitly rejected by
  both `split_vertex_fields` and `probe` rather than emitting NaN/Inf.

**Honest scope limits**: these probes remain CPU geometric/aggregate
diagnostics on the explicit parametric ring fixture. They do **not** simulate
rasterization, texel overlap/coverage, mip/shader filtering, pixel differences,
or authored-diagonal correspondence on the default bundled triangle-only crop.
A2 remains partial.

## B2–B7: Opt-in regular shaft/cuff control mesh, transitions, Q1 evaluation, fallback, OBJ roundtrip, and audit

The sibling modules under `crates/reachin-geometry/src/quad_control/` extend
B1 without changing any default production mesh generation, LODs, GLB/OBJ
export defaults, C ABI, Studio runtime, `Cargo.lock`, or frozen `validation/`
baselines:

- **B2 (`builder.rs`)**: `build_control_mesh` / `build_control_mesh_for_body`
  generates an opt-in regular quadrilateral control mesh prioritizing `Shaft`
  (`CHART_CALF`, `CHART_KNEE`, `CHART_SHAFT`) and `Cuff` (`CHART_CUFF`) zones.
  `ToeCap`, `Foot`, `Heel`, `Ankle`, pantyhose `Waist`, `CutBoundary`, and
  `Transition` strips remain triangular. Corner order, backing source triangles,
  `FaceDomain`, and distinct UV `SeamPair` records are preserved explicitly
  without spatial welding. Every build is certified through B1
  `quad_control::extract`.
- **B3 (`builder.rs`)**: When `lower_segments`, `shaft_segments`, and
  `cuff_segments` differ, an exact 2-pointer integer monotone strip
  triangulation connects adjacent rings on both Left and Right legs without
  T-junctions or cross-seam pairing (`lower + shaft` and `shaft + cuff`
  triangles per leg).
- **B4 (`eval.rs`)**: `eval_quad_q1`, `invert_quad_uv` (exact affine fast path
  plus damped Newton-Raphson for curved/trapezoidal UVs), `eval_quad_q1_at_uv`,
  and `eval_triangle_strain` evaluate position, normal, material derivatives,
  and 4-channel strain directly in double precision. `control_vertex_metrics`
  aggregates area-weighted corner Q1 unit-UV strain on control quads and
  triangle strain on remaining faces, invariant to backing AC/BD triangulation
  flips. `compare_quad_vs_triangle_splits` reports per-zone interior sample
  differences across rest and posed buffers.
- **B5 (`builder.rs`)**: `validate_quad_quality` checks finiteness, UV-seam
  non-crossing, B1 3D/UV regularity, edge aspect ratio, corner interior sine,
  and backing-triangle planarity dihedral cosine. `demote_anomalous_quads`
  demotes any failing cell back to its original triangles while recording an
  explicit `FallbackReason` and `FallbackEvent`.
- **B6 (`crates/reachin-export/src/obj/control_roundtrip_tests.rs`)**:
  Roundtrip tests export generated mixed-resolution shaft+cuff control meshes
  through both legacy 6-decimal `build_obj` and exact-f32 `build_refined_obj`,
  verify polygon counts, stream accuracy, seam separation, winding/normal
  agreement, and B1 re-extraction, and validate demoted fallback cells stay
  triangular.
- **B7 (`audit.rs` + `tangent_domains::corner_tangents`)**:
  `audit_control_mesh` checks finiteness, unit/orthogonal frames, handedness,
  normalized skin weights, outward quad/triangle winding, quad corner
  regularity, UV derivative alignment, polygon manifoldness, unpaired interior
  edges, and seam-closed opposite half-edge pairing. Export tests also validate
  MikkTSpace `corner_tangents` across all bundled CC0 mannequins and cuts.

Run locally on CPU:

```sh
cargo test --locked -p reachin-geometry --lib quad_control::tests
cargo test --locked -p reachin-export --lib obj::
cargo test --locked -p reachin-core -p reachin-body -p reachin-geometry -p reachin-textile -p reachin-export -p reachin-ffi -p reachin-cli
cargo clippy --locked -p reachin-geometry -p reachin-export --all-targets -- -D warnings
```

**Honest scope limits**: B2–B7 evidence here is CPU-only on the opt-in
`build_control_mesh` API. Default production generation, GLB/OBJ export
defaults, ABI, and Studio preview remain unchanged. Blender 5.3 re-export of
the generated mixed control mesh, Unreal Engine import, GPU visual/performance
comparisons, and #422 adoption decisions remain open.

