# Foot-local geometry diagnostic (part of #117)

This diagnostic observes a triangulated, neutral lower-body reference surface.
It does not replace the existing closed-toe or open-toe algorithm, choose a
garment cut, estimate physical pressure, or identify anatomical toe joints.

## Run

```sh
cargo test --locked -p reachin-geometry --lib foot_frame::tests
cargo run --locked -p reachin-geometry --example foot_frame_diagnostic -- standard standard.svg
cargo run --locked -p reachin-geometry --example foot_frame_diagnostic -- generic generic.svg
cargo run --locked -p reachin-geometry --example foot_frame_diagnostic -- athletic athletic.svg
```

Use fresh output paths. The example normalizes the bundled CC0 input through the
existing OBJ body importer and writes a top-view SVG, not a processed asset.
The independent test reader uses the same positive-index fan triangulation
on the raw, already aligned fixture coordinates and also checks rigid
transforms, unilateral yaw and scale, sparse/absent sides, cylinders, a single
merged bulb, deliberately open cuts, and invalid inputs.

## Contract and limits

- Supply the neutral reference's sagittal-plane origin, up vector and direction
  towards its left, in the same metre space as the mesh. This makes world
  translation/rotation and labels explicit. Upright foot and proximal bands
  are selected relative to body height. Missing, crossing, rotated so far that
  medial/outside direction is ambiguous, or severely posed inputs can fall
  back; this is not a general pose recognizer.
- Independently per side, integrate projected triangle area in the distal
  band, infer its major axis, resolve the sign with ankle-to-tip protrusion,
  and return heel/plantar/ankle support-band centers and local frame. The
  projected footprint integration reduces sensitivity to toe mesh density,
  but the support centers and observed extrema still depend on sampling.
- Candidate sections use triangle/plane intersection graphs keyed by mesh
  edges. A candidate cut is a single simple closed loop; a sustained split
  into closed lateral lobes or a supported width shoulder supplies transition
  evidence. Unsupported, open, intersecting, or nested sections do not count.
- Distal silhouette maxima are surface witnesses of prominence, not one
  witness per biological toe. If peaks or a stable transition cannot be
  distinguished, return a fallback and zero confidence, while retaining
  any reliable partial frame/forefoot measurements. The generic CC0 sample
  can report a valid broad section without an acceptable distal transition.
  Confidence is a heuristic score, not physical calibration or probability.
- This result is diagnostic only. Future #119/#121 work must still validate
  garment closure, preserve the toe envelope, and use #118 clearance and
  penetration tests. A proposed body slice is not a safe garment cut on its own.
