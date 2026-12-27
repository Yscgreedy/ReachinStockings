# Fixed-chart shell reference (#254, A1)

`reachin_geometry::reference_shell` evaluates nominal membrane and bending
energy, their material-frame resultants, and the analytic gradient with
respect to all mesh positions. It is explicitly constructed by the caller;
the existing garment dynamics, pressure, render handoff, export, and
recipes do not use it.

## Inputs and conventions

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

## Reproduce the fixed coupons

```sh
cargo test --locked --release -p reachin-geometry --test reference_shell -- --show-output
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

## Remaining work

A1 does not integrate VBD or provide a PSD/line-search update, a
compressive instability or wavelength prediction, spatial regions,
material hysteresis, damping, pressure, contact, thickness transfer, or
real-garment validation. A later fixed-domain weak-compression
eigenmode coupon can test selected wavelengths without prescribing the
answer. Production coupling, actual fold profiles and calibration
remain separate (#254, #255, #19). No mass, thickness or physical
material parameter is fitted here.
