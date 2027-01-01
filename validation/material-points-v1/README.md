# Sparse material points on posed stockings (#193, partial)

Run from the workspace root with the locked dependencies available locally.

```sh
cargo run --offline --locked --release -p reachin-geometry --example material_points
```

[Release stdout](release.txt) was reproduced byte for byte on x86_64 Linux with
rustc 1.101.0 (4fe83d837), with the opt-in certified inverse added to baseline
`f587c71f2620e342dd965f9c8a66ca12c1a24987`. Legacy floating point boundary outcomes
may differ on other targets. The [example](../../crates/reachin-geometry/examples/material_points.rs)
contains all inputs and runs assertions in Release.

## Inputs and correspondence

Use Recipe::default() thigh-high stockings on standard, generic and athletic
bundled bodies. Generate once per body with provenance. Pose indices 0, 1, 2
are Relaxed, Squat and SeatedCrossed at t=0 with default overrides. Each
body has its own frozen raw LOD0 face and three ordered vertex IDs per leg
and region. The chart addresses are shared across body fixtures by explicit
authoring. No anatomical registration between bodies is measured.

Use #192 PosedFace and track on LOD0/1/2 before tangent splits. Require
original roots, ordered output corners, reverse face origin, valid ownership
and skin. Keep the exact same barycentrics [1/4 − d/64, 1/2 + d/64, 1/4]
for each offset d in [−11, −5, −1, 0, 1, 5, 11] (stdout coverage order).
A synthetic 128 needle by 128 course chart maps these to (u+d, v).
The 256 mm circumference, 64 mm length and region origins are illustrative.
Motion is maximum LOD0 point travel from Relaxed in metres. Only material
coordinates enter drift. No normals, nearest matches or render UV lookup.

| Separate #190 layer | Centre (u,v) | Fixed design |
|---|---|---|
| Ankle | 9,69 | Left heart only, one 8×12 tile clipped to [0,1/8] × [1/2,7/12], right zero |
| Diamond | 0,65 | Argyle 6×9 shifted −1/12 in U across the repeat |
| Back | 0,65 | Same posterior calf face, repeating 64×1 linear stripe, first and last texels on |
| Cuff | 0,65 | Eyelet lace 22×48 shifted −1/384 in V |

Each layer is sampled separately on its local region. Chart U=0 is the
authored seam. Repeat the same physical point with every corner lifted by
128 needles and require identical canonical address and mask. Also check
two-sided U limits at 1e−8 and 1−1e−8 within one 8-bit LSB for the three
wrapping designs. This checks local continuity only.

## Results and limits

* 1,512 forward evaluations (3 bodies × 2 sides × 4 designs × 7 offsets ×
  3 poses × 3 levels). Exact projected reference including winding, leg,
  indices, fractions and mask for every evaluation. Lifted copies preserve
  the canonical address and add exactly one turn. The two calf designs
  deliberately reuse points.
* 1,026 exact 64×64 Preview pixel-centre comparisons passed with cold
  construction and warm reuse. Other points use the checked CPU point
  evaluator only. The seam uses #191 update_with_assets with a synthetic
  data plane. No PNG decoding or texture bake is exercised.
* The certified inverse recovered the full projected reference for all
  1,512 points, including every cuff case the original lookup refused.
  Maximum needle and course drift were both zero. Maximum CPU mask
  difference was zero LSB. The example enforces the proposed limits of
  0.1 per axis and 1 LSB in addition to exact reference equality.
* The unchanged floating lookup is observed separately. On this build
  11 cuff seam inversions returned Unrepresentable and 578 of the remaining
  1,501 results changed at least one integer cell index. Those differences
  are floating inversion artifacts on these exact integer witnesses.
  The CPU workflow checks forward, certified, cache and loss counts.
  Legacy floating counts carry no cross-platform equality requirement.
* Six extra loss controls produced eight invalid lower-LOD bindings (three
  collapsed and five replaced). Missing, degenerate and wrong-owner references
  are unmapped. Explicit legacy UV survives missing reference unchanged.
  Disabling each layer clears a populated preview and returns zero requests
  to the sampler. Ordinary and observed generation agree on all three LODs'
  vertex bytes, indices, quads and squish deltas.

## Certification scope

[PosedFace::lookup_certified_leg](../../crates/reachin-geometry/src/stitch_tracking/certified.rs)
is an opt-in native leg query. Keep the forward track authoritative. The query
accepts only XYZ and the already bound face. It receives no prior address or
barycentrics. After the existing surface checks, it converts each binary64
axis to exact integers on a common power-of-two grid. A nonzero two-axis
minor proves a unique solution. All three equations and nonnegative weights
must hold exactly. After reduction the denominator must be a power of two
at most 2^53. The original chart lookup still validates the reference,
winding and endpoints. A second integer check verifies both affine stitch
coordinates including their fractions and signed U cycle.

Overflow, an unsupported ratio, failure of exact incidence inside the plane
tolerance, and unprovable or unrepresentable results return
`InverseError::Ambiguous`. Keep the previous stable ID on failure. Malformed
surfaces and charts retain validation errors. The leg query excludes patches.
Ordinary rounded world-space observations can be ambiguous even away from
a seam. Exact incidence is a claim about the supplied binary64 bits only.

For an already bound toe or shared saddle face, `PosedFace::verify_patch_point`
requires the original native patch address as well as XYZ. It checks exact
incidence and both affine stitch indices under the same arithmetic budget,
then requires the full address to match. Keep the forward ID on any error.
The synthetic fold test uses the same XYZ on two sheets sharing an edge.
Local projection returns (4, 5) on the other sheet instead of the original
(3.5, 4). At 4 and 3 mm per stitch this is a rest-space error of √13 mm.
Coincident sheets with identical authored addresses still require trusted
face provenance. This check neither searches rebuilt faces nor measures
cross-LOD surface drift.

For all six body/leg pairs, additional controls move the posed point across
the seam and a course edge with barycentric steps of ±2^-20. At fixed XYZ
they translate chart origins by ±1/4 and ±2^-44 around the seam and an
interior integer and require the exact fractional addresses. ±2^-52 shifts
lost in chart arithmetic must be refused, as must a one-ULP displacement
off the face plane. Re-querying the original point retains its exact ID.

Existing lookup, track and default recipes are unchanged. This sparse test leaves
full garment coverage, production static bake, Studio/GPU parity, animated
subpixel shifts, distant linear area filtering, aliasing and physical
calibration open. The legacy textile baker has no PatternLayers input.

## Authored patch query

[locate_patch](../../crates/reachin-geometry/src/stitch_tracking/certified/query.rs)
starts from a native address and the trusted original binding. Supply all
other original bindings for that one patch, including lost faces. The caller
owns completeness and authored corner assignments. Skinning only guards
ownership. The query checks each LOD0 binding, solves in needle/course space
and rejects duplicate faces, shared edges, overlapping hits and a unique
hit on another source. Only then can an exactly retained target return its
ordered weights, original and output IDs, address and verified XYZ. Even a
second hit with an unsupported denominator blocks success. Rounded positions
can fail certification. Keep the original track on any error.

Run `cargo test --locked -p reachin-geometry --test all locate_shared_patch`.
The test authors a two-triangle material domain on eligible Standard faces.
Its diagonal is a material boundary in the fixture. Physical adjacency and
coverage of the generated garment are not assumed.
