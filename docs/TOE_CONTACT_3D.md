# Closed-toe contact on the generated cap (#119)

The opt-in Rust entry point `toe_contact::generate_with_toe_contact` returns
the ordinary asset bundle and a fit report. It runs after normal generation
and existing contact, retaining all original indices, UVs, skin weights,
stretch attributes and LOD budgets. It leaves existing generator, ABI and
host defaults alone. It is a static shape correction, not a pressure solver.

## Domain and safety

* Record the actual constructor range after the cut loop, carry it through
  clipping, wrapped copies and the exact retained representatives of the
  two decimation maps. One variable drives all copies of a source vertex.
  Neither zero UV nor proximity authorizes movement. Keep the cut, first
  adjoining ring, transition and unsupported areas fixed.
* Require both #117 neutral frames, transitions and at least two distal
  witnesses per side. The public generator uses the project's aligned metre
  coordinates. Unsupported feet, open cuts, missing provenance, unconverged
  solves and failed checks return the unchanged original bundle.
* Classify sites in 3D. Compare the closest body point with the closest
  point seen from 10 mm out along a smoothed cap normal. Require normal
  alignment > 0.8 and witness drift < 4 mm for direct attraction. Non-core
  sites are potential spans, not an anatomical label. They receive only
  coupled motion, bounded to 1.6 mm. Core motion is capped at 3 mm. Both
  are limited by excess over a 1.4 mm target and tapered near the transition.
* Connect adjacent lateral peak witnesses with protected segments. #117
  supplies witness coordinates, not source-edge identity. Collect all
  compatible original edges and parameters, and require all interpolated
  witnesses to agree within 1e-8 m under each tested pose before choosing
  the deterministic first edge by ID. Missing or conflicting ancestry
  returns the baseline. Check a 0.6 mm separation from each segment
  throughout the simultaneous displacement, including the full final
  mesh. This protects the identified peak chords, not every possible
  interdigital curve or a true anatomical source edge.
* Minimize a quadratic in inward travels. Terms are contact residual (1),
  linearized edge extension to 98% of current length (0.5), travel differences
  (0.45), and squared graph Laplacian of travel (0.8). Projected gradient
  uses a Hessian row-sum bound and stops below 1e-8 m maximum update or
  rejects at 1000 iterations. The reported residual describes that inner
  iteration, not a physical load. Smooth vectors over physical distance,
  respecting a spatial envelope of local bounds to limit short-edge kinks.
* Validate neutral, A-pose, seated, seated crossed, high heel and squat on
  all three LODs. Check seam connectivity and a conservative continuous
  0.10 mm skin and 0.6 mm chord clearance for changed triangles along
  their **simultaneous linear displacement at each fixed pose**. A
  subinterval's six-endpoint convex hull contains every intermediate
  triangle; a separation axis with margin certifies the entire interval.
  A BVH limits static skin candidates, and inconclusive intervals are
  bisected at most seven times. Inconclusive leaves block, not pass. The
  1e-7 m separating-axis numerical allowance is additional to the
  specified margin. This is a bounded numerical certificate, not exact
  distance or time-of-impact detection.
* Require positive initial-normal projection throughout the linear
  displacement (a quadratic in time). The existing projected area ratio
  >= 0.8, area ratio <= 1.2 and normal cosine >= 0.96 still apply at the
  endpoint. Check the final changed triangles against other faces,
  including common-vertex wedge overlap, same-side coplanar common-edge
  overlap and duplicate faces. Exclude only the face's own ordinal.
  Exact shared geometry points/edges are allowed, with conservative
  angular tolerance and degenerate rejection. This is final-endpoint
  self-intersection checking, not continuous deforming-shell self CCD.
* Halve the conflicting fan's allowed travel and re-solve. Pin it below
  0.15 mm or after 12 passes. Reject if still unsafe at 20 passes,
  a blocked face has no pinnable source ancestry, or either foot fails
  to improve its original contact set. Keep pins in statistics.

All numerical choices are engineering proxies. The checks do not certify
arbitrary animation, intermediate cloth/cloth collisions, complete unchanged
shell/body enclosure, pre-existing body defects, skin pressure, shoe fit or
calibrated tension. They deliberately preserve the original #110 static
single-vertex sweep and its nonincident check; the new guard is scoped to
this #119 opt-in fitter. The smoothing stage and collision backtracking
are separate from the quadratic objective.

## Reproduction and measurements

Use fresh output directories. Run the #118 diagnostic on each pair with
identical arguments except the directory, for both sides and LODs 0–2.

```sh
cargo test --release --locked -p reachin-geometry --lib toe_contact -j1 -- --test-threads=1 --nocapture
cargo run --release -p reachin-geometry --example toe_gap_inputs -- baseline
cargo run --release -p reachin-geometry --example toe_gap_inputs -- fitted --contact
python tools/toe_gap_diagnostic.py --body fitted/standard/body.obj --stocking fitted/standard/stocking-lod0.obj --regions fitted/standard/regions.json --samples 512 --near-mm 2 --output fitted/standard-lod0.json
```

