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

### Separate physical-rim resampling experiment (#292, static only)

`guarded::initial_resample::try_neutral_rim_resample` is a deliberately
separate, opt-in experiment on a neutral selected open-toe reference. It does
not activate the method in `GuardedSolver::new`, the legacy solver, or any
renderer. A blocked original state is never replaced automatically.

Only near-short-rim, nonincident, reliable self-contact blockers with a
shared original source fan are eligible. Every old blocker must be covered
by a retired cut-vertex star. The bounded deterministic search selects the
smallest number of eligible non-original cut-edge intersections, then least
rim error and stable ID order. All retained physical IDs, anchor and three
envelope positions remain byte-exact. Explicit protected anchors, ambiguous
seams, unsupported topology and any uncertified result refuse. At most
eight vertices can be retired; the original two open cut rings remain at
their authored coordinates, with their original topology outside each
small local disk preserved.

The new physical triangles are independent of the existing render triangle
stream. Local retained-boundary ear clipping must form an oriented manifold
disk; the old and new material-chart triangle partitions are checked for
overlap and full two-sided coverage. Every rebuilt face stores a polygon
overlay over its actual old faces and composed original source barycentric
weights. No rebuilt cross-source triangle pretends to have one source face.
The declared reference-chart area and rim material length are conserved
within 1e-8 relative; this says nothing about measured yarn mass/length.
Continuous same-material geometry error is bounded from the differences
of the two affine maps at every overlay corner, separately for anchor,
middle, inner and outer geometry. The fixed limits are 0.015 mm on the
rim and 0.050 mm across the patch, 0.3% segment geometry length, 0.01%
whole-ring length, 0.5% patch geometry area and 0.01% whole-mesh geometry
area. These are engineering limits, not material calibration.

A candidate is usable in this *static experiment* only after the original
`Surface::build`, the same body proxy, the same complete CCD and hard
distance, and independent original-body and nonincident-cloth static SAT
checks all pass. In the neutral bind test, Athletic 0.15 mm moves from
five original self-contact blockers to CertifiedClear (455→453 physical
vertices, 813→811 triangles). The two observed source-edge retirements
are [1592,1803] and [1792,1803]; they are not hardcoded by the search.
Two rebuilt triangles span multiple source mothers. Maximum local
continuous overlay error is 0.012899 mm, and maximum whole geometry area
relative difference approximately 4e-9. Repeat produces identical
positions/identities; protecting the two selected cut points rejects the
trial. The Standard 0.15 mm alternative still refuses (one pre-screen
passing set changes local geometry area by up to 1.095%, beyond the fixed
0.5% limit). Generic 0.6 mm also refuses boundary error/length budgets.
Neither refusal is silently made clear. New-frozen-ID synthetic endpoint
clear / midtrajectory crossing and inconsistent-identity negative controls
remain blocked. This is a proof of a static physical mesh on one tested
fixture, not dynamic integration, closed toes, native host transfer,
production material or an improvement to the other posed 48-case matrix.

### Frozen physical rim: prescribed source pose replay (#292)

`guarded::frozen_replay::FrozenRimReplay` owns the exact source body,
neutral proxy, original chart and successful static candidate from the
previous experiment. It freezes body positions, skin weights, topology,
physical IDs, every original source support and many-mother material
overlay. Verification identities hash the source body, chart/ancestry
and physical topology/material-transfer ledger separately. The retired
points still record their direct source edge barycentrics and replacement
edge coordinates. The original chart reference metric/A0 and material arc
receipts remain fixed; yarn mass and length remain unknown.

Each prescribed endpoint uses `evaluate_motion` with the fixed bind
ground, never the preview ground, and skins the *original body* only.
The garment anchors and area-weighted source normals are reconstructed
from the posed source corners and frozen barycentric bits, not by skinning
an already offset garment. The retired points are also re-evaluated for
the four-layer material-chart approximation error. The original raw
geometry is an error comparator only, not a usable physical mesh.
The same frozen physical faces rebuild through `Surface::build`;
each endpoint must meet the unchanged ring/patch length, area and
continuous same-material error budgets. No retirement search, thickness
change, new body repair or re-triangulation occurs after initialization.

The original proxy bind and its skinned endpoints retain the existing
3 mm per-corner approximation bound plus air clearance. Every body and
frozen cloth face enters the complete original continuous contact gate
with the same stable identities and maximum endpoint hard half-thickness.
Each accepted endpoint also passes the independent original-body and
nonincident-cloth static margin tests. The bind-to-motion transition itself
is checked, including its numerical difference from the original bind.
A request advances at most one endpoint-linear step. A non-clear trial
halves the duration at most eight times; a failed request changes neither
time, pose, geometry nor material. A backward request is independently
certified, not unchecked snapshot restoration.

On the actual neutral Athletic left open-toe fixture (0.15 mm thickness,
0.2 mm stand-off, 1/60 s requests, same 453 physical vertices/811 faces),
the original 455-vertex chart refuses at the same motion start with
five blockers. The following are observed bounded prescribed trajectories,
not a comparison to the Generic VBD motion audit below:

