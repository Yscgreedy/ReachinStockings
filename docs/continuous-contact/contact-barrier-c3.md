# 接触势垒（C3a）与固定源接触激活隐式实验（C3b）（#292）

返回：[实验总览](../CONTINUOUS_CONTACT_EXPERIMENTS.md) · [连续接触与子步检查](../CONTINUOUS_CONTACT.md) · [文档索引](../README.md)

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
