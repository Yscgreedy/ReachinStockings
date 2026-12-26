# Analytic curvature experiment (#110, partial)

This CPU-only synthetic experiment asks whether changing the geometry, rather
than merely adding coplanar triangles, improves an exactly known curved surface.
It is not a body fitter, garment simulation, new export option, or inferred
clearance map. It uses only authored analytic spheres and cylinders; no scanned,
human, rigged or private asset enters this test.

## Reproduce

```sh
python tools/analytic_curvature.py --surface both
python -m unittest discover -s tools -p test_analytic_curvature.py -v
```

The script uses only the Python standard library, creates no output files and
prints JSON. Times describe this diagnostic's construction and certificate
(not the renderer or mesher). The area-weighted RMS figures use four fixed
interior barycentric samples per triangle; they are not exact integrals.

## Experiment and admissible domain

- Use explicit concentric reference and offset surfaces with a known radial
  direction: sphere centered at the origin or finite circular cylinder on Z.
  All source vertices must already lie on the offset reference. Only these
  domains are accepted, with bounded sizes, dimensions and subdivision levels.
- Use one dyadic triangular lattice for both candidates; edge samples have
  canonical source-edge keys and each child has one source-face owner.
  Preserve the old vertices exactly. Closest analytic offset reconstruction
  moves only eligible samples along their explicit reference radial direction.
  It is not a generic closest-body projection or a smoothing/expansion force.
- Fixed original boundaries, protected source faces and all edges incident to
  such faces stay exactly linear, including samples shared with unprotected
  faces. No new geometry can leak across the protected domain. A real toe
  bridge has no such analytic reference certificate: do not run this code on
  it. If even the protected linear patch violates the gap, reject the entire
  candidate rather than move the boundary, overinflate, or claim success.
- Validate oriented manifold connectivity, vertex fans, closure/boundaries,
  nondegenerate outward faces, source-relative winding, and the entire
  triangle's min/max radial distance (including its interior). Vertex-only
  clearance is insufficient. Under these analytic chart assumptions positive
  radial Jacobians and one-sheet coverage (sphere signed solid angle, cylinder
  annulus winding) constrain overlap/folds. Independently check 72 registered
  interior rays per variant for exactly one distinct hit. This is a numerical
  analytic-chart certificate, not a general self-intersection checker.
- Report the forward continuous radial distance bound to the offset surface.
  Reverse measurements are sampled registered radial distances, **upper
  bounds** on nearest surface distance, not exact nearest-triangle distances.
  Facet-normal angles are against analytic normals. No normal-map appearance
  or real-body error is measured, and the final mesh remains piecewise planar.
  For full chart coverage the forward bound also bounds reverse radial
  distance, but not the reverse RMS. Floating-point near-degenerate minima
  are conservatively bounded; invalid geometry is rejected.

## Example execution

Radius 50 mm, offset 3 mm, allowed gap 1–3 mm; cylinder height 120 mm.
Original vs 16x linear vs 16x reconstructed:

| Case | Triangles | Forward bound (mm) | Sample RMS (mm) | Registered reverse max (mm) | Normal angle bound (deg) | Sample normal RMS (deg) | Min clearance (mm) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Sphere original | 160 | 2.7255 | 1.9591 | 2.6346 | 18.454 | 8.259 | 0.2745 |
| Sphere linear | 2560 | 2.7255 | 1.7574 | 2.6346 | 18.454 | 10.098 | 0.2745 |
| Sphere reconstructed | 2560 | 0.1825 | 0.1258 | 0.1747 | 4.756 | 2.034 | 2.8175 |
| Cylinder original | 64 | 1.0184 | 0.8088 | 1.0183 | 11.250 | 5.297 | 1.9816 |
| Cylinder linear | 1024 | 1.0184 | 0.7429 | 1.0183 | 11.250 | 6.460 | 1.9816 |
| Cylinder reconstructed | 1024 | 1.0184 | 0.2198 | 0.4575 | 11.612 | 2.948 | 1.9816 |

Linear splitting changes the distribution of finite quadrature samples, not
the underlying surface. The continuous forward bounds and registered reverse
samples demonstrate this. The cylinder's fixed boundary intentionally
prevents improvement of the global worst distance and slightly worsens the
worst facet-normal angle. RMS and interior errors nevertheless improve.
Reconstruction does not move source vertices or increase the maximum radius
beyond the specified offset. The tight-gap negative cases reject despite
clear source vertices: interior faces or fixed boundary chords violate the
interval.

Next, a production approach would need a provenance-aware, continuous
reference approximation for admissible garment patches, body-distance bounds
and explicit protected cuffs/open-toe/closed-toe envelopes. Verify both
endpoints with #118, exact topology/UV/material/tangent handoff (#97/#111),
clearance and self-intersection checks at neutral, bent knee, crossed seated
and heel poses, and fallback before any public option is enabled. This
experiment does not satisfy those acceptance requirements or close #110.
