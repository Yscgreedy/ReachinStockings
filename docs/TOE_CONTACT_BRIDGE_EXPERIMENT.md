# Constrained toe contact and bridge experiment (#119A, partial)

This experiment separates closeness at two asymmetric distal peaks from keeping
a bridge across their authored intervening trough. It works only on a fixed,
synthetic forward-height chart. It does not fit a human foot, change export
geometry, replace the toe cap, or implement a calibrated stocking solver.

## Existing baseline and handoff

The production `toe_box.rs::detect_foot_plan` selects the global X side and 66%
of the global Z foot span. `SupportHull::build` uses 256 Fibonacci directions
plus 6 axial directions; each plane encloses all selected toe points with
`normal_offset + 0.6–2.2 mm` directional extra margin (and the old cut ring).
`radius` takes the minimum admissible support-plane radius, clamped to
4–250 mm. Seven rings plus a front ridge close the envelope. The three
smoothing rounds clamp inward motion to the hull; the front seam adds
0.5 mm at its ridge samples. Therefore this is not an active inward
contact solve. These are implemented bounds, **not** measured cloth values.
A real cap is triangulated, so plane-level bounds alone also do not certify
whole-face clearance.

#117A observes independent neutral foot-local axes, a candidate closed body
section and distal peak witnesses with explicit fallback; standard and athletic
each find candidates on both sides, generic falls back on both. Preserve that
distinction. #118A historical selected-face centroid statistics and newer
area-stratified whole-surface nearest distance/parity observations are
complementary but are not this fixture's registered forward distances.

## Reproduction

```sh
python tools/toe_contact_experiment.py
python -m unittest discover -s tools -p test_toe_contact_experiment.py -v
```

No dependencies outside the Python standard library, assets, generated files,
GPU, runtime switches or external inputs. The test uses the observed standard
and generic #117 example axis/status numerically to check orientation and
fallback only. The actual shape solved is entirely authored: a 31 × 17 front
chart with unequal lateral peak locations/heights, a central trough, and
quadratic vertical roll, sampled onto an exact piecewise-linear (PL) reference.
The fixed rim stands in for a protected transition and is **not** an actual
cut loop. Its connectivity is kept intact, but the chart is not a closed sock.

## Objective and constraints

The synthetic initial solution is an enclosing chord-over-two-peaks profile
plus 4.5 mm additive margin, not a replay of the real `SupportHull`. Use
identical lateral/up coordinates, UVs and triangles for initial and candidate.
Only the local forward height may move. Model both sides by the #117-style
explicit orthonormal (lateral, up, forward) axes with known winding, not global
XYZ. The fixture's explicit masks mark near-peak contact cores, bridge interior,
sides and fixed rim. Contact cores deliberately exclude the trough. The solver
returns the original solution unchanged if the observation has fallback,
zero/nonfinite confidence, fewer than two peak witnesses, absent transition,
or is marked open-toe. This gate imitates the typed #117 observation contract;
it does not load, infer or certify real masks from #117.

For each free node impose a registered forward clearance lower bound
(body + 0.6 mm), a common baseline upper bound (no global inflate), a stricter
contact upper bound (body + 2.8 mm) on the authored contact cores, and an
additional lower floor between the two peak anchors (linear chord +
1.15 mm - 2.0 mm allowed sag). Preserve the entire 92-vertex rim exactly.
These engineering numbers are **fixture choices**, not retail hosiery
thickness, physical tension, measured contact or universal fit tolerances.

Minimize a convex quadratic with target-height attraction, first-difference
deviation from the baseline reference slope (coefficient 0.16), and second
difference regularization (0.08). These coefficients and terms are proxies
only: not calibrated membrane tension, actual relaxed rest lengths, nonlinear
strain or physical bending modulus. Gradient descent with projection onto
the box bounds uses a row-sum Hessian step bound. The projected residual
and budget are explicit; return the baseline on nonconvergence or failure
of any output check.

The validation rejects excessive worst second difference relative to the same
initial grid, regardless of whether the objective converged. This is a
fixed-grid height-difference budget, not a smooth physical curvature bound
in 1/m, and does not ensure lower RMS curvature. For this exact matching
PL graph, vertex extrema of registered forward difference bound the entire
triangle (not just its centroid). Positive forward-projected signed area
and unchanged connectivity/UV orientation establish no projected folds or
overlap within this graph. There is no nearest-normal/Euclidean signed
distance, shell enclosure, whole-mesh collision or arbitrary pose certificate.
Region statistics use one area-weighted centroid sample per complete
same-region face; mixed faces are omitted; percentiles are not exact surface
integrals. The JSON includes the exact mid-plane 31-node section for overlay.

## Measured synthetic result (527 vertices, 960 triangles)

81 projected iterations, residual 9.64e-10 m, objective
0.00445679 -> 0.00074257 m². Runtime is a small CPU-only fixed-chart diagnostic
(~0.05 s on the cloud test), not a production solver benchmark.

| Observation (registered +forward) | Initial | Constrained |
| --- | ---: | ---: |
| Contact p50 / p95 (mm) | 4.500 / 5.679 | 1.065 / 1.230 |
| Contact area-weighted centroid fraction <= 2 mm | 0% | 100% |
| Contact maximum node gap (mm) | 6.269 | 1.408 |
| Bridge p50 / p95 (mm) | 19.967 / 26.895 | 15.272 / 21.545 |
| Trough-center gap (mm) | 27.885 | 22.535 |
| Midplane peak-height difference (mm) | 10.000 | 10.180 |
| Minimum continuous registered clearance (mm) | 4.500 | 0.910 |
| Worst / RMS second difference (mm) | 3.667 / 0.729 | 3.667 / 0.934 |
| Maximum outward inflation (mm) | — | 0 |
| Fixed rim movement (mm) | — | 0 |

The worst-stencil budget passes but RMS second difference rises by ~28%:
contact changes are not automatically a smoothness improvement. The chord
floor remains active at the trough. The inflated mutant violates contact and
the upper envelope; the penetrating mutant has -0.2 mm registered clearance;
the nonpenetrating collapsed mutant reaches only +0.6 mm while undercutting
the bridge floor by 21.935 mm. A one-node side kink stays inside all offset
bounds yet violates the second-difference budget (4.881 vs 3.667 mm).
These are rejection controls, not claims on actual feet.

## Production prerequisites

A follow-up must use the *actual* #117 frame and validated transition/peak
region masks, with explicit opt-in only for reliable closed-toe shapes.
Keep the real old support hull and cap topology as rollback, not an assumed
global shell bound after tessellation or smoothing. Establish a trustworthy
local contact chart / self-overlap-free active region across the dorsum,
sole, tip and lateral sides; where it is not single-valued, a 3D constrained
surface method and independently validated collision/clearance are necessary.
A reference-length/strain/bending formulation for a real textile requires
#19 calibration or explicitly nominal engineering assumptions. Preserve the
actual cut ring, use deforming reference and skin/UV/tangent/material
attributes, and recheck normals/areas/topology rather than simply displacing
existing vertices. Use #118 signed bidirectional area measurements and unknown
classification policy, preserve span while reducing contact-region gap,
and require whole-cap enclosure, all-triangle intersection checks, no
self-intersection/flip/cracks and LOD/pose regression. Coordinate with #110:
refining triangles does not itself improve the surface, nor does its analytic
radial certificate apply to a real toe bridge. No production algorithm change
or issue closure is justified by this synthetic test alone.