| Motion | Certified time (s) | Moving steps | Flex | Anchor / cloth displacement (mm) | End rim error (mm) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ankle | 0.8666665 | 36 | 1.000 | 75.451961 / 75.571900 | 0.012899 |
| Knee | 0.3753907 | 10 | 0.112769 | 23.068913 / 23.068607 | 0.014998 |

Ankle reaches full prescribed flex; the audit stops after that interval,
not after the entire two-second sequence. Knee refuses all eight shortened
trials at the 0.015 mm rim approximation budget, leaving the last accepted
state unchanged. Both runs reproduce complete interval reports and state
exactly on repeated executions; a certified reverse and forward step
returns to the same state. A wrong bind position, body, skin weight,
topology, UV, ancestor or physical ID, invalid time, and synthetic swept
collision with endpoint-clear or inconsistent frozen identities are
negative controls. There is no pressure-control input on this fixed
material replay. Actual fixed-ground and preview source positions differ
by about 2 mm in these flex fixtures.

This is a prescribed kinematic source-following test, not a force
response, VBD integration, a nonlinear-in-time skeleton sweep, a guarantee
of full joint motion or calibrated garment mechanics. Dynamic use would
need validated mass and rest-metric transfer through the material overlay,
source-driven constraints, and independent dynamic validation. No default
solver, render path, host ABI, real-material or #290 claim changes.

### Source-driven pin/free target handoff (#292)

`FrozenRimReplay::kinematic_target_map()` freezes a dense physical node map
with its stable ID, ordered original triangle/barycentric support, every
original chart vertex ordinal (including seam copies), and the immutable
longitudinal chart coordinate. The original material chart remains the
source; the neutral physical mid-surface position is not a relaxed textile
rest metric. The map retains the actual dense and stable face winding and
directed repaired rim. Every rim endpoint is pinned, including one within
the region's closed `free_s_bounds`; all non-rim nodes outside that band are
also pinned. Only the remaining interior nodes are free.

`KinematicTargetMap::targets(&replay)` reconstructs the current accepted
source body anchors and normals using the same barycentric source evaluator
as the fixed-ground `evaluate_motion` replay. The prescribed mid-surface
reference is the reconstructed skin point plus its normal times the original
stand-off and inner half-thickness (in SI metres). It checks exact agreement
with the certified replay geometry and returns a complete ordered frame:
`KinematicPlacement::Pinned` is the prescribed constraint;
`KinematicPlacement::FreeReference` is reference guidance only. The latter
must not be imposed as a pin, nearest-body projection, or already skinned
cloth position. Body/chart/physical fingerprints, piece and side, pose
sequence, region, support ordering and material offsets must agree. The replay
owns its immutable private source template, skeleton and recipe; the adapter
re-evaluates the finite prescribed pose and full fixed-ground palette at the
reported time, then verifies every source body vertex position (including
vertices outside garment supports) against that palette. Time itself comes
from the accepted private replay; repeated stationary poses can legitimately
have identical geometric outputs. Missing, stale, nonfinite or mismatched
input is rejected without changing a frame.
The adapter does not move either pinned or free nodes or compute a mass,
force, integration step, collision response or host binding.

Release audit on the certified Athletic left open-toe fixture at 0.3333334 s
(453 physical nodes/811 faces):

| Region | Rim pins | Outside-band pins | Free references | Max rim / outside / free displacement (mm) |
| --- | ---: | ---: | ---: | --- |
| Ankle | 95 | 184 | 174 | 4.725 / 4.626 / 4.320 |
| Knee | 95 | 240 | 118 | 10.682 / 9.125 / 10.829 |

Both regions reconstruct the actual fixed-ground body motion and each target
independently, check all chart-corner supports and winding, distinguish pins
from free references, and compare two runs and reverse/forward targets
exactly. Fixed-ground and preview body positions differ by about 2 mm in
these fixtures. Wrong region, missing support, altered barycentrics, stale
body winding or position, nonfinite body, absent or altered anchor, invalid
time, stale in-range moving time, finite/nonfinite pose and palette alterations,
and coordinated new time/pose/palette paired with an old source body are
refusal controls. The known knee rim budget refusal at 0.3753907 s keeps
the target frame at the last accepted replay state after all eight shortened trials. This is an opt-in
constraint handoff for future mechanics, not VBD, a guarantee of continuous
nonlinear motion, a measured material claim or a replacement for the existing
solver. The eventual solver must independently establish mass/rest metrics,
mechanical forces, contact and dynamic acceptance.

### Original GuardedSolver motion audit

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

### Nominal material/mass handoff (separate #292 reference)

