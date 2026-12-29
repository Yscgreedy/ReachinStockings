# Frozen garment studio (Blender 5.3 / #102)

Measure what changes when **only** a generated material or a stage light changes. This does not score resemblance to a photograph, estimate physical transmittance, validate fit, or stand in for Unreal/Studio.

**CHARCOAL82D** uses the selected Standard CC0 mannequin, standing display pose, perspective camera, heels and podium. **MIST55D** uses the selected Generic CC0 mannequin, seated display pose, orthographic camera, skirt, loafers and stool. Both garments are generated in neutral and posed for display: no physical seated fit is implied. Loafers can obscure the entire instep; report insufficient coverage, not zero change. MIST's historical full-LOD failure and the single frozen LOD0 mesh used now are separate observations. The recipe's export_lods flag alone cannot verify all LODs.

The [public numeric reconstruction](../validation/dual-reference-v1/scene.json) is not the original posed stage. The [two descriptors](../tools/reference_studio/fixtures/) pin existing packed production inputs. No photos, posed meshes, project packages or generated render evidence belong in the public repository. The tube demo below is redistributable and verifies the pipeline, not hosiery appearance.

## Run

Use a Blender 5.3 executable. The capture uses Blender Python and NumPy; independent output audit needs Python 3.11+, NumPy and the official OpenEXR 3.x Python package (validated with 3.5.5; not a runtime dependency of the add-on). Always specify a **new** destination. Use --python-exit-code 1 so Python errors cause a failing process.

    T=tools/reference_studio
    "$BLENDER" -b -t 1 --disable-autoexec --python-exit-code 1 --python "$T/demo.py" -- /tmp/rs-demo --projection ORTHO
    "$BLENDER" -b -t 1 --disable-autoexec --python-exit-code 1 --python "$T/capture.py" -- \
      --fixture /tmp/rs-demo/fixture.json --out /tmp/rs-demo-capture --percent 100 --samples 4 --repeat --runner-source "$(git rev-parse HEAD)"
    python "$T/audit.py" /tmp/rs-demo-capture --fixture /tmp/rs-demo/fixture.json
    "$BLENDER" -b -t 1 --disable-autoexec --python-exit-code 1 --python "$T/host_checks.py" -- \
      --fixture /tmp/rs-demo/fixture.json --capture /tmp/rs-demo-capture
    RS_STUDIO_CAPTURE=/tmp/rs-demo-capture RS_STUDIO_FIXTURE=/tmp/rs-demo/fixture.json \
      python -m unittest discover -s "$T" -p 'test*.py' -v

The full public fixture gate is 15 real captures and 11 tests, with no skips when both environment variables are set. It rejects edited luminance/deltas, role-swapped EXR or PNG with refreshed hashes, a relabeled seed, a missing lane and a rewritten external receipt. Use --repeat when creating the demo capture above. The ordinary portable CI job runs the three fixture/coverage-mask tests from the existing pinned NumPy environment. The native Blender job and CPU OpenEXR environment are on separate runners; the portable job is **not** reported as a render test.

For authorized production inputs, copy the descriptor to a private directory and supply each packed .blend and effective recipe at its specified path. Change paths, never digests, when locating the pinned inputs. The production reference run used 45% of each original camera's resolution, 20 samples and a second seed. Raise resolution/samples for finer visual decisions. Choose --rigs strip for a smoke run and explicitly pass --partial to the audit. Never combine observations from different resolutions, exposure, geometry or seeds into a matched measurement.

### Isolated native material controls

In a dedicated profile with the pinned native add-on installed, run once for **low_oil_no_coat** and once for **roughness_only**. Each run generates via the real plug-in; source vertex positions, faces and all authored UV layers must match before its generated material is attached to the frozen object. The original display pose is restored. Effective textile settings must exactly match the request.

    "$BLENDER" -b -t 1 --disable-autoexec --addons reachin_stockings --python-exit-code 1 --python "$T/prepare_control.py" -- \
      --fixture /private/CHARCOAL82D.json --control low_oil_no_coat \
      --native-lib-sha256 YOUR_VERIFIED_GENERATOR_LIBRARY_SHA256 --out /private/charcoal-low-oil

Add the resulting source.json object under that key in the fixture's sources map, resolving the two paths relative to the fixture (e.g. charcoal-low-oil/control.blend). The **material** lane can be a compound look-development preset; do not interpret it as a single-parameter effect. **roughness_only** applies native primary roughness 0.55. **low_oil_no_coat** sets oiliness=0 and coat_weight_override=0, leaving sheen untouched. A knit-axis switch is **not** a micro-normal toggle. Missing controls are explicitly unmeasured.

