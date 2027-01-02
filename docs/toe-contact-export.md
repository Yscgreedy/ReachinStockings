# Guarded toe-contact export (opt-in)

The existing static toe-contact fit now delivers the normal GLB/OBJ/PBR package.
Generate a neutral closed pantyhose recipe for the bundled Standard or Athletic
body, then run:

```sh
reachin-cli export --recipe neutral-pantyhose.rsk.json --fit-basis target-neutral --toe-contact --out fitted
```

Use a new directory. The same command without `--toe-contact` is the unchanged
baseline. The successful manifest records the CLI option, fitted cap area,
contact gap before/after, and bounded span motion. Its original static contact
report explicitly names the pre-toe geometry basis; it is not a new toe gap
measurement. Import the produced GLB or OBJ as usual. The CLI option is the
reproduction input in addition to the recipe snapshot.

Supported scope: bundled Standard/Athletic, relaxed neutral pose, closed
pantyhose, zero generation thigh squish (target-neutral fit is accepted).
Accessories, display scene, custom triangle targets, external/Generic mannequins,
other cuts, and combined managed Blender knit-axis exports are refused.
A failed guard returns an error, not an apparently successful fallback asset.
This is nominal static cap geometry with the solver's existing bounded guards,
not calibration for textile pressure, every animation or arbitrary external feet.

### Optional LOD0 render density

In the recipe, set `export.render_triangle_budget` to `{"mode":"original"}`,
`{"mode":"4x"}` or `{"mode":"16x"}`, then run the same CLI command. The fit
runs once. A 4× or 16× request linearly partitions every already-fitted LOD0
triangle; it does not project toward the foot again or smooth the silhouette.
Both the GLB and the OBJ carry this render surface. LOD1/2, bake inputs, and
the coarse fit receipt are not refined. The budget receipt names the source
`toe_contact_fitted_lod0` and reports actual triangle count. Existing
subdivision and topology guards still apply. This does not establish new
whole-foot clearance, animated pose safety, or measured contact pressure.
