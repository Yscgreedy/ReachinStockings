# Nominal constrained compression coupon (#255, local step)

`reachin_geometry::compression_coupon` solves a synthetic single-arch
equilibrium using the actual [fixed-chart shell](REFERENCE_SHELL.md), not a
prescribed wrinkle curve. It is an explicitly constructed, opt-in verification
fixture. The garment solver, render/export path and production defaults do not
call it.

## Boundary conditions and objective

- The immutable material rectangle has a defined relaxed length and width in
  metres. Its zero-energy reference embedding is planar and unstretched.
  The example 100 × 20 mm rectangle has 16×4, 32×8 or 64×16 cells. The
  supplied worn span is a separate datum, not a replacement rest metric.
- Endpoints are pinned at `(0,0)` and `(span,0)` in the x/z plane; the full
  rectangular width remains fixed. Every transverse row shares the same
  interior x/z DOFs. This restricted plane-strain arch permits longitudinal
  redistribution and normal displacement, not cross-width warping. End
  normals aren't imposed. The plane beneath z=0 is simply a domain constraint,
  not a body-contact or thickness model. The material chart stays unchanged
  even when the clamp span changes.
- Membrane and bending energies and analytic nodal gradients come from
  `ReferenceShell::evaluate`. Summing nodal x/z gradients across all
  transverse rows gives the exact reduced gradient; summing right endpoint x
  gradients gives the clamp reaction. The returned residual is a reduced
  force, not an assertion that all the constrained full-shell nodes are in
  free equilibrium. Both coefficient matrices are diagonal in this coupon;
  their independently specified positive entries are not inferred from GSM
  or yarn type.
- In compression a previous accepted arch can seed the next solve, otherwise
  the initial perturbation is a deterministic smooth 10 µm bump for a 100
  mm relaxed strip (0.01% of length). It is not the resulting fold: neither
  the arch width nor its height is specified as a target. A finite-difference
  Hessian of the relaxed shell supplies a positive-definite inverse
  preconditioner to limited-memory BFGS with Armijo backtracking. Positive
  secants only; no gradient sign or physical constitutive law is altered.
- Reject trials that reverse or collapse the projected material segments,
  cross below the datum, or contain nonfinite geometry. The admitted
  extruded monotone graph has no mid-surface overlap. Accept only a resolved
  single arch (or a flat state), a reduced force residual within
  `1e-7*C_hoop*width`, and a positive-definite numerically differenced
  reduced Hessian. These are finite-dimensional engineering checks, not
  a proof of full-shell stability or finite-thickness safety.
- Travel is deliberately bounded to 3% compression and 5% tension relative
  to the relaxed span; these are experiment scope limits, not measured
  textile or contact thresholds. A position outside the graph or a multiple
  arch is rejected. Any failed solve leaves the previous accepted state
  unchanged, including a deliberately exhausted iteration budget. Holding
  the same clamp separation preserves the accepted state exactly.

## Engineering validation

```sh
cargo test --locked --release -p reachin-geometry --test all compression_coupon:: -- --nocapture
cargo test --locked --release -p reachin-geometry --lib compression_coupon::tests
```

The two nominal parameter sets use the same membrane diagonal
(44, 67, 22) N/m. The first uses bending diagonal
(1e-5, 4e-5, 8e-6) N·m and nominal 50 g/m²; the second has fourfold
bending and a separate nominal 200 g/m². Those deliberate illustrative
choices are **not** fits to thin nylon or thick cotton specimens.
Both use the same 102 mm worn span and 98 mm target: 4 mm shortening from
the worn state, only 2 mm shortening from the relaxed state. The flat control
at the 98 mm span has 17.24976 µJ by the independent Green-strain expression.
The 101 mm span is still tensile despite shortening relative to worn; it
remains flat and its reaction agrees with the affine formula.

Illustrative Linux release receipts (last digits rounded):

| Nominal parameters | Grid cells | Peak height (mm) | Half-height width (mm) | Material arc (mm) | Total energy (µJ) | Right reaction (mN) |
|---|---:|---:|---:|---:|---:|---:|
| First | 16×4 | 8.9293 | 65.2878 | 99.9772 | 0.38998 | -0.19681 |
| First | 32×8 | 8.9009 | 65.6629 | 99.9770 | 0.39276 | -0.19841 |
| First | 64×16 | 8.8958 | 65.7286 | 99.9769 | 0.39394 | -0.19903 |
| Second | 16×4 | 8.7724 | 65.2735 | 99.9088 | 1.53245 | -0.78639 |
| Second | 32×8 | 8.7433 | 65.6482 | 99.9081 | 1.54310 | -0.79279 |
| Second | 64×16 | 8.7378 | 65.7135 | 99.9078 | 1.54764 | -0.79543 |

The final two meshes must differ by less than 5% for energy, amplitude,
half-height width, material arc and end reaction, with each absolute
successive discrepancy decreasing. The illustrated differences were under
0.34%; each peak height exceeded the initial imperfection by over 870×.
All six independent solves preserve nominal material mass (100 or 400 mg)
and have reduced residuals at or below 8.8e-8 N. The half-height width is
reported instead of assigning a periodic wavelength to the one finite arch.
The actual material arc is measured in world space, while mass uses only
the frozen reference area and supplied nominal areal density.

The suite compares reduced-gradient virtual work to central finite
differences; for converged equilibria, end reaction must agree with the
finite difference of energy with respect to span. A smooth buckled-branch
clamp-work check integrates the reaction over eight displacement intervals
and compares to stored elastic energy change. The two recorded work /
elastic-change pairs were 1.979679e-7 / 1.979399e-7 J and
7.908943e-7 / 7.909334e-7 J (0.0142% and 0.0049% discrepancy).
Repeated clamp spans and
reversal verify static hold/restoration, not time continuity or hysteresis.

## Still out of scope

No three-dimensional garment trajectory, body pose/skin transfer, finite-
thickness or neighboring-shell CCD certificates, VBD dynamics, time step,
self-contact/multi-fold branch, fabric calibration, artist controls, or LOD/
render handoff. The graph and travel guards intentionally refuse outside this
limited domain; they must not be interpreted as a garment's contact
certificate or true material failure threshold. No comparison with actual
three-body-type knee/ankle/heel trajectories or the legacy static/LBS/VBD
path is claimed. Those remain part of #255/#292/#19 and later coupling.
