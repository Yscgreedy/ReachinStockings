# 固定参考坐标的薄壳样片（#254）

在材料坐标系中检查膜能、弯曲能及其响应，参数为标称值。

`reachin_geometry::reference_shell` evaluates nominal membrane and bending
energy, their material-frame resultants, and the analytic gradient with
respect to all mesh positions. It is explicitly constructed by the caller;
the existing garment dynamics, pressure, render handoff, export, and
recipes do not use it.

## 输入与约定

- Supply an unwrapped, fixed reference chart `(hoop/course, axial/wale)`
  in metres, CCW chart triangles, and the reference embedding in metres.
  Each material vertex must have one connected interior or boundary
  face fan. Separate pieces can share positions, not material vertex IDs.
  Stable material vertices are the caller's responsibility. The solver
  does not infer physical seams or use render LOD coordinates.
- Supply two independent symmetric positive-definite matrices:
  `C` for membrane response in N/m and `B` for bending in N·m. They are
  constant over this coupon; near-singular Cholesky pivots after scaling
  are rejected. No bending value is inferred from thickness,
  GSM, yarn type, wearer measurements, or the scalar legacy stiffness.
- A triangle has frozen chart area `A0` in m². Each nodal bending cell
  gets one third of each incident triangle's `A0`. Both integrals use
  this chart measure, not the changing world-space area. A chart is a
  material domain, not an assumed isometric representation of the
  reference embedding.
- The triangle's deformation gradient `F = Ds Dm^-1` has the world
  tangents `(r_h, r_a)` as its columns. Strain is the difference between
  deformed and rest first fundamental forms:
  `e = [Δg_hh/2, Δg_aa/2, Δg_ha]`. The third component is engineering
  shear `2 E_ha`. Both tensile and compressive strain contribute
  `A0 e^T C e / 2`; no tension-only clamp or change in material domain
  happens upon shortening.
- For bending, recover first and second derivatives with a local
  quadratic fit to chart offsets, using an anchored centre sample and
  deterministic connected neighbourhoods of at most three edge rings.
  Fit in chart offsets divided by their local scale using QR with
  reorthogonalization; restore metre derivatives after solving. This
  avoids squared conditioning from normal equations and retains signed
  mixed derivatives across both triangle diagonals.
- The oriented normal is `n = (r_h × r_a) / |r_h × r_a|`. Bending uses
  the covariant second fundamental form, not principal curvature or
  the components of the shape operator:
  `k = [n·r_hh, n·r_aa, 2 n·r_ha]` in 1/m. The third coordinate
  defines engineering twist. Use the exact same fixed stencil on
  the rest embedding to obtain `k0`. The cell contributes
  `A0 (k-k0)^T B (k-k0) / 2`.
- The result reports energies in J, reference-area means of the membrane
  resultants `C e` (N/m) and generalized bending resultants `B(k-k0)`
  (N·m/m = N), plus the world-space gradient in N. Elastic force would
  be the negative gradient. A pre-curved rest embedding has zero elastic
  energy when moved rigidly. Under proper rigid rotations, resultants
  in the material frame are unchanged and nodal gradients co-rotate.

Construction rejects non-finite coordinates or stiffness, invalid or
duplicate faces, inconsistent edge incidence, split vertex fans, degenerate or clockwise
chart faces, and neighbourhoods without enough independent material
samples to fit curvature. Evaluation rejects mismatched counts,
non-finite positions, degenerate local surface charts, and non-finite
results. It has no mutable accepted state, collision certificates,
global chart injectivity or self-intersection checks. A nonzero finite
energy is **not** permission to accept a simulation step.

## 复现固定样片

```sh
cargo test --locked --release -p reachin-geometry --test all reference_shell:: -- --show-output
```

The release suite uses a 100 × 20 mm reference strip, longitudinal grid
sizes 16/32/64 (4/8/16 transverse), both triangle diagonals, curvatures
0/20/40 m⁻¹ and directions 0°/±45°/90°. The analytical cylinder has
`k = κ (cos²θ, sin²θ, 2 sinθ cosθ)`; the oracle compares the integrated
bending energy and mean resultants to `A0 k^T B k/2` and `B k`.
Convergence must improve at each grid refinement, and the final
refinement, alternate diagonal and analytical discrepancies must be
within 5%. These are **prescribed geometries**, not a solved wrinkle.

Separate checks verify affine compression/shear against an independent
closed-form result, signed reference curvature, proper rotation and
translation, analytic nodal gradients against central differences,
resultant forces/torques under rigid virtual work, and rejected material,
chart or trial data.

## 待验证项