`FrozenRimReplay::nominal_material_reference()` derives a read-only
receipt from the frozen neutral source without sampling current replay
positions or changing the accepted contact state. The local relaxed
coordinates use the existing metre-scaled material chart: `q=(u C,s L / span)`,
with face/patch-local periodic U lifts only. A UV seam still maps to the
same stable physical node; no global seam duplication or seam cut is used.
The first chart corner for a source ID is canonical; wrapped f32 copies
must agree modulo one turn within four f32 epsilons (same-turn
copies must agree exactly), and the maximum residual is exposed; this
is only redundant f32 representation error, not a physical tolerance. The existing strict retessellated patch proof stays
unchanged.

Each original triangle contributes its relaxed area. The engineering
areal-density estimate is `IndustrialSpec::areal_density_kg_m2()`, from
validated industrial inputs. It remains an estimate even if those input
dimensions were measured; the existing estimator's bounds remain in
effect. Nonfinite fallback and nonpositive masses are rejected. Original
surviving triangles distribute `A0/3` to each vertex. For each verified
old/new intersection polygon, fan integration assigns
`rho * Af * (lambda_i0 + lambda_i1 + lambda_i2) / 3` to each new
node. The receipt lists the original face, stable destination face,
stable/dense node, supported area and mass. Every original and new
triangle must be fully accounted for and the whole mass must equal
`rho * sum(A0)` within relative `1e-8`. Every retained dense node,
including fixed-rim nodes, carries positive physical mass; no minimum
mass floor or inverse-mass assignment is made. The replay's
`SourceIdentity` identifies source body, chart and physical topology;
it is not a material-parameter identity. Downstream use must bind the
actual immutable nominal material receipt (scale, estimated density and
per-node mass), not assume equal source hashes imply equal material.

The neutral worn middle-surface metric `C0=F0^T F0`, hoop/axial
stretch, shear and area ratio are separate from the relaxed area and mass.
This does not define a stress-free embedded tube, calibrated pre-stress,
yarn mass measurement, pressure or VBD solver. Future mechanics still
need to distinguish relaxed and worn-preload equilibria; the existing
default solver and guarded replay remain unchanged.

```bash
cargo +stable test --locked --release -p reachin-geometry --lib \
  envelope::resampled_rim::material_handoff::tests -- --include-ignored --show-output --test-threads=1
```

### Fixed-body inertial shell experiment (#292, C2)

The opt-in `frozen_replay::inertial_shell::FixedBodyShell` borrows the
immutable neutral-motion replay. It checks the source identity and every
dense/stable node and face against both the nominal mass/periodic shell
ledger and the verified kinematic target map. The 453-node Athletic left
open-toe fixture carries 0.004853094791 kg of **nominal** material mass;
95 repaired rim nodes and 184 other out-of-band nodes are pinned, and 174
interior nodes are free. No pin mass is deleted or clamped. The actual
free references guide initialization only, not constraint forces. The
C1 constitutive model is worn-incremental (C*=C0, b*=b0), with the same
nominal membrane and bending matrices as the periodic-source-shell fixture.
It is not an identified relaxed prestress or physically measured textile.

Start at the accepted source-body frame and move each free node outward
0.050 mm along its verified source normal; pin positions and all velocities
remain exact. This *initial condition*, not a fitted shape or target, passed
70,178 of 70,178 complete body/cloth interval certificates. The actual
experiment minimizes in f64, only over free DOFs,

    phi(x) = sum_i m_i |x_i - x_n,i - dt v_n,i|^2 / (2 dt^2)
             + E_worn-incremental(x)

using the analytic shell gradient and safeguarded Armijo L-BFGS. A dense
finite-difference Hessian at the fixed worn reference preconditions the
optimizer (bounded to 600 free DOFs); it is not a replacement elastic
energy or a timestep. Both absolute and relative force tolerances are
reported: max free residual at most clamp(initial residual × 1e-5,
1e-9 N, 1e-7 N). The accepted velocity is `(x - x_n)/dt` and is carried to the
next step. This experiment is bounded to a fixed-body 1/60 s horizon;
nonconvergence, invalid input or a failed gate rejects the request without
consuming time or mutating positions, inner/outer envelope, velocity,
source identity or material. There is no fallback to the old solver.

Each accepted **physical** linear sweep contains every original proxy-body
face and all frozen stable cloth faces, with the existing exact hard radius
(maximum frozen half-thickness), activation radius, air clearance and
per-source-face proxy bounds. No threshold is relaxed. Source normals
still specify the outward initial perturbation; actual dynamic endpoint
offsets use the #250 area-weighted normals of the deformed physical
mid-surface, with the same exact thickness and topology. Rebuild also
retains the prior original-body side, explicit offset-surface and signed
gap checks and the independent original-body/nonincident-cloth margin
gate. After a clear mid-surface sweep, a **separate explicit shell CCD**
certifies every inner/outer triangle and cut-wall triangle, with zero
additional thickness radius. It starts from the actual accepted shell
(source shell for the seed, current dynamic shell for every later step),
not a reconstructed neutral reference. For this fixture both the seed
and all mass/time and equal-horizon runs cover 1,812 shell triangles,
including 190 cut-wall triangles. The certificate covers their linear
endpoint trajectories, not intermediate normal re-estimation or
nonlinear motion. Optimizer line-search iterates are **not** physical
paths. No collision force, friction, VBD or host integration is applied.

