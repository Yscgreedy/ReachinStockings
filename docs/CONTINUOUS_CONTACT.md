# Linear contact gate (#251)

`reachin_geometry::continuous_contact::certify` checks a complete physical scene.
`try_step` copies proposed endpoints into accepted starts only for a scene-wide
`CertifiedClear`. Both rejection outcomes preserve every input face. A caller
may shorten the proposal and recheck it. Never advance directly to a reported
TOI without a fresh check.

## Inputs and limits

- Supply an initially feasible scene and fixed physical topology. Assign a
  unique primitive within each piece. Map seam copies to the same physical
  vertex within a piece and supply identical paths for them. Coincidence alone
  never creates adjacency. The gate cannot detect omitted input faces.
- Use metres, coordinates within ±100 m, finite one-sided radii
  `0 ≤ hard_m ≤ activation_m ≤ 100` covering the whole interval. Radii add.
  Activation pads the search, while only hard separation gates motion.
  Supply these explicitly; this gate does not read the #249 material model.
  No material law, force, friction, rendering normal or mesher gap enters
  the calculation.
- The path is linear per vertex, including the body. Nonlinear animation
  needs separately bounded subdivision. Passing this gate confers no global
  certificate on #23 or #119 and does not run a garment solver.
- Open cloth uses unsigned separation and a local A-to-B witness. A normal
  is valid only if it separates the faces. At an intersection the reported
  feature distance alone cannot establish clearance. Weights index the
  original corners of each face in the sorted pair. Edge i ends at (i+1)%3.
- Each body piece must be one connected, consistently oriented closed shell.
  Reverse directed edges, face connectivity, a single cyclic face fan at
  each physical vertex and positive signed volume are checked before
  interpreting oriented solid angle. One start probe per connected cloth
  component detects full burial even without BVH candidates.
  A clear sweep prevents a later change of side. Ambiguous sums, open bodies
  and inward or vertex-pinched shells block the step.

## What is proved

The BVH contains both endpoints expanded per face by its activation radius.
Candidate order is lexicographic in piece and primitive IDs. For disjoint
topology, a VT or EE direction must project **all nine** B-minus-A corner
differences beyond the hard distance at both ends. Each difference is linear
in time. At any common time, arbitrary barycentric points have a difference
that is a convex combination of these nine differences. This also handles
large shared translations. A missing separating direction triggers left-first
bisection to depth 12. The first unresolved interval starts at a conservative
lower bound in normalized time. An invalid witness yields `Unknown`, which
dominates the aggregate result.

For a shared vertex, a plane through the moving vertex must strictly separate
the incident rays throughout the interval. For a shared edge, cross the same
directed edge with each opposite offset. A common positive projection of
the first cross product and the negated second excludes same-side overlap.
The three quadratic Bernstein controls bound each cross product throughout
the interval. The same construction separately excludes transient triangle
collapse. Duplicate faces fail closed. These are sufficient tests with an
f64 roundoff guard (1e-10 m), so marginal configurations can be rejected.

## Reproduction

```sh
cargo test --locked --release -p reachin-geometry --test continuous_contact -- --nocapture
```

The integer oracle uses 0.1, 0.15, 0.6, 1.2 and 2 mm pair thicknesses, two
translations and four final gaps. It compares dyadic TOI brackets with exact
integer cross-products. A separate coplanar control compares squared distances
in integer nm². On a local release run, 40 two-face cases produced 40 candidates
and 194 certified intervals (including clear prefixes), 0/20 misses and 0/20
conservative blocks. All 40 reversed repeats matched the full reports. The
80 calls plus assertions took about 0.40 ms. This measures only these synthetic
controls. The other tests cover EE-only first contact, layer exchange, body
burial, invalid topology and normals, transient folds and degeneracy, rollback
and a 33-face BVH check with 63 expected pairs. An edge-connected body with
two inward cones sharing only the tip is rejected even when all pair checks
pass; separating the tips restores the valid shell.
