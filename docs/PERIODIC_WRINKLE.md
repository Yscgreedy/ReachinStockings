# Linear periodic strip stability (#254, A2)

The optional `reachin_geometry::periodic_wrinkle::periodic_spectrum`
is a fixed-reference, one-dimensional, linear stability coupon. It
extends the energy conventions in [REFERENCE_SHELL.md](REFERENCE_SHELL.md)
to a transverse-invariant strip with a nominal Winkler foundation.
It does not calculate a nonlinear equilibrium wrinkle shape, change the
existing VBD solver, or produce a garment mesh or texture.

## Reference and units

Use the hoop chart coordinate `x` in metres, period `L`, and (n)
distinct cyclic samples with spacing (h=L/n); the endpoint is not
duplicated. The selected material direction has bending coefficient
(B>0) in N·m. The positive compressive membrane force per transverse
width (P) is in N/m, and the foundation stiffness (K>0) is in N/m³.

For a flat homogeneous reference and uniform compressive prestrain,
the A1 Green strain changes by (z'^2/2) when a small out-of-plane
displacement (z) is applied. The starting membrane resultant in this
direction is (-P). The linearized change in covariant second
fundamental form is (z''). Adding an independent foundation gives
the second-order energy change per unit width (J/m)

```text
(1/2) ∫ [ B (z'')² + K z² − P (z')² ] dx.
```

This is a reduction to one material direction and one displacement
component. It assumes transverse invariance and small slopes; the
other material tensor components, nonlinear membrane relaxation, and
contact evolution are not solved. The foundation is a declared fixture,
not a measured contact pressure or thickness law.

## Full finite-grid spectrum

Use the forward cyclic difference (D_1 z_j=(z_{j+1}-z_j)/h) and
centred second difference (D_2 z_j=(z_{j-1}-2z_j+z_{j+1})/h²).
The assembled Hessian at load (P) is

```text
h ( B D2ᵀD2 + K I − P D1ᵀD1 ).
```

The first instability is the smallest Rayleigh quotient over the
mean-zero space, not over a prescribed single waveform:

```text
Pcrit = min [ B ||D2 z||² + K ||z||² ] / ||D1 z||²
          z not constant
```

Because (-D_2=D_1^T D_1), the circulant operators share a complete
Fourier basis. Its eigenvalues and all corresponding critical loads are

```text
mu_m = 4 sin²(pi m/n) / h²
P_m  = B mu_m + K / mu_m
m    = 1 .. floor(n/2).
```

The implementation diagonalizes this complete finite-grid problem
analytically, selecting the minimum over all (m). Every nonzero
wave count has two independent real phases (sine and cosine), except
at the even-grid Nyquist mode which has only one. Thus the
multiplicities sum to (n-1). The constant mode contributes a
positive foundation term and zero denominator and is not assigned a
finite critical load. Near ties within 64 relative f64 machine
epsilons of the minimum are all reported, rather than claiming a
unique wave count. These are critical-load eigenvalues, not
growth-rate or finite-amplitude post-buckling predictions.

In the unbounded continuum the preferred wave length and critical load
are (2 pi (B/K)^{1/4}) and (2 sqrt(B K)). In a finite period the
critical wavelength is (L/m); the discrete spectrum may choose a
different wave count. Fewer than eight samples per minimizing
wavelength marks the selected mode unresolved. A resolution flag alone
does not guarantee agreement with the continuous result; refinements
and comparison to the actual period remain necessary. Invalid
parameters, fewer than four or more than 65,536 distinct nodes, and
unrepresentable spectra are rejected.

## Acceptance fixture

```sh
cargo test --locked --release -p reachin-geometry --test periodic_wrinkle -- --show-output
```

- (L=0.20\,m), (B=10^{-5}\,N·m),
  (K=B(2 pi/0.025\,m)^4), and (16B) at the same (K).
  The period contains both target wavelengths. Verify the independently
  selected wave counts 8 and 4, wavelength ratio two, and decreasing
  critical-load errors at 64/128/256 grid points.
- Independently assemble elastic and geometric stiffness in the
  mean-zero basis (e_i-e_{n-1}), whiten with Cholesky, and solve the
  entire symmetric eigenproblem by Jacobi rotations. Compare all
  eigenvalues, with multiplicities, on separate odd and even meshes
  of a different period and material. This is not a second evaluation
  of the production Fourier formula.
- Check the sign of the assembled second variation below and above
  the minimum and the constant displacement mode. Test a two-mode
  crossing, nearby unique minima, and an under-resolved Nyquist case.
- Independently evaluate the **actual A1 shell** on a fine open chart
  with nominal homogeneous compression along the hoop chart axis,
  using symmetric (±10\,µm) reference-chart sinusoidal perturbations
  at the spectrum-selected wavelength. For both bending levels, the
  total shell-plus-analytic-foundation energy change must be positive
  below and negative above the discrete critical load; compare to the
  second-order continuum result and interpolate a zero crossing.
  A1 uses its open-chart local quadratic stencils, not periodic
  differencing. This is an additional linearization and sign check,
  not a claim that A1 has a periodic seam or performs eigenmode search,
  and the prescribed small perturbations are probes rather than
  solved folds.

A1 and A2 remain independent opt-in references. Real-space VBD forces,
robust PSD/line-search integration, regions, nonlinear compression,
material-history coupling, solved folds on real garments, and real
material calibration remain open (#254, #255, #19).
