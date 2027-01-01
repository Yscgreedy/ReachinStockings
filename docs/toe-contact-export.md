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
Accessories, display scene, render subdivision, external/Generic mannequins,
other cuts, and combined managed Blender knit-axis exports are refused.
A failed guard returns an error, not an apparently successful fallback asset.
This is nominal static cap geometry with the solver's existing bounded guards,
not calibration for textile pressure, every animation or arbitrary external feet.