## What stays fixed

One normalized 55 W rectangular area light and a fixed neutral world replace the old lighting. Strip and broad share position, aim, power and height; only width changes (0.09 vs 0.80 m, height 1.05 m). Rim uses the narrow emitter from a side/rear position. The receipt stores actual matrix, aim, size, power, color/temperature mode, environment, camera and display settings. Neutral RGB is not a measured color temperature. These are purpose-built diagnostic rigs, not the original photo lighting.

For every comparison, the actual render uses the baseline camera, props, scene and mesh. Alternate packed inputs must match the geometry/stage and supply **only a material datablock**; no manual node edits. Dressed/bare toggles garment visibility. Skirt-shadow-off toggles shadow-ray visibility of named parts while keeping their silhouettes; it does not remove all indirect lighting or occlusion. The repeat lane uses seed + 1 for noise measurement.

Each capture writes display.png (8-bit color managed), linear.exr (32-bit scene-linear Rec.709), and passes.exr (32-bit interleaved multilayer ZIP) from the same render. Actual layer names include “ViewLayer.Glossy Direct.R”, “Glossy Indirect”, “Glossy Color”, “Transmission Direct/Indirect/Color” and “Combined”. Use color-weighted direct/indirect terms for a combined glossy contribution; no pass isolates hosiery fibers alone. Never derive transmittance or a linear value from the AgX PNG.

## A/B/C/D handoff

stage.json records the camera, frame, posed positions/triangles, authored UVs, mannequin/props and scene identity. manifest.json records source pins, poses' original LOD status, runner hashes, rigs and per-observation files, seeds, checksums and region statistics. Share matching (sample, rig, lane, seed) with #95 band profiles, #232 anatomical gradients and #100 grazing diagnostics. Do not bind source faces to a different mesh.

In first-hit.npz, H×W arrays use **top-left [row,column] pixel centers**. Blender image buffers have bottom-left origin; flip once. Stocking ray ownership is geometric (including props and occluding legs), not an antialiased alpha matte.

| Key | Meaning |
| --- | --- |
| owner, bare_owner | First hit: 0 none, 1 garment, 2 body, 3 prop. Bare is independently cast without the garment. |
| paired_skin | Only 1→2 is a genuine dressed/skin comparison. |
| side, region | 0 unclassified; anatomical left (+rest X)=1, right=2. Zones 1–5: thigh, knee, calf, ankle, instep. |
| source_face, source_triangle, stock_triangle_vertices | Original stock polygon, loop triangle and frozen triangle vertex order. Miss = −1. |
| barycentric | Vertex weights in that order; NaN on miss. |
| abs_ndotv | Absolute posed **geometric face** normal · view; NaN on miss. Not smooth shader normals. |

On these known meter-scale +Z-up source stocks the lower region boundaries are 0.54/0.40/0.17/0.087 m; the instep proxy is below ankle, above 0.005 m and toward −Y (y < −0.015 m). Side centerline ±0.006 m is deliberately unclassified. They are engineering bins, not universal anatomical landmarks. Each side/region stores first-hit and genuinely paired counts, signed mean RGB delta vs bare and P05/P50/P95 scene-linear luminance. Fewer than 16 paired pixels is insufficient and yields null measurements. The audit outputs the nearest actually covered pixel to each region's median as a track anchor. Use a matched repeat to distinguish plausible changes from sampling noise.

## Promotion and limits

For a handoff, pass --expected-manifest-sha256 from the independently retained producer receipt. The audit decodes EXR pixels, checks actual host samples, verifies identical single/multilayer Combined pixels, recomputes every ROI statistic against its matching bare frame, and binds the PNG and both EXRs to the measured pre-render role using their invisible Note metadata. When a noise-floor repeat is requested, identical decoded repeat pixels are inconclusive, not evidence of an independent measurement. Private raw renders may contain source paths in metadata.

Keep existing baselines. An unfinished, missing, mismatched, wrong-format or incomplete-light capture is not accepted. host_checks.py independently projects up to 1,000 source intersections through Blender's camera projection; maximum allowed error is 0.02 px. Data/recipe identity, mapping, scene mismatches and render failures are separate causes; any failure needs a new destination, not an overwrite. Use equal stage signatures/rigs/seed/package for paired changes. A materially different scene, sample count, near/far camera, UE/Studio run or measured textile calls for a separately named cohort. Only Blender fixed-view evidence is produced here.
