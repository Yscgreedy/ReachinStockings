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

## Guarded LOD0 dynamics (#292, partial)

`reachin_geometry::dynamics::guarded::GuardedSolver` is an opt-in entry point.
The ordinary solver and asset generators keep their existing defaults.
Use the `scene` and `replay` fixtures in
[`guarded/tests.rs`](../crates/reachin-geometry/src/dynamics/guarded/tests.rs)
for a runnable example.

- Supply a neutral, open-toe single-leg recipe and one or more `Layer` values.
  Each needs a unique nonzero ID, a side, an accepted compression session,
  a policy and an explicit bind stand-off in metres. All pieces use the same
  recipe and body. Missing provenance or unsupported cuts fail construction.
  The solver uses the #250 middle surface and source corner identities.
  Each source triangle appears once, including pinned and out-of-band faces.
- The solver projects against the inner half thickness plus air. The gate
  conservatively takes the larger half on either side of each cloth face and
  the largest requested air gap across pieces once on the body. Thus the
  excess body margin, before repair, is at most the half-thickness asymmetry
  plus the difference from the largest air request. Cloth pairs have zero
  additional air gap. Soft padding only expands candidate search.
- The three source bodies have unresolved face pairs near the toes. Set
  `repair_limit_m` to zero to reject them unchanged. A positive budget up to
  3 mm permits at most two simultaneous 40% one-ring averaging passes on
  implicated vertices of a separate collision shell. Topology stays fixed.
  The shell must pass all body checks. The largest corner displacement from
  the original skinned triangle at either endpoint pads each body-cloth
  query. Convex interpolation bounds this discrepancy over the full step.
  Signed containment is interpreted on the checked proxy only. The original
  body remains the solver's projection target and is never edited.
- Call `advance` with one duration from 1/960 s to 1/(60 × substeps) s and
  optional absolute pressure or closure targets keyed by ID. `KneeFlex` and
  `AnkleFlex` require the matching configured region; a mismatch is rejected
  before any solver or material trial. `Stationary` is valid for either region.
  The session uses fixed stretch and a discrete endpoint change. The gate
  freezes the maximum of both endpoint envelopes for the whole proposal. A
  continuously varying material law with interior maxima needs a separate bound.
- Every trial starts from the accepted solver and material state. Potential
  contact retries at 90% of the conservative time bound. Unknown halves the
  duration. Stop at eight trials, the duration floor or no progress. Consume
  only `advanced_sec` and inspect `attempts` and the final `report`.
  Errors and zero advancement leave the entire scene unchanged. Reset checks
  the original snapshot before restoring it. Render bindings consume read-only
  snapshots from `piece`.

### Optional body response

`advance_with_body_contact` keeps the same initialization, active region,
physical topology, thickness, and linear sweep. When a trial is blocked only
by known body-to-cloth pairs, it can change the **uncommitted cloth endpoint**.
It starts with the verified separating direction and weighted closest feature
in the accepted state. If that feature changes during the step, the same
direction can propose full endpoint plane clearance; both methods require an
additional full-scene certificate. Only unpinned cloth nodes move. The body,
collider padding, thickness, candidate generation, and acceptance rule are
unchanged.

The response budgets at most 1,024 blocked pairs and four correction passes
per attempted duration and 1.5 mm actual node displacement from the original
proposal. Unknown, initially infeasible, self-contact or inter-piece blockers
cannot be treated as body constraints. Failed corrections fall back to the
same shortening or rejection as `advance`; only a certified trial advances
time. A successful correction recomputes velocity, skin measurements and one
material history update from the certified endpoint. The success receipt
records correction passes and maximum displacement. The attempts list still
records the original verdict at each attempted duration.

The release comparison uses the **same** open-toe chart, material, mannequin,
region and duration requests in both modes. Each corrected endpoint is
checked against the original body's surface at four time samples (an
independent static check, not a continuous proof), and the original, unrepaired
trial at that duration must be rejected. Pinned and body trajectories are
unchanged. The moved cases still stop safely before the full two-second
motion completes. This is a bounded normal position response, not calibrated
pressure, friction, whole-garment dynamics, or a fix for the separate #290
penetration replay.

### Reproduction and limits

```sh
cargo test --locked --release -p reachin-geometry --lib dynamics::guarded -- --include-ignored --nocapture
```

The separate Guarded dynamics release audit runs this suite in CI, including
the opt-in replay and initial matrix. The existing 1×/4×/16× decoupled
render-binding audit remains separate.

The 48 static controls reproduce #288's 10 hard-clearance and 12 orientation
refusals. Among the other 26, 23 have nonincident cloth faces within the hard
distance. The three clear cases use the Generic body and 0.15 mm coupon in
relaxed, bent-knee and high-heel poses. A separate static separating-axis
check tests those three against the original body and all nonincident cloth
pairs. The audit prints the first blocker per case. A short distance on a
finely clipped surface alone does not prove a physical fold.

The motion audit uses Generic, left leg, 0.15 mm, 0.2 mm stand-off, 0.01 mm
air, 3 mm repair budget (2.678 mm used), and 1/60 s requests. Counts below
include the final trial of each request. The minimum is the observed starting
witness gap above the hard bound for candidates involving cloth with a valid
normal. It is not a continuous minimum.

| Motion | Advanced (s) | Accepted / shortened / refused | Candidates | Interval proofs | Min start gap (µm) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stationary | 2.000000 | 120 / 0 / 0 | 9,503,660 | 9,503,660 | 82.32 |
| Ankle | 0.275264 | 17 / 1 / 1 | 1,426,735 | 1,426,893 | 1.67 |
| Knee | 0.259913 | 16 / 1 / 1 | 1,347,646 | 1,349,799 | 18.01 |
| Crossed leg | 0.316608 | 20 / 2 / 1 | 1,665,293 | 1,665,389 | 1.79 |

Shortened steps are included in accepted counts and replayed directly from
the same snapshot. The three moving scenarios stop at a body-cloth blocker.
The crossed-leg run uses a different chart and stops before the #290 peak,
so it cannot establish a fix for that run's 2.735 mm penetration. Remaining
work includes resolving blocked motion, closed-toe provenance, matched
full-sequence comparisons and an independent dynamic false-block rate.
No force response between garments or real-time performance is claimed.
