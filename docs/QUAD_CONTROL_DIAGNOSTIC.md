# Quadrilateral control extraction and sparse material probes (#422 T1)

This is the isolated, opt-in CPU diagnostic subset of the existing Draft #425
at `a6c2a59e04af5f5cd6e7a7379a0976d4bf055506`. It does **not** change the
default mesh, UVs, LODs, rig, solver, rendered image, exports or ABI. The
production garment material-address generator is deliberately absent.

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
claim of an improved appearance or a chosen production diagonal. A2 still
needs production crop/pose/vertex and pixel comparisons; B2–B7 still need
actual control topology, transitions, mixed OBJ roundtrip, winding and
normal/tangent verification. C–E garment-wide mapping, dynamic contact and
cross-LOD rendering/export/host acceptance remain outside T1.
