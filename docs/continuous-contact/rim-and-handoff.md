# 物理边缘重采样、冻结回放与材料交接（#292）

返回：[实验总览](../CONTINUOUS_CONTACT_EXPERIMENTS.md) · [连续接触与子步检查](../CONTINUOUS_CONTACT.md) · [文档索引](../README.md)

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
