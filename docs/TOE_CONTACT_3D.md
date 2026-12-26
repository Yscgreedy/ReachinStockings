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
* Connect adjacent lateral peak witnesses with protected segments. Register
  their actual body edges and interpolate the posed endpoints. Check a
  0.6 mm separation from each segment by separating axes, including the
  full final mesh. This protects the identified peak chords, not every
  possible interdigital curve.
* Minimize a quadratic in inward travels. Terms are contact residual (1),
  linearized edge extension to 98% of current length (0.5), travel differences
  (0.45), and squared graph Laplacian of travel (0.8). Projected gradient
  uses a Hessian row-sum bound and stops below 1e-8 m maximum update or
  rejects at 1000 iterations. The reported residual describes that inner
  iteration, not a physical load. Smooth vectors over physical distance,
  respecting a spatial envelope of local bounds to limit short-edge kinks.
* Validate neutral, A-pose, seated, seated crossed, high heel and squat on
  all three LODs. Check seam connectivity, 0.10 mm swept body clearance
  on changed faces, protected chords, final nonincident self-intersection,
  projected area ratio >= 0.8, area ratio <= 1.2 and normal cosine >= 0.96.
  Halve the conflicting fan's allowed travel and re-solve. Pin it below
  0.15 mm or after 12 passes. Reject if still unsafe at 20 passes or either
  foot fails to improve its original contact set. Keep pins in statistics.

All numerical choices are engineering proxies. The checks do not certify
arbitrary animation, adjacent-face overlap, pre-existing body defects,
skin pressure, shoe fit or calibrated tension. The smoothing stage and
collision backtracking are separate from the quadratic objective.

## Reproduction and measurements

Use fresh output directories. Run the #118 diagnostic on each pair with
identical arguments except the directory, for both sides and LODs 0–2.

```sh
cargo test --release -p reachin-geometry toe_contact::tests -- --nocapture
cargo run --release -p reachin-geometry --example toe_gap_inputs -- baseline
cargo run --release -p reachin-geometry --example toe_gap_inputs -- fitted --contact
python tools/toe_gap_diagnostic.py --body fitted/standard/body.obj --stocking fitted/standard/stocking-lod0.obj --regions fitted/standard/regions.json --samples 512 --near-mm 2 --output fitted/standard-lod0.json
```

The commands produce original and candidate OBJs, recipe and region files,
and a separate toe-contact.txt receipt in each fitted directory. The published
recipe alone does not enable this experiment.

Measured on main 2920db7 plus the #140 geometry helpers and this change.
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