Release audit, first nominal step dt=1/60 s:

| Metric | Observation |
| --- | ---: |
| Initial elastic energy | 6.181579320885e-6 J |
| Accepted elastic / kinetic energy | 4.245408244169e-10 / 1.144049926153e-8 J |
| Initial / final max free residual | 1.759739043e-2 / 2.284444859e-9 N |
| Final force-balance norm | 3.163136436e-10 N |
| Largest actual node displacement | 0.061829768 mm |
| Largest remaining distance from free kinematic reference | 0.024885030 mm |
| Armijo iterations / line trials / preconditioner ridge | 5 / 5 / 0 |
| Complete mid-surface scene candidates / certificates | 70,174 / 70,174 |
| Complete explicit shell candidates / certificates | 18,908 / 18,908 |

The test independently reconstructs all mid-surface scene and actual
start/end shell faces, including the cut walls, checks both full sweep
reports and the original-body endpoint margin, and verifies the deformed
normal offsets. The seed shell sweep contains 18,959 of 18,959 certificates.
All original inertial values below were re-executed under the stronger
#250 gate without changing this sample or its numerical thresholds.
It evaluates energy, momentum
change and pin reaction from the actual accepted positions and C1 elastic
gradient. The objective directional derivative is also checked by centered
finite differences of the independent scalar energy at the seed and solved
endpoint (including nonzero inertial derivative). Maximum observed absolute
FD error 1.47e-11 N; net source elastic gradient sum below 4e-19 N on the
reported runs. These are numerical consistency checks, not calibrated
mechanical force measurements. Exact repeated first-step positions,
velocities and reports agree. The large initial energy drop is significant
implicit numerical damping of stiff modes, not a measured cloth damping
coefficient.

Mass and timestep sensitivity from identical seed and zero velocity:

| First step | L2 displacement over physical nodes (mm) | Max displacement (mm) |
| --- | ---: | ---: |
| dt=1/60, nominal mass | 0.634514 | 0.061830 |
| dt=1/60, diagnostic 2× inertia mass | 0.624282 | 0.066815 |
| dt=1/120, nominal mass | 0.612233 | 0.071270 |
| dt=1/240, nominal mass | 0.575281 | 0.074511 |

The 2× diagnostic changes inertia only; the underlying A ledger and zero
worn-reference energy remain unchanged. Shorter steps reduce aggregate
displacement but not every node's displacement. The relative L2 error of
first-step average acceleration against the initial force acceleration is
0.999850, 0.999401, 0.997656 (not acceleration-converged). At a common physical
horizon T=1/60 s, the actual 1-, 2-, and 4-step runs carry velocity and fully
certify every accepted substep, checking nonincreasing elastic + kinetic
energy at each one. Adjacent terminal L2 position differences (60↔120,
120↔240) are 0.0490555 and 0.0412812 mm; corresponding velocity differences
are 0.0344315 and 0.0101362 m/s. Both decrease in this limited refinement,
but no convergence tolerance or full-motion accuracy is established.

Invalid/zero iteration budgets, time, mass-scale changes, altered pin
position or velocity, nonfinite input and nonzero source-replay time are
refusal controls. On the real seeded topology a proxy-body vertex/triangle
witness (body 2982 / cloth 380) and a nonincident cloth edge/edge witness
(cloth 385 / 402) are moved through analytic zero-gap crossings at interior
interval times 0.9830605 and 0.9838590. Both complete scenes return Unknown
and are refused; these are real-topology negative proposals, not accepted
contact trajectories. Refusal snapshots include full envelope, topology,
velocities, source/material identity and time, including after carrying a
nonzero velocity. Moving body/pin constraints, active contact mechanics,
textile calibration and long-horizon motion remain open.

### C2.2 · Moving-source inertial shell transaction (#292)

The opt-in `inertial_shell::moving_body::MovingBodyState` owns the
accepted source replay and independent dynamic mid-surface, velocities
and clock. It starts at an already accepted Athletic ankle flexion
frame, with the same bounded 0.050 mm outward free-node initial seed as
C2.1. Both pins and free nodes initially have zero dynamic velocities.
The A mass/scale receipt and C1 worn-incremental shell remain tied to
the immutable neutral source, not to the moving body. B source targets
are re-attested at the old and proposed new time, including every
fixed-ground palette and body vertex; free references remain diagnostics.

