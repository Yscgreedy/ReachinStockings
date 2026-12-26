# Independent component optics (#147)

Optional at the recipe root. Empty lists are omitted on write. Existing
recipes need no migration. An example for industrial-v1 follows.

```json
"layer_optics": [
  {"component":0,"material":"PU","source":"example","ior":1.51},
  {"component":1,"material":"PA66","source":"example","roughness":0.49,
   "absorption_per_mm":[2,4,8],"color_linear":[1,0.5,0.25]}
]
```

The key is the zero-based industrial.components index with an exact material
guard. SCY and ACY have core 0 and cover 1. DCY adds outer cover 2, even
when both covers have the same material name. Plain has one yarn at 0
and uses the existing shared probe without a helical chord. ACY accepts
caller-supplied orientation and escape samples only, with the existing
RMS geometry approximation. No coherent helix is inferred. Duplicate,
out-of-range or stale keys fail validation. Update the overrides when
changing the industrial component list.

Source applies only to supplied fields. measured denotes user measurement,
derived denotes calculation and example denotes a synthetic control. No
coefficient is inferred from a material name. Keep separate provenance for
the inherited shared probe. For mixed sources in one component, record
the combined entry as derived and keep individual measurements in #19.

| Optional property | Unit and domain | When absent |
|---|---|---|
| ior | dimensionless 1–10 | shared Filament IOR |
| roughness | perceptual 0–1 | shared Filament roughness |
| absorption_per_mm | inverse mm, RGB 0–1e6 | shared normal Beer factor |
| color_linear | linear sRGB D65 transmission multiplier 0–1 | white |

Convert encoded sRGB before entry. A value of 0.5 means half linear
transmission. Explicit absorption replaces the shared Beer factor with
exp(−coefficient × stretched mean filament diameter). Apply color once
before the #146 angular path. All channels share the same coverage, spread
and base axis. A supplied mode carries component ID, inclination, mass and
two escape factors. Do not redistribute mass after blocking. The response
reports each component and the covered sum, with one separate hole term.
Directional density is separate from the energy budget. Host dye,
appearance overrides, coat and fuzz remain outside this CPU reference.
This change does not route layer fields to Studio WGSL, Blender or UE.

```sh
cargo test --locked --release -p reachin-core --lib layer_optics
cargo test --locked --release -p reachin-gpu --lib bundle_tests::layers -- --nocapture
```

The second command runs CPU ablations with the same #144 geometry and
#146 material as the renderer tests. It prints per-layer and total RGB.
For the 7F+7F DCY at ±30°, partial visibility and the example coefficients
with IOR 1.62 on outer only, total transmission is [0.64493,0.60648,0.58914].
At zero escape all edits leave only [0.52549,0.52549,0.52549] direct holes.
Tests check untouched layers, strand centers and radii, finished denier,
legacy coverage LUT, inherited results and per-channel conservation.
