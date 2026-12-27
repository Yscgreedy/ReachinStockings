# 纱线组分光学（#147）

在配方根节点声明可选组分，旧配方无需迁移。双件穿着顺序见[叠穿光学](ORDERED_WEAR_OPTICS.md)。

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
exp(−coefficient × stretched component chord). The modeled core is the
aggregate core diameter (even for a multifilament input); cover layers use
the mean filament diameter. These are not measured individual core filament
chords. Apply color once before the #146 angular path. All channels share
the same coverage, spread and base axis.

The CPU layered probe consumes #146 support-conditioned `ComponentMode`
rows, not raw escape pairs. Each identifies a component, a fixed nominal
prior mass, the actual conditional pre-escape view allocation qV, and a
Mode with signed angle and three **effective** coefficients: incident R,
view R, view T. The nominal prior is diagnostic, not measured mass or
projected hit probability. qV sums to one when there is nonzero total
view support, otherwise zero. The incident denominator is independent of
the view denominator. Do not multiply any effective coefficient by qV
again or normalize escaped terms.

For each RGB channel evaluate the inherited full-availability unit-mode
filament response, then apply effective view T to transmitted energy,
effective view R to reflected energy and effective incident R to the
separate directional density. Assign only `coverage * qV - R - T` to
that atom's residual; accumulate by component. The response reports the
nominal and view allocations per layer, the RGB layer budgets, the
covered sum, and one global direct hole. With qV > 0 but all escape
coefficients zero, the covered residual remains attributed to its view
support. When total view support S_V = 0, all qV are zero: the entire
covered residual is reported as `unassigned_residual`, included in
`covered.residual` but **not** any named layer. This valid unsupported
state is not a fallback to the shared model and does not invent view
support from the nominal prior.

The nonempty list is bounded to 513 rows (aggregate core plus the
covered-yarn geometry limit of 512 covers; grouped/caller-supplied rows
are also supported within that bound). Component IDs, finite axes/rays,
and valid shared and per-component parameters are required. Nominal and
view allocations are validated in f64, without renormalization (the
shared validator permits 1e-8 deviation of normalized mass sums). Reject
incident coefficient sums above 1 + EPS32 and per-row view coefficients
above max(qV, f32(qV)); EPS32 = f32::EPSILON. Only an upward
round-to-nearest storage difference may be returned to its exact qV
bound. The inherited unit probe is f32; if its R+T overrun is larger
than 4*EPS32*coverage + four smallest positive f32 subnormals, reject.
Within that representational bound, preserve transmission first and
bound reflection to the remaining coverage; do not inflate either.
Weighted atom budgets may reconcile only a further 8*EPS64 times their
coverage-scaled qV for f64 arithmetic. These explicit, local roundoff
bounds do not redistribute or renormalize physical blocked mass.

Accumulate all RGB energies and independent directional contributions
in f64 per layer, form the covered sum from those accumulators and any
unassigned residual, then round the public fractions to f32. Reject
negative/nonfinite fractions or >1e-6 partition deviation from each
layer's coverage-scaled qV or the combined energy budget, including
actual returned f32 fields. RGB transmissions must remain in [0,1].
Directional density is separate and may exceed one; the inherited
#146 nominal approximation is not a reciprocal physical BSDF claim.
This API consumes supplied direction/phase/axis values and does not
establish their upstream geometric accuracy. Host dye,
appearance overrides, coat and fuzz remain outside this CPU reference.
This change does not route layer fields to Studio WGSL, Blender or UE.

```sh
cargo test --locked --release -p reachin-core --lib layer_optics
cargo test --locked --release -p reachin-textile --lib optics::layers
cargo test --locked --release -p reachin-gpu --lib bundle_tests::layers -- --nocapture
```

The dedicated textile command covers 48/495/513-mode transparent energy,
invalid counts/fields and over-budget roundoff, different nominal/view
allocations, blocked versus absent view support, and independent
incident/reflection/transmission roles. The last command runs CPU
ablations with actual #144 geometry and #146 direction coefficients
alongside clear/blocked/unsupported controls, printing the resulting
per-layer and total RGB. Tests check untouched layers, strand centers,
radii, finished denier, coverage LUT, inherited results and per-channel
conservation. The former raw escape-pair API's ablation numbers do not
establish support-conditioned parity, and none of these are new physical
measurements.
