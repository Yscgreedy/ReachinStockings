# Posterior knee wrinkle drive V1

This standalone diagnostic extends #50 without changing Studio, Blender add-on,
CLI export, or baked textures. It uses the authored relaxed tube of the #60 CC0
sample and existing #20 triangle strain and #24 knee solve. It does **not** add
a new algorithm for wrinkles, claim a fabric calibration, or drive a production
mesh automatically.

    cargo run --locked --release -p reachin-export --example wrinkle_drive -- \
      validation/asset-v1/black.rsk.json ./knee-data
    blender --background --factory-startup --threads 2 --python-exit-code 1 \
      --python tools/check_blender_wrinkle_drive.py -- \
      ./knee-data/wrinkle-drive-v1.json ./knee-qc --check-frozen --save-blend

Use new output directories. The native CI targets Blender 5.3.0; this writes a metrics receipt
and an optional .blend containing three garment meshes and the two matching
posed bodies. Toggle the objects in the Outliner to inspect each pose.
No external body, recipe paths, calibration specimens, or photography are bundled.

## Data contract

- One JSON file keeps the LOD0 source-index triangles, unwrapped mesh UVs and
  per-face rows together. Positions are canonical right-handed Y-up metres;
  Blender maps (x,y,z) to (x,-z,y), with no winding or V flip. The geometry is
  raw solver LOD0 in the recipe's preview fit, not a tangent-split GLB.
- Poses in order: straight at initialization, bent at 0.90 s on linear blend
  skinning alone, and bent at the **same time and pose** after the existing
  #24 solve. This is not a comparison of two differently fitted assets.
  The original solver's collar/cuff and rest of garment remain kinematic.
- Valid faces have three movable corners inside the same periodic posterior
  knee band used by the #24 diagnostic, with a finite, nondegenerate strain
  sample in all three poses. Outside or undefined rows have null strain, not
  zero strain. Face attributes in Blender carry a separate validity mask.
- Each strain tuple is hoop stretch, axial stretch, normalized shear, and
  area ratio. The two drive channels (bent kinematic, then bent solved) are
  max(0, 1 − axial_bent/axial_straight) and max(0, 1 − axial_bent).
  The first only shortens relative to the worn straight pose; it can be
  nonzero even if the fabric still stretches relative to the relaxed chart.
  Neither is a prescribed wrinkle height, force, thickness, or pressure.
- A legacy recipe with no authored industrial reference returns
  reference_unavailable with null geometry/fields, even if general recipe
  migration can provide a nominal default. Incomplete or invalid recipes
  fail with a diagnostic. The default demonstration uses nominal inputs.

## What the Blender check does and does not prove

Blender recomputes the posed triangle directional strain from its native
positions and loop UVs, checks frozen sample topology and pinned motion, and
records three mesh audits. The paired flex comparison quantifies solved
movement versus skinning, front/side silhouette occupancy on a 2 mm grid,
and degeneracy / MikkTSpace validity. Separate style trim and signed local
body offset counts keep fit and shading concerns visible. The receipt
includes nonregression checks rather than asserting clearance from an image.

Clearance is a nearest-body-face normal offset at each valid patch vertex and
face centroid plus sampled-pose BVH overlap. Concavity, flipped surfaces,
and poses between snapshots are not certified. The outline counts are bare
unoccluded geometry, not a beauty render or a statement of photorealism.
Zero sampled overlap is not a general no-intersection guarantee. An existing
solver issue is reported, not repaired or hidden here. This is partial #50;
it does not establish measured pressure, fabric response, or all-pose trim quality.
