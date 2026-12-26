# Render/physical binding experiment (#114A, partial)

A fixed synthetic two-triangle physical strip with two independent UV charts
tests one-way render reference transport. It is not a new runtime feature,
a cloth solver, a body fit, or a change to any physical mesh or clock.
It deliberately tests a *different* question from #111's source-triangle
subdivision: how to consume a reference across multiple coarse poses.

## Reproduce

```sh
python tools/render_binding_experiment.py
python -m unittest discover -s tools -p test_render_binding_experiment.py -v
```

Only the standard library, no assets, network, GPU or runtime switches.
The small fixture grid follows the exact dyadic barycentric convention of
`render_subdivision.rs::ReferenceTriangle`: a source triangle ID and
integer corner weights divided by the common denominator. It is an
independent authored fixture, not a test invoking the actual Rust subdivision
helper or a second general-purpose subdivision algorithm.

## Binding and constraints

- Each render vertex keeps a source face ID, exact dyadic barycentric
  numerators, two dimensionless coefficients along its two source edges,
  and a normal offset in metres (nominal 0–1 mm, not pressure or thickness).
  With posed source corners A, B, C, barycentric weights w, tangent
  coefficients tx, ty and normal distance h, transfer uses
  A + (w1+tx)(B−A) + (w2+ty)(C−A) + h·unit((B−A)×(C−A)).
  This is an explicit piecewise affine tangent mapping with constant
  normal distance, not a physically calibrated thickness law.
- Only authored charts are supported. Verify exact source topology,
  face ownership, barycentric validity, render connectivity and UV
  identity; reject missing, out-of-domain, nonfinite or degenerate
  references. Tangential coefficients must stay inside the source
  triangle and the outward plane-offset interval is bounded.
  These signed offsets are relative **only to each local source plane**,
  not body-distance measurements or arbitrary global collision clearance.
- Two UV charts reference shared physical endpoints/edge independently.
  The authored detail vanishes along the edge; duplicated coordinates
  must remain coincident even when the two faces hinge. Moving both
  sides separately by 1 mm along their local face normals remains
  coincident on the flat strip but splits by ~0.833 mm at the final
  hinge; reject rather than weld UVs or hide the crack. This illustrates
  why nonzero local offsets need explicit edge ownership/compatibility.
  No closed-toe bridge or other unknown chart is inferred.
- Scalar stretch/contact fixture channels are copied by barycentric
  interpolation of the same immutable coarse fields. They are authored
  numbers, **not actual strain tensors, contact forces or pressure**.
  No solver/RestField/optical recomputation occurs. Interpolated skin
  weights are not an equivalent dynamic binding: the explicit 2-bone
  rotation example differs by 35.355 mm from barycentric posed-endpoint
  tracking despite matching interpolated rest positions.
- The known rigid transform preserves detailed sample positions; hinge
  rotation, stretch and shear exercise nonrigid local edge transport.
  Recompute each child geometric face normal from transferred positions,
  reject inward/zero-area children relative to the parent. Coarse face
  normal copying is incorrect for authored nonlinear detail, even when
  zero-offset linear triangles match. This does not establish a smoothed
  vertex normal or Mikk tangent export contract.
- One immutable 4-vertex/2-face state sequence has nine samples at 1/60 s.
  All render budgets consume it; matched dyadic samples (including
  non-corner samples) and nominal channels are stable across the same
  poses. The digest covers positions, exact topology, time and scalar
  fields. This is replay of fixed coarse samples, **not** a timestep or
  dynamics regression of a real solver, nor a sweep/intersection test
  between frames.

## Example result

| Refinement | Render vertices | Render triangles | Max affine tracking error (m) | Max matched prior-budget position error (m) | Max detailed geometric-vs-coarse facet angle |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1× | 6 | 2 | 1.56e-17 | — | < 0.000002° |
| 4× | 12 | 8 | 1.56e-17 | 0 | < 0.000002° |
| 16× | 30 | 32 | 1.74e-17 | 0 | 2.939° |

The maximum authored detail displacement is 1.509 mm at 16×; the coarse
normal component error stays below 6e-18 m and rigid-transform error below
6e-17 m. Seam error stays below 8e-17 m; matched-sample changes across
budgets are zero. Maximum registered adjacent-frame displacement is
13.084 mm at all three budgets; this is not physical velocity validation.
The 1 mm per-face offset seam mutant would introduce 0.833 mm of separation
at the hinge and is refused. Missing or invalid references, changed
connectivity, UV mutation, degenerate coarse geometry, negative and
out-of-domain offsets are rejection controls.

The report includes binding wall time, mean per-frame transfer wall time
(including normal recomputation and checks), and Python tracemalloc peak
including retained frames. Instrumentation affects timings; neither the
timings nor traced Python allocation peak represent a Rust/host memory or
production animation-performance benchmark.

## What remains

Use the actual #111 binding records and provenance-aware shared physical
edge/vertex identities, reference-length strain/contact domains with explicit
unknown classification, #118 signed clearance/envelope data, continuous
actual garment poses and whole-mesh self-intersection/penetration gates.
Closed-toe bridge regions must not be closest-body projected or silently
assigned a questionable ref. A real animation binding needs separate
normals/tangents and skin/export policy (#97); storing per-sample offsets or
adding triangles must not alter physical integration. Test rest, bent knee,
crossed leg, heel and ankle motion against fixed physical trajectories and
contact fields with true CPU/GPU memory/per-frame measurements and fallback.
No production behavior or issue closure is justified by this experiment.