Each step requires the precise f64 difference of the two f32 source
times, within the original C2 time-step and total 1/60 s horizon. A
prospective source frame is produced without changing replay state;
its own full kinematic mid-surface sweep, original independent
endpoint gate and a separate explicit linear source-shell sweep
must pass. These opt-in source checks use exactly the old/proposed
source envelope geometry, without changing the earlier public
FrozenRimReplay contract. Only the actual end pins are imposed in
the elastic/inertial objective.
The free prediction is `x_old + dt * v_old`, with the same unscaled
positive nominal masses, analytic gradient, safeguarded Armijo optimizer
and free-force acceptance criteria as C2.1. The accepted velocity for
both free and prescribed nodes is the actual displacement divided by
the exact step duration.

The final gate certifies every source proxy-body face moving from the
old to new body and every physical cloth face moving from its old
dynamic position to the actual solved endpoint. Frozen thickness,
activation, per-face proxy and air clearance are unchanged. The
actual dynamic endpoint uses #250 area-weighted deformed cloth
normals, not end-frame source normals; the latter guide seed/target
data only. Original-body side, explicit offset-surface and independent
nonincident cloth margins remain checked. A separate zero-additional-
radius linear sweep covers the **actual accepted dynamic shell** to
the solved shell, including inner, outer and cut-wall triangles.
The four reports distinguish source mid-surface, source explicit shell,
dynamic mid-surface and dynamic explicit shell. Re-attestation checks
both complete source reports against their actual current/proposed
geometry before commit. Only after all gates succeed are source frame,
targets, cloth geometry, velocity and elapsed time committed together.
PotentialContact, Unknown, stale source/target/clock or certificate,
invalid data and numerical failure all preserve the old state.

Moving constraints can inject energy. Objective descent holds the
**new** pins fixed; it does not imply nonincrease of total elastic plus
kinetic energy across different boundary poses. We report separately
the old-free/new-pin elastic energy shift and discrete end-frame pin
reaction dot displacement, including prescribed pin inertia. The latter
is a work estimate, not an exact time integral or measured force.

Actual locked Release audit (Athletic left, nominal 4.853094791 g,
453 physical nodes / 811 faces / 174 free nodes). Start at accepted
source time 0.266666681 s and integrate two successive actual steps,
each 0.008333325386 s:

| Source step end (s) | Body / pin / free displacement (mm) | Free reference gap (mm) | Max free residual (N) | Source / dynamic certified pairs |
| --- | --- | ---: | ---: | --- |
| 0.275000006 | 0.305979 / 0.252476 / 0.233206 | 0.094924 | 7.29430e-8 | 70,685 / 70,671 |
| 0.283333331 | 0.422220 / 0.348182 / 0.338632 | 0.173350 | 6.81347e-8 | 70,934 / 70,992 |

Each explicit shell contains 1,812 oriented triangles, including 190
cut-wall triangles. Separate source / dynamic shell candidate and
certificate counts on the same two accepted steps are respectively
20,416/20,416 and 20,509/20,509, then 20,504/20,504 and 20,571/20,575.
Prefix proofs can increase the certificate count; both scenes are fully
CertifiedClear. The previous mid-surface and force/energy observations
were re-executed without changing the sample or thresholds.

All four independent complete-scene reports match the returned certificates
exactly, and repeated current source frames, cloth positions and
velocities agree exactly. The second step carries actual free and pin
velocity, with objective decreasing from 2.76393e-5 to 7.01282e-7 J,
but total elastic and kinetic energy increasing; its endpoint reaction
work estimate is 2.01325e-6 J. The force-balance norm is 1.00409e-8 N,
and an independent objective directional finite difference differs by
7.69e-13 N. A control on the actual moving source creates a zero-gap
vertex/triangle path at t=0.5 (body 2972 / cloth 369); the complete
physical gate reports PotentialContact at lower bound 0.322509765625
and refuses the step without changing either clock or geometry. The
independent original public replay additionally accepts both exact adjacent
source endpoints without shortening, matching the proposal's body, palette,
offsets, targets and complete source reports. Each scene contains 8,048
original body proxy faces and 811 cloth faces. The hard/activation cloth
radii are 0.075/0.175 mm; maximum per-body-face radius including air is
1.970261 mm in these two steps.

A separate adverse-velocity matrix replaces only the free velocity on an
already accepted state and attempts the same 0.275000006→0.279166669 s
step through the real optimizer and transaction. A finite inward velocity
of 0.05 m/s still solves and fully certifies; 0.10 m/s solves but the
moving full-scene CCD rejects PotentialContact (lower bound
0.54248046875). At 0.25, 0.50 and 1.00 m/s the unchanged 200-iteration
budget fails residual convergence. Every refused trial preserves the
complete source/body/palette, actual shell geometry, position, velocity,
constraint targets, material and clocks. Stale source mid/shell certificate
counts and an Unknown shell receipt are explicit refusal controls. These adversarial velocities are diagnostic initial
conditions, not measured forces or contact mechanics.

This is a short active-boundary inertial feasibility proof with no
contact-force solve, friction, VBD integration, nonlinear full-motion
certification, host adapter or calibrated textile claim. The local
motion region and current material/offset assumptions remain explicit;
later work must solve active contact and longer-horizon motion.

