# 惯性壳实验：固定体（C2）与运动源事务（C2.2）（#292）

返回：[实验总览](../CONTINUOUS_CONTACT_EXPERIMENTS.md) · [连续接触与子步检查](../CONTINUOUS_CONTACT.md) · [文档索引](../README.md)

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