A1 does not integrate VBD or provide a PSD/line-search update, a
compressive instability or wavelength prediction, spatial regions,
material hysteresis, damping, pressure, contact, thickness transfer, or
real-garment validation. A later fixed-domain weak-compression
eigenmode coupon can test selected wavelengths without prescribing the
answer. Production coupling, actual fold profiles and calibration
remain separate (#254, #255, #19). No mass, thickness or physical
material parameter is fitted here.

## Periodic source-backed bridge (C1, #254 / #292)

`reference_shell::PeriodicSourceShell::from_replay` constructs a separate
**worn-incremental** reference from the frozen, certified neutral
`FrozenRimReplay` and its exact nominal material receipt. No existing
`ReferenceShell::new` callers, garment dynamics defaults, or energy
constitutive formulas are changed. It is not a solver, preload equilibrium
calculation, or time integrator. In particular:

- The source identity, stable physical vertices/faces, dense order,
  face-local material corners, and A overlay ledger are preserved.
  Nominal relaxed metric remains I; material-face worn metric C0 is checked
  against the bind embedding. A stores `[C_uu,C_uv,C_vv]`, explicitly
  converted to the shell convention `[C_uu,C_vv,2*C_uv]`. Energy uses
  C*=C0 in consistently evaluated arithmetic and b*=b0 from the frozen
  material stencils, hence exactly zero incremental energy and gradient at
  bind. This is **not** a measured zero-strain garment or prestress estimate.
- Construct directed edge deltas from each local metre-valued chart lift.
  Shared edges must be oppositely oriented, with the same directed delta
  after any common integer-circumference shift of either face. All local
  edges are strictly less than half a turn. Reject inconsistent periodic
  copies, distinct identities at the same wrapped chart vertex, mixed
  winding, invalid face fans, degenerate triangles, disconnected topology and
  malformed/multiply-wrapped boundaries. The tested bridge admits a single
  connected cylinder with two boundary loops of opposite signed unit
  holonomy. No physical seam is cut and no duplicate node is added.
- Within each center's 1–3-ring neighborhood, accumulate directed edge
  deltas along adjacency paths from the center; every induced neighborhood
  edge must agree in that *local lift*, not just modulo circumference.
  A conflict (e.g. a too-coarse tube whose stencil would wrap around the
  cylinder) rejects construction. These offsets enter the same normalized
  QR fit as the open chart. Stencil sample order follows immutable stable
  IDs; no global U cut or absolute modulo distance enters the derivatives.
- The physical winding is unchanged. Uniform positive or uniform negative
  signed chart area is allowed; mixed signs reject. Mechanical areas use
  absolute chart area and the original material-axis r_u × r_v normal
  convention consistently for both bind and trial curvature, independently
  of the outward physical face winding. Mechanical bending cells receive
  the exact summed A supported material area. The original A node masses
  are retained without re-lumping or zeroing boundary/fixed nodes; mass,
  including inverse-mass treatment, is not used by this energy evaluator.
- The construction verifies the periodic chart/adjacency data used by the
  energy. It does not certify arbitrary chart overlap or trial surface
  collision, actual thickness clearance, full-shell dynamic stability,
  kinetic energy, or multi-garment contact.

### C1 receipts and reproduction

```sh
cargo test --locked --release -p reachin-geometry --lib reference_shell::periodic_source::tests -- --nocapture
cargo test --locked --release -p reachin-geometry --test all -- reference_shell:: periodic_wrinkle::
```

The real open-toe Athletic LOD0 neutral frozen fixture builds without a
rank failure: 453 retained physical nodes, 811 faces, chart area
0.144000006331 m², exact A nominal mass 0.004853094791 kg, positive global
chart winding. At bind, elastic energy and every gradient component are
exactly zero; the independently retained C0 and b0 are not replaced by I or
zero curvature. Every physical rim endpoint retains positive mass.
For a small test affine perturbation (not a prescribed trajectory), membrane
and bending energies are 3.062676705210e-5 J and 1.552727092053e-9 J.

| Actual source check | Relative energy error | Max gradient-vector error / max gradient norm |
|---|---:|---:|
| Move chart phase and apply per-face integer −1/0/+1 lifts | 4.43e-16 | 1.94e-14 |
| Reverse dense-node and face order as well | 1.99e-15 | 1.94e-14 |
| Proper rigid rotation and translation of deformed state | 1.18e-13 | 6.70e-12 |

Normalized net force and torque residuals: 3.74e-17 / 2.65e-17.
Central differences at a crossing-seam stable node (95) and a far node
(267, eight adjacency rings away) independently check all six gradient
components; greatest relative discrepancy 5.864e-9 versus 1e-4 threshold.
The near-zero absolute guard is scaled by the largest actual trial
gradient, not a relative division by a near-zero force. At the bind state,
six finite differences produced a maximum absolute 2.467e-12 N versus
the declared 3.436e-9 N guard.

An independent analytical cylindrical radius-stretch control uses
16/32/64 hoop samples and 4/8/16 axial intervals. Its relative membrane
errors are 2.541%, 0.641%, 0.161%; bending errors 9.351%, 2.404%,
0.604%. The intermediate/fine errors improve and the fine grid meets
the predeclared 5% threshold. Uniform global chart-negative winding produces
the same energy and gradients. These are nominal synthetic checks.

Negative controls cover duplicated stable mass identity, inconsistent node
mass, altered worn metric, discontinuous material corner transitions,
a duplicated periodic vertex on a cut seam, ambiguous half-turn,
mixed orientation, degenerate chart face, nonzero local path holonomy, and
rank-deficient local stencils. No rejected topology is fed into a solver.
C1 leaves actual source-bound physical dynamics, mass matrix integration,
preload/relaxed equilibrium, force/contact coupling, and material calibration
to subsequent work.