```bash
cargo +stable test --locked --release -p reachin-geometry --lib \
  inertial_shell::moving_body::tests -- --include-ignored --show-output --test-threads=1
```

### Static endpoint contact barrier (#292 C3a, force diagnostic only)

The opt-in `continuous_contact::endpoint_barrier::evaluate` takes an entire
static endpoint (`start == end` for every face), not a previous swept
witness or a hand-picked list of near contacts. It validates regular faces,
finite scene/radii, unique stable face IDs, consistent physical vertex
positions and an exhaustive role map. It uses the same sorted padded BVH
for all candidate identities. Same-piece pairs sharing a physical vertex
and body-body pairs have no **energy** contribution; neither is exempted
from the existing hard gate. Piece identity scopes every vertex ID. The
read-only `FrozenRimReplay::endpoint_contact_audit` builds the current actual
source proxy, original stable cloth faces and pin/free roles from the
validated kinematic target map. It requires the existing full static CCD
and independent original-body/nonincident-cloth endpoint check and verifies
the energy inventory against the complete hard-gate report. Direct synthetic
primitive evaluation alone is not shell/inside or continuous certification.

Closest endpoint supports are independently enumerated across all six
point/triangle interior and boundary regions and all nine edge/edge
interior pairs. Clamped point/edge and point/point minima are retained.
Segment and triangle calculations are scale-normalized. All barycentric
weights are feasible, with stable face/vertex/edge identities and positions;
the endpoint difference determines the direction, and the minimum of all
nine signed vertex projections independently lower-bounds the convex pair
distance. A resolved active witness must have lower bound greater than the
existing `hard + EPS` and upper/lower agreement within `EPS = 1e-10 m`. A
resolved inactive candidate has lower bound at least the activation radius.
The hard gap is not weakened. Nonseparating, hard, unresolved activation,
distinct near-tied supports or ill-conditioned minima refuse assembly of
the entire endpoint objective (the sorted pair inventory still reports why).
Coalesce only equivalent encodings of the **same** support within a pair
(barycentric differences at most `1e-8`, world-point difference at most EPS);
distinct candidates within EPS in distance are ambiguous. A near-parallel
interior edge calculation (`sin² angle <= 1e-12`) cannot silently disappear:
exclude it only with disjoint projected intervals or a conservative
segment lower bound above the best witness guard; parallel overlapping
minima are refused. The original continuous witness and predicates are
unchanged.

For pair hard radius `h`, activation radius `a`, width `L = a - h`, and
resolved distance `d`, use the nominal parameter `κ > 0` in N/m:

- `q = (d-h)/L`, `t = 1-q`, `E = -κ L² t² ln(q)` inside `0 < q < 1`;
- `E' = κ L (2t ln(q) - t²/q)`;
- `E'' = κ (-2 ln(q) + 4t/q + t²/q²)`.

Energy and both radial derivatives vanish beyond/at activation. Zero width
has no barrier, but still requires the positive hard gap. The body proxy
pad is the existing per-face displacement bound plus air, once; cloth
radii are the existing evaluated frozen half-thickness and buffer. Energy
is one contribution per stable eligible **face pair**, not independent of
tessellation or a calibrated textile/contact pressure model. For endpoint
normal `n` from A to B and support weights `wA,wB`, scatter forces
`E' wA n` and `-E' wB n` onto the same physical vertices. Free cloth forces,
forces on fixed cloth, and body proxy forces remain separate (holding
constraint reactions have opposite sign). Report net force and torque about
world origin; no movement is applied. `gn_preconditioner_quadratic` is only
the PSD rank-one `E'' (∇d · δx)²` preconditioner, **not** the exact Cartesian
Hessian; the distance second derivatives are not supplied in this step.

Linux Release synthetic tests use nominal κ=20 N/m, hard 0.1 mm and
activation 0.2 mm. They verify analytic radial values and first/second
finite-difference derivatives at q=0.1, 0.25, 0.5, 0.9, 0.99, activation
continuity and zero width. Distinct VT, EE, PE and PP configurations have
0.15 mm resolved distance; perturb all eighteen coordinate components and
compare actual re-evaluated energy to the assembled gradient. Verify sorted
replay under input reversal, translation/force and torque balance, body/fixed
reaction partition, ambiguity at parallel overlap and near-parallel edges,
nonseparation, hard gap, invalid roles/geometry/parameters, and complete
refusal of partial energy in a mixed active/ambiguous scene.

The actual 453-node / 811-face Athletic frozen ankle source with the complete
8048-face body proxy has independent brute-force AABB inventory agreement
and all original static certificates. The fixed-only active contacts are
not evidence of free dynamic response:

| Endpoint time (s) | BVH pairs / certificates | Body-body | Incident | Inactive | Active | Free-supported | Ambiguous / hard |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 70172 | 55680 | 4814 | 9665 | 13 | 0 | 0 / 0 |
| 0.266666681 | 70165 | 55672 | 4814 | 9666 | 13 | 0 | 0 / 0 |
| 0.275000006 | 70167 | 55674 | 4814 | 9666 | 13 | 0 | 0 / 0 |
| 0.283333331 | 70169 | 55674 | 4814 | 9668 | 13 | 0 | 0 / 0 |

