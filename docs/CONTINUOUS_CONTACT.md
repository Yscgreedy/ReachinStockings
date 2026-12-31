# 连续接触与子步检查（#251）

先看线性轨迹的证明范围，再核对 LOD0 动态子步的保护与回滚条件。

`reachin_geometry::continuous_contact::certify` checks a complete physical scene.
`try_step` copies proposed endpoints into accepted starts only for a scene-wide
`CertifiedClear`. Both rejection outcomes preserve every input face. A caller
may shorten the proposal and recheck it. Never advance directly to a reported
TOI without a fresh check.

## 输入与限制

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

## 证明范围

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

## 复现步骤

```sh
cargo test --locked --release -p reachin-geometry --test all continuous_contact:: -- --nocapture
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

## LOD0 动态子步保护（#292，部分实现）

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
- A clear middle-surface report also requires a valid deformed endpoint
  and a separate linear self-sweep of each explicit shell, including cut
  walls. This applies to corrected endpoints too. An inconclusive shell
  downgrades the step to Unknown. Candidate witnesses and certificate counts
  still refer to the middle-surface scene only. See [the envelope contract](THICKNESS.md#动态包络250).
- Every trial starts from the accepted solver and material state. Potential
  contact retries at 90% of the conservative time bound. Unknown halves the
  duration. Stop at eight trials, the duration floor or no progress. Consume
  only `advanced_sec` and inspect `attempts` and the final `report`.
  Errors and zero advancement leave the entire scene unchanged. Reset checks
  the original snapshot before restoring it. Render bindings consume read-only
  snapshots from `piece`.

### 可选人体响应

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

### 复现与限制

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

The independent `guarded::initial_diagnostic::fixed_rim_clearance`
classifies these near-distance refusals without modifying the solver or its
acceptance gate. It uses the evaluated `Envelope::rim()` physical IDs and
checks every nonincident face pair with rim vertices, including fixed
vertex–vertex, vertex–edge and edge–edge witnesses. Any point supported only
by fixed corners is immutable even if other corners of its face move.
A witness is sufficient only when the distance plus numerical reserve is
strictly less than the existing sum of conservative half-thickness bounds.
No witness means `NoCertificate`, not feasible; the complete scene gate
remains mandatory.

All 23 near-distance refusals in the 48-case posed matrix have such a strict
fixed-rim witness; all three original clear controls have none. The 10
body-clearance and 12 orientation refusals occur earlier and have no rim
classification. Representative relaxed-pose neighbors are:

| Mannequin | Thickness / hard bound (mm) | Face ordinals | Fixed distance (mm) |
| --- | ---: | --- | ---: |
| Standard | 0.15 | 40 / 62 | 0.098799 |
| Generic | 0.6 | 278 / 346 | 0.233453 |
| Athletic | 0.15 | 39 / 42 | 0.070792 |

The complete report includes the physical vertex IDs and barycentric weights
for a strict witness in each obstructed pair. This proves that moving only
free vertices cannot fix those *evaluated static charts* while their rim,
topology and current hard bound are kept unchanged. It does not prove that
actual garments or a different chart are physically impossible. Investigate
the cut-region physical mesh, the meaning of boundary constraints and a
validated thickness representation before attempting a movable-vertex repair.
Do not bypass nonincident contacts or silently reduce thickness.

### 历史实验记录（#292）

以下 `#292` 独立实验记录已拆分至索引页 [CONTINUOUS_CONTACT_EXPERIMENTS.md](CONTINUOUS_CONTACT_EXPERIMENTS.md) 及其三个子文档（完整保留原文、数据与复现命令）：

- [rim-and-handoff.md](continuous-contact/rim-and-handoff.md)：Separate physical-rim resampling / Frozen physical rim replay / Source-driven pin/free target handoff / Original `GuardedSolver` motion audit / Nominal material/mass handoff
- [inertial-shell-c2.md](continuous-contact/inertial-shell-c2.md)：Fixed-body inertial shell (C2) / Moving-source inertial shell transaction (C2.2)
- [contact-barrier-c3.md](continuous-contact/contact-barrier-c3.md)：Static endpoint contact barrier (C3a) / Fixed-source contact-active implicit experiment (C3b)
