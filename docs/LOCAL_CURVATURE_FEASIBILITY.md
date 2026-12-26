# Actual local curvature feasibility (#110B, negative result)

This read-only experiment asks whether a bounded, robust quadratic fit of the
prepared **piecewise-linear** CC0 reference body supplies a useful curvature
target for the existing stocking triangles. It does not add a production
geometry option. The analytic positive result in #110A assumed a known smooth
sphere or cylinder; that assumption does not hold for a triangulated body.
This tested method is **NO-GO** on the declared cohort.

## Input and reproduction

Use the retained #119B neutral prepared snapshot procedure and exact artifacts
(see that diagnostic's provenance). The script accepts only the three
hash-pinned snapshot manifests in `MANIFEST_SHA` and verifies every named
artifact digest and the prepared stocking vertex/triangle counts before
reading geometry. The snapshots are not included in this PR; do not substitute
a current export or another body and use these same result claims.

```sh
python -m unittest discover -s tools -p test_local_curvature_feasibility.py -v
python tools/local_curvature_feasibility.py --fixtures /path/to/verified/snapshots
```

The directory contains `standard/`, `generic/`, and `athletic/`, each with
`snapshot.json`, `body.obj`, `stocking-lod0.obj`, `frames.json`,
`recipe.rsk.json`. Reference/body positions are normalized metres, Y-up,
and the stocking is the neutral unskinned prepared ABI LOD0 from caller build
`ef67532d0b212f4b16a01951ed0846a7c7e9802b` (library SHA256
`6335ee94d5e879bf271b65d34f0ebd683e22adeb3151c8928ec2e1f0335b54db`),
before the opt-in render budget. This is an actual **previous** prepared
geometry cohort, not a current-main export, not scans, nor a physical fit
measurement. No UV, material, skin, exact source correspondence, or per-vertex
protected-region labels were present in these position-only OBJs.

## Declared limited trial

1. Pre-screen stocking faces entirely within mid-calf height 0.25–0.55 m,
   on one lateral side (absolute X ≥ 0.04 m), outward lateral normal component
   ≥ 0.6, area ≥ 10⁻⁵ m², no exact-position duplicate vertices, two incident
   triangles per edge, and all one-ring vertices within the wider 0.22–0.58 m
   / same-side band. This deliberately excludes foot/toe/heel/cuff areas,
   seams, and exposed boundaries as geometric **surrogates**, not
   certified garment region labels. On each side select one distinct
   pre-screened face nearest each of Y = 0.32, 0.40 and 0.48 m, by absolute
   centroid height then face index. Do not choose on fit error or results.
   Six faces per body, 18 total. Do not retry other faces after rejection.
2. Use one source face at a time, with local orthonormal in-plane coordinates.
   Collect nearby body vertices from aligned (normal dot > 0.65) faces,
   within a bounded normalized patch radius (25–65 mm, 2.5× maximum
   source corner distance, clamped) and 30 mm normal slab.
   Fit a quadratic height graph with normalized coordinate features,
   four iteratively reweighted least-squares steps and median-based
   Huber weights. Require at least 12 distinct vertices, pivot-ratio
   threshold 10⁻⁶, convex support at all three source corners, at
   least eight body face-centroid checks, vertex and centroid RMS
   ≤ 1.5 mm and max ≤ 4 mm. Centroids check deviation from the actual
   PL facets; they are **not independent scanned data**.
3. Compare the same 16 triangle dyadic lattice on each source face
   (15 nodes including three interior nodes). Fixed edges and original
   corners keep their original affine positions exactly, with no
   neighboring face changed. On interior nodes only, try the local fitted
   body height minus its affine interpolation at the three original
   corners, a curvature-only normal displacement preserving fitted-corner
   offset. Reject displacement above 1.5 mm, not clamp or inflate.
4. For each variant use the 15 nodes and 16 fine face-centroids, a fixed
   **sampled** distribution. Intersect the local body chart at each
   point's local XY; reject missing, multiple distinct depths,
   unsuitable orientation or ambiguous degenerate projections.
   Reuse #118 `Surface.distance` and `Surface.inside` for numerical
   nearest distance to the complete triangulated body and its three-ray
   sign/unknown classification. Signed distances are evaluated at
   sampled positions, not a full continuous nearest-distance certificate.
   Require all samples classified outside, minimum sampled distance
   ≥ 0.1 mm, and candidate max sampled distance no more than
   0.5 mm above baseline maximum. These are declared engineering trial
   thresholds, **not physical fit or pressure tolerances**.
5. Check every baseline/candidate child triangle against body
   triangle BVH AABB candidates using conservative separating-axis
   tests (10 nm separation tolerance; possible/unknown contacts reject);
   also against nonincident original stocking faces. Source-face and
   shared-original-index incident faces are excluded from the latter
   due to intended shared-edge/vertex contact. This does not certify
   adjacent self-overlap, whole stocking topology, other modified
   patches together, or arbitrary motion. No child flip is allowed.
   Report reverse local-body registered samples' unsigned nearest
   distance to the isolated patch only, not to the whole garment.

This test does not export or insert the candidate into the mesh.
In particular, it does not add T-junctions to adjacent faces, smooth
across a seam, carve a closed-toe bridge, or change the solver.

## Actual results: all 18 fallback

| Snapshot | Pre-screened faces (both sides) | Trial faces | Accepted | Rejection reason |
| --- | ---: | ---: | ---: | --- |
| Standard | 242 | 6 | 0 | 6 sample gap envelope increases |
| Generic | 284 | 6 | 0 | 4 sample gap envelope increases; 2 insufficient fit vertices (11) |
| Athletic | 202 | 6 | 0 | 4 excessive local body fit residuals; 2 displacement > 1.5 mm |

Ten trials reached both complete, same-density comparisons. In these:

| Per-patch metric (range across completed trials) | Linear | Attempted reconstruction |
| --- | ---: | ---: |
| RMS local fitted-height target error (mm) | 0.538–0.890 | 0.391–0.593 |
| RMS registered gap vs affine original-corner gap (mm) | 0.063–0.104 | 0.235–0.449 |
| Max sampled signed Euclidean gap per patch (mm) | 1.400–2.504 | 2.249–3.008 |
| Matched chart fitted-vs-actual PL height RMS (mm) | 0.821–1.801 | same prospective body fit |
| Known outside samples of 310 | 310 | 310 |
| Possible body triangle intersections (480 AABB pairs) | 0 | 0 |
| Possible nonincident stocking intersections | 0 | 0 |

Each of the ten candidate maxima **increased** by 0.504–1.235 mm; all
violate the predeclared 0.5 mm allowable increase. The other eight trials
stopped before a complete comparison; their unknown, unsupported or
over-budget measurements are not successful zeroes. Athletic failed
centroid-fit RMS examples are 2.141 and 2.768 mm; its other two mirrored
trials exceed the displacement cap at 1.577 mm. Do not generalize 310
classified samples into full continuous clearance. The trial's body
intersection tests are bounded numerical conservative pair observations.

Moving the surface toward its own fitted target makes the *fit proxy*
better, but moves it away from the actual prepared body gap in this
cohort. No candidate passed and none was committed to a garment.
Do not loosen the gap or fit thresholds to turn this particular
result into success.

## Next necessary evidence

- A genuine higher-density smooth reference with known correspondence
  and uncertainty envelope, distinct from a fit to the same coarse PL
  triangles. Fit residual should be smaller than the available clearance
  budget before attempting a trust-region correction. A smoother-looking
  normal alone is not evidence of geometric improvement.
- Authoritative, per-corner source/material/UV/seam and explicit protection
  labels (cuffs, open toe, closed-toe wrap/bridge, etc.); the position-only
  geometric screen is insufficient. Use #111 source reference mapping,
  the same physical/release endpoint provenance, #97 final tangents.
- Constrained curvature reconstruction that is rejected when it cannot
  meet real body/offset constraints, not global expansion or arbitrary
  nearest-body projection. Check full all-triangle body/garment and
  self-intersection, continuous signed/margin distances and reverse
  distributions against a valid reference, multiple body/pose cohorts
  (neutral, bent knee, seated crossed, heel), and protected boundaries.
  Retain the linear/canonical fallback and actual physical state.

This is a negative feasibility experiment and does not close #110.