A separate 0.025 mm inward free-node probe still has no active free support.
Both this probe and the 0.050 mm inward probe on the same neutral source
pass the complete original swept middle-surface gate, the endpoint rebuilt
using actual area-weighted deformed normals and original-body checks, and
the independent static endpoint check. Each also passes the #250 explicit
linear shell gate at unchanged physical thickness: 1812 triangles including
190 cut walls, with independently reconstructed zero-extra-radius reports
of 18943/18943 and 18951/18951 candidates/certificates respectively.
The 0.050 mm probe has 70371 static middle-surface pairs/certificates,
including 17 active (4 free-supported), 9860 inactive, 4814 adjacent and
55680 body-body, with zero hard/ambiguity.
The minimum observed eligible candidate gap is 36.4609 µm; independently
computed prior interval-witness distances agree within `1.1e-16 m` here.
The total nominal endpoint barrier rises from `3.018843325e-6 J` to
`3.019550142e-6 J`. Moving two supported free nodes of body face 3373 and
cloth face 545 in a deliberately invalid diagnostic reduces their distance
from 0.17556037 to 0.0848 mm against hard 0.085 mm. Both full original CCD
and endpoint energy assembly reject; the source state is unchanged.
On the certified 0.050 mm probe the complete free-force L2 norm is
`2.244833424e-4 N` (maximum node `2.244472761e-4 N`). Full-scene finite
differences along the normalized free-force direction, holding pins and
body fixed and checking both perturbed static middle-surface hard gates,
are objective derivative checks only (not accepted dynamic steps); they
differ from the analytic gradient by `9.2915e-11 N` at 1e-8 m and `2.3120e-11 N` at
5e-9 m. Net force is `5.6404e-18 N`, net torque `6.7103e-18 N·m`.
Worst synthetic coordinate finite-difference error was `9.0111e-13 N`;
maximum radial gradient/curvature relative errors `3.45e-9` / `1.04e-10`.

This is a static force/energy primitive and a real source-supported
activation diagnostic, not an active contact dynamics solve. C2.2 remains
unchanged. No contact force has been integrated, no friction, active dynamic
response, full VBD, calibrated material pressure, host, or full-movement
claim is made. A later solver must use recomputed witnesses in every
objective evaluation and preserve fixed constraints, complete CCD for
accepted physical steps, independent endpoint safety and atomic rollback.

### C3b fixed-source contact-active implicit experiment (#292)

`FixedBodyShell::seed_contact_inward(ContactMode::Nominal { kappa_n_m })`
uses the actual C3a 0.050 mm inward free-node perturbation of the certified
neutral Athletic source, independently admitting the complete seed sweep
and original endpoint. The source-owned kinematic map pins the identical
rim/outside-region nodes; the original source-backed nominal mass and C1
worn-incremental material energy are unchanged. Free references only define
initial coordinates; there is no target attraction or nearest-body snap.
Initial velocity is zero; `seed_contact_inward_with_speed` additionally
admits a bounded prescribed initial normal-inward velocity up to 0.05 m/s,
**not** continuously prescribed motion.

For a fixed source and fixed pins, solve the same backward-Euler inertial
objective plus the C3a nominal frictionless contact potential:

`Φ(x) = Σ_free m_i/(2 dt²) ||x_i - x_n,i - dt v_n,i||² + E_worn(x) + E_contact(x)`.

Every numerical objective evaluation rebuilds actual area-weighted deformed
normals and checks the entire static middle and explicit inner/outer/cut-wall
scene (the latter already includes thickness, so has zero added radius),
plus independent original endpoint geometry. It reconstructs the full sorted C3a
pair inventory with the identical proxy/radii, refuses unresolved active
supports, and scatters contact force to the same stable physical IDs. The
free gradient uses inertial + elastic gradient **minus** the contact force.
Reuse the elastic/inertia reference preconditioner and f64 L-BFGS/Armijo;
this does not implement an exact contact Hessian. Every Armijo-eligible
candidate must separately pass the complete continuous middle and explicit
shell gates from the **actual last accepted numerical envelope**, not a
reconstructed source shell. Rejected candidates cannot update that state;
a stale base whose middle coordinates differ from the previous iterate is
explicitly invalid. Accepted numerical segments record both middle and
inner/outer coordinates and certificate counts for independent replay,
not physical time. The actual time step is the direct physical
start-to-converged-end segment, again fully admitted by both complete
gates and the independent original endpoint check. The final numerical,
static objective and actual committed shell coordinates must agree exactly.
Positions, velocities, elapsed time and source/material identity commit
only after solution residual, total energy and all safety tests succeed.
A failed iteration budget, hard/ambiguous endpoint, invalid source/pin or
sweep leaves the previous accepted state intact.