The commands produce original and candidate OBJs, recipe and region files,
and a separate toe-contact.txt receipt in each fitted directory. The published
recipe alone does not enable this experiment.

Historical receipt on main 2920db7 plus the original #140 and #141
implementation, **before** the synchronous/incident/ancestry guard repair.
These are not measurements of the corrected implementation.
Neutral LOD0 area-stratified unsigned median gaps in the #118 forefoot
bands, in mm. The reverse direction has unknown sign on the open shell.

| Body | Side | Sock to body | Body to sock |
| --- | --- | --- | --- |
| Standard | L | 5.505 → 4.871 | 6.766 → 5.973 |
| Standard | R | 5.526 → 4.946 | 6.759 → 5.881 |
| Athletic | L | 5.433 → 4.830 | 6.736 → 5.839 |
| Athletic | R | 5.472 → 4.824 | 6.758 → 5.946 |

Forward P50 and P95 fell in all 12 side/LOD comparisons. Of 6144 fitted
forward samples, 6143 classified outside and one Athletic left LOD2 sample
was ray-boundary unknown. The rightmost forward tip extension on the right
foot barely changed. A reduced median does not imply uniform improvement.

The distinct LOD0 core means, retaining pinned sites, fell from 5.350 to
4.723 mm (Standard, 619 cores, 142 spans, 274 fixed, 83 additional pins)
and 5.351 to 4.689 mm (Athletic, 623 cores, 138 spans, 274 fixed, 85 pins).
Both used 10 passes, about 1.4 s per full release generation locally.
About 83.4% of the original area of LOD0 faces touching constructor cap
sites had at least one changed vertex. This measures changed triangle area.
The earlier 44% measured unique forward projected overlap with a different
denominator. They cannot be interpreted as successive coverage percentages.

Generic lacks reliable #117 transition evidence and retained the baseline
byte-for-byte in the OBJ comparison. Repeated runs matched all twelve
body and stocking OBJ files. No default appearance change is implied.

## Synchronous/incident/ancestry repair receipt

The correction was tested on the exact original #141 owner head
`08741e425912e05947e03c1249e6f9f08b97cf4c`, with its original #140
parent `dee18a4368820543bf799efb0109aa5a83b7b27e`. This is narrower
than arbitrary moving cloth collision or imported-body validation.

The targeted release Rust suite ran 9/9 tests (including the existing
actual three-body fit, open-toe and chord controls). New negative controls:

- Two simultaneously displaced triangles sharing an edge. The previous
  six sequential tetrahedra all clear a 0.10 mm obstacle margin but both
  actual midpoint triangles intersect the tiny obstacle. The new
  interval bound and BVH guard catch the collision. Moving the obstacle
  clear remains accepted.
- Two final triangles sharing only a vertex and overlapping in their
  interiors, including coplanar and noncoplanar cone cases. The old
  nonincident-only query misses the overlap. The new guard catches it,
  rejects duplicate faces and same-side coplanar shared-edge overlap,
  while disjoint wedges and correctly adjacent edge pairs remain clear.
- A pair of crossed neutral original body edges with different posed
  destinations at the same coordinate witness. Both triangle orderings
  now reject conflicting candidate transport; agreeing candidates pass
  and missing candidates fail.
- A simultaneously displaced triangle whose endpoint normal projections
  agree while its midpoint collapses. The continuous projection test rejects.

The actual core-set result retained the observed improvement with the new
guards (same reference recipe controls and actual #141 entry point).
Each model's neutral and five specified pose checks ran across all three
LODs inside the fitter.

| Body | Core mean before/after (mm) | Contacts / spans / fixed | Passes / pins | Reported max span (mm) | Fit fallback |
| --- | ---: | ---: | ---: | ---: | --- |
| Standard | 5.349700 / 4.723128 | 619 / 142 / 274 | 10 / 83 | 1.6 | None |
| Athletic | 5.351456 / 4.688792 | 623 / 138 / 274 | 10 / 85 | 1.6 | None |
| Generic | not fitted | 0 / 0 / 0 | 0 / 0 | 0 | Missing reliable bilateral transition or distal witnesses |

Changed LOD0 triangle area remained 0.024894/0.029833 m² for Standard
and 0.024893/0.029829 m² for Athletic (numerator/eligible denominator).
Inner residuals 9.75e-9 and 9.34e-9 m respectively. The local release
fit calls took approximately 2.70 s and 2.83 s; these are diagnostic
runtimes, not benchmarked production throughput. Generic returned
unchanged generated vertex streams, and the open-toe LOD0 byte parity
test passed. Existing index/UV/skin/unchanged-vertex assertions remain.

The historical #118 area-stratified P50/P95, sign counts and repeated OBJ
exports above were **not** rerun on the repair. They are not claimed as new
results. No native Blender, UE, arbitrary motion, real garment or calibrated
pressure validation is included. Keep #119 open.