`ContactMode::Disabled` calls C2's original `advance` with its original
`MIN_DT_SEC=1/960` and arithmetic. C3b's contact-only experiment explicitly
admits finer dt down to `1/15360 s`; this does **not** change C2's public
bounds or any hard/activation distance, original acceptance, side or
collision tolerance. A fixed-size 16-iteration diagnostic grid uses nominal
κ=20 and 40 N/m at dt=1/15360, 1/7680, 1/3840 s, zero velocity and the same
0.050 mm initial seed. The same-dt no-contact comparisons solve the same
inertial+elastic objective and apply the same numerical and physical gates,
but are test-only diagnostics, not a call to public C2 below its timestep
bound. No stiffness fitting or sustained forcing is used. These are short
local one-step proofs, not a time-refinement/convergence result or practical
performance claim.

Illustrative actual Linux Release receipts, all six combinations admitted.
Each actual middle sweep has all 70371 candidate certificates. The additional
#318 deformed shell has 1812 triangles, including 190 cut-wall triangles;
for both κ values the three dt levels respectively have 18863/18863,
18890/18890 and 18897/18897 actual explicit-shell pairs/certificates.
Every admitted optimizer segment was independently reconstructed from
original stable middle faces and the actual oriented shell faces with both
complete reports; before/after static shell inventory and actual deformed
normals were independently checked as well. Both initial and terminal
endpoints have 17 active pairs, including 4 free-supported contacts. Total
elastic+contact+kinetic energy is nonincreasing. Initial free-force norms
are `2.244833424e-4 N` (κ20) and `4.489666848e-4 N` (κ40); fixed-only
contact energy is included but not treated as a force on free nodes.

| dt (s) | κ (N/m) | Terminal L2 free force (N) | Max free implicit residual (N) | Numerical iterations | L2 terminal position change vs same-dt no-contact (m) | Explicit shell actual pairs/certificates |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1/15360 | 20 | 1.840606434e-4 | 3.173503082e-9 | 3 | 6.770290856e-8 | 18863/18863 |
| 1/15360 | 40 | 3.624525770e-4 | 3.419771526e-9 | 3 | 1.333195486e-7 | 18863/18863 |
| 1/7680 | 20 | 1.321606577e-4 | 2.633022514e-8 | 3 | 1.818280910e-7 | 18890/18890 |
| 1/7680 | 40 | 2.526138027e-4 | 4.458172922e-8 | 3 | 3.475390766e-7 | 18890/18890 |
| 1/3840 | 20 | 7.902456441e-5 | 9.869180706e-10 | 4 | 4.011521193e-7 | 18897/18897 |
| 1/3840 | 40 | 1.419542967e-4 | 1.314732460e-8 | 4 | 7.206192656e-7 | 18897/18897 |

The two nominal stiffness levels at each equal dt have terminal L2 position
differences `6.561664107e-8`, `1.657110147e-7`, `3.194674946e-7 m`.
Every free residual is below the existing `1e-7 N` bound, independently
recomputed from accepted velocity, nominal mass, elastic gradient and
physical-ID contact force. Report pin holding reaction `g_el,pin - f_contact,pin`
and fixed-body proxy holding reaction `-f_contact,body` independently; their
sum balances the net free inertial force within the residual/force-sum guard.
The κ20 smallest-dt full-state and full-receipt repeat is exact. Central
finite differences of the full three-term objective along the actual
free-force direction agree with its independent scalar reconstruction
(max absolute error 1.831e-10 N for the two κ values at the smallest dt).
The assembled contact-force and origin-torque sums are below 2.1e-17 N
and 1.9e-17 N·m, respectively, on these terminal receipts.

The supported-time disabled C2 control at dt=1/960 s and initial inward
velocity 0.05 m/s reproduces the original C2 full receipt, positions and
velocities bit-for-bit, including both actual geometry/shell and swept
receipts after #318. A preliminary active κ20 incoming control on the
prior C3a-only base at that same dt exhausted a separate 32-iteration
attempt without converging; no step was accepted. Do not generalize the
fine zero-velocity proof to an impact or frame-scale solve. A real hard-contact trial on body 3373/cloth 545 is
rejected by the static objective and numerical-to-proposed sweep (potential
contact lower bound 0.99755859375 of that proposal), with exact state
rollback. At dt1/60, a one-iteration active control also refuses a real
ambiguous support on body face 3221/cloth face 513 (`DistinctClosestSupports`),
shortens its candidate and then refuses the residual budget without commit.
The optimizer guard has a separate negative demonstrating that a failed
line segment retries from the unchanged previous iterate.

This experiment deliberately does not establish friction, multi-layer
folding, real textile calibration, contact pressure, moving-body active
contact, full VBD, host support or usable frame-rate simulation. The
fine-grid results above reproduce the first local C3b proof after integration with the actual stronger deformed-shell gate (#318), with both
explicit shell and middle receipts independently verified.
