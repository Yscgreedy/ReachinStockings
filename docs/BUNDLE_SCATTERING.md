# 分层单丝散射实验（#146）

在 Studio 的「材质 → 渲染 → 纤维束散射 · 实验预览」开启「分层反射与透射」，可再启用「方向分布过滤」对照 [#145 像素过滤](BUNDLE_FOOTPRINT.md)。两项默认关闭，`REACHIN_BUNDLE_SCATTERING=1` 和 `REACHIN_BUNDLE_FILTER=1` 仅设置启动时的初始开关值；单独启用过滤无效。开关只影响当前视口，不修改配方或导出。对照 CPU 参考检查近似误差。

Open Studio → 材质 → 渲染 → 纤维束散射 · 实验预览 and enable 分层反射与透射.
方向分布过滤 additionally enables the [#145 footprint](BUNDLE_FOOTPRINT.md).
Both switches default off. REACHIN_BUNDLE_SCATTERING=1 and
REACHIN_BUNDLE_FILTER=1 set initial switch positions. Toggling does not
modify recipes or exports. The renderer also exposes `set_bundle_scattering(bool)`,
`set_bundle_filter(bool)` and `bundle_status()` for the last material selection.
`drawn_bundle_status()` pairs that status with the recipe revision actually
encoded. Studio clears the status on an edit and reschedules any superseded
frame instead of reporting its result for the new recipe.
A loaded table means the draw is eligible. Individual fragments still require
valid strain measurements and nonzero filament weight. The panel distinguishes
a disabled path, a non-shaded or non-photoreal view, missing reference chart,
unsupported yarn, a ready table and availability of the optional filter.
Only the measured-geometry photoreal filament path changes. Unsupported
recipes and failed coupon construction keep the original shader path; a
successfully built zero-support coupon stays enabled and returns residual.
GGX, fuzz, softboxes, coat, accessories and host exports remain unchanged.

## CPU 参考

For a straight local yarn, query yarn::visibility::Reference at the required
stretch, phase and outward light and view rays. Use reachin_gpu::bundle::modes
with the same Bundle and Record. Pass its full vector to
reachin_textile::optics::bundle::sample with the #62 Filament and matching
rays in T,B,N coordinates (+X yarn at axis_rad zero). This uses #143 signed
helical inclinations unrolled in the tangent plane. It does not reconstruct
the 3D azimuth of individual highlights. The common material is synthetic.

- Define a fixed, direction-independent nominal prior w: core input denier
  divided by its process draft, and each cover's input denier, normalized
  together. Split a layer's prior and conditional coefficients among its
  filaments in their #143 relative proportions. This is a modeling choice,
  not finished helical feed mass, projected first-hit probability or
  laboratory measurement. Direct holes are exactly 1 − coverage. Never
  multiply by the sample bounding rectangle coverage or use its first-hit
  proportions as the nominal prior.
- Let I, O and J be the #144 incoming, outgoing and jointly visible
  conditional fractions of a layer. Let F_L/F_V be the front-facing
  fractions for those rays. Require 0≤J≤min(I,O), I≤F_L and O≤F_V (allow
  only sampling accumulation roundoff). Compute S_L=ΣwI and S_V=ΣwO,
  with distinct pre-escape weights qL=wI/S_L and qV=wO/S_V. The effective
  incident and view reflection coefficients are wJ/S_L and wJ/S_V;
  equivalently qL·J/I and qV·J/O where defined. The view transmission
  coefficient is qV·O/F_V. It approximates another exit and does not
  trace refracted rays through neighbouring filaments. A zero denominator
  gives zero in that channel. When total view support is truly absent,
  the entire covered view budget is residual, not a restored single lobe.
  Conditioning on any nonzero total support does not describe absolute
  captured energy, and need not have a continuous limit when *all* support
  vanishes. The coefficients do tend continuously to zero for an
  individually vanishing layer when other support remains.
- For each atom, use #62 dielectric entry, two-interface Beer transmission
  and one internal return. Scale optical depth along ray d by
  min(4, 1/sqrt(1−(axis·d)²)). This bounded chord proxy is a modeling choice.
  Mode contains signed inclination and the three effective coefficients
  incident_r, view_r and view_t. They already include conditional weights:
  do not normalize them to mass one or multiply them by another weight.
  Their incident sum and sum of max(view_r,view_t) must each be at most one
  up to f32 packing/interpolation roundoff. Cap the reference at 513 modes
  (industrial limit 512 cover filaments plus the core). Accumulate the f32
  per-mode probes and coefficients in f64, rejecting significant excess and
  only bounding upward rounding at the covered-energy boundary; charge
  absorption, blocking and omitted higher-order scattering to residual.
- For explicit CPU layer attribution, component_modes additionally provides
  each atom's nominal_mass and its pre-escape view_mass=qV share. Nominal
  mass sums to one; view_mass sums to one when view support exists, else
  zero. Supported layer residual is its allocated covered energy minus
  its returned T/R. If S_V=0, the covered residual is unassigned to any
  supported component; do not fabricate a nominally distributed visible
  mass. The angular channel uses the incident reflection coefficient times
  the incident #62 reflection budget and truncated cylinder lobe including
  N·L. Do not add that density to the view budget. Swapping outward L and
  V exchanges the conditional reflection coefficients, but this is not a
  claim of physically reciprocal/unbiased projected transport.
- Inputs use #62 unit front rays, finite tilt, unit-interval effective
  coefficients and IOR 1 to 10. Studio uses conditional specular with
  surface_cover once. The CPU and compute coupons include coverage directly.

## 预览近似

One axial core and one mean signed tilt per cover. A 240-byte uniform caches
a straight coupon at stretch 1 and phase zero. Its 15 vec4 rows are three
normal rows [angle, LR, VR, VT], then four anchors per layer (along 30/60°,
across 30/60°). Each anchor is [LR, VR, LT, VT] for incident along the positive
axis and opposite outgoing. Build exactly five visibility records with 512
samples per strand. The incident and outgoing marginals already supply both
roles, including their front-facing fractions. No extra ray queries for
swapping the roles. The measured garment yarn axis is an unoriented director. Average both
directed lifts of each raw anchor: R=(LR+VR)/2 for each role and
T=(LT+VT)/2 for the view-exit proxy. This is a convex mixture of two
complete support allocations, not an arbitrary direction-sign selection.
It loses oriented side asymmetry in the preview but is invariant when the
half-angle representation reverses the axis; the full oriented CPU
reference still retains its distinct roles. Then interpolate convexly in
projected half-difference length and squared transverse fraction, clamping
beyond the last node. Use mirrored view for the view budget and each actual
light for the direct lobe. Both view coefficients come from the same
mixture, not a frozen incompatible T allocation. The preview does not
expose per-component mass attribution.
The explicit active uniform bit distinguishes a valid all-zero table from
an absent/unsupported table. The remaining Studio paths still apply local
coverage, tension, roughness, dye and lighting. The first eligible frame builds synchronously and may stall.
The renderer caches one industrial specification and its successful or failed
build. Disabling zeroes the draw inputs without discarding that cache.
Industrial edits invalidate it even while disabled. Ineligible views skip
construction. No persistent recipe or ABI changes.

## Garment checks and angular controls

The GPU test instruments the actual plain-knit fragment at 256². Neighboring
pixels receive coverage 0, 0.25, 0.5 and 1 after chart derivatives. It checks
the sum of the four energy terms, 1 − coverage plus the covered share of unit
transmission, the conditional key lobe before compositing, and the final
pre-tonemap color with a single application of coverage. Alternate rows at
partial coverage deliberately multiply the last term twice. The test requires
hundreds of detections of this fault in each filter mode. Binary16 negative
tags separate the samples from background pixels. Lace, cutouts and dense
overlays are outside this probe.

The original in-plane DCY scan shows one peak. A second synthetic control
holds one ray in YZ at 30° and sweeps the other in XZ. For two equally
weighted, unoccluded axes at ±a the longitudinal centers satisfy
sin(theta) = ±0.5 tan(a). With the #100 material, ±2° still gives one peak.
At ±30° the view sweep resolves peaks at ±16.5° and the light sweep at
±16° on a 0.5° grid. This tests separability under known conditions and
does not establish that a physical double cover produces two highlights.

## 复现与验收

```powershell
$env:REACHIN_REQUIRE_TEST_GPU="1"
$env:REACHIN_BUNDLE_PAIR="$PWD/target/bundle146.png"
cargo test --locked --release -p reachin-gpu --lib bundle -- --nocapture --test-threads=1
cargo test --locked --release -p reachin-gpu --lib filament_ -- --test-threads=1
cargo test --locked --release -p reachin-gpu --lib uniforms_struct_is_16_byte_aligned
cargo test --locked --release -p reachin-textile --lib
cargo test --manifest-path apps/reachin-studio/Cargo.toml bundle_preview
```

The optional pair shows single axis on the left, layered on the right.
#100 flat coupon material [121,66,0], IOR 1.54, roughness 0.35, #62
spread 0.048. DCY 7F per layer at S 900 / Z 1800 tpm, 8/12 D.
With visibility frozen at L=(0,0.6,0.8), V=+Z to isolate compression, sweep
−89° to +89° by 0.5° in XZ with the other ray at +30°. Width counts
above-half bins. The single-axis control uses the same chord proxy with
unit escape. Compare full and mean-tilt groups and the interpolated preview
against per-ray BVH records at 0/45/90° azimuth. Integrated directional
reflection is bounded by the matching incident reflection budget. Preserve
the existing absolute error gates (full vs groups 0.01 R / 0.005 T;
per-ray vs preview 0.015 R / 0.02 T; WGSL vs CPU 5e−6), actual GPU
2142-sample parity, fixed repeat, disable restoration, explicit active-zero
and unsupported fallback. Check individual-support epsilon→zero, L/V
role exchange, zero L/V/both, signed phase inclinations, exact reversal
and half-angle branch crossing of the unoriented preview on CPU and
production WGSL helpers, invalid support records, total covered budgets,
1/48/495/510/512/513 transparent, incident-only and mixed-mode cases and
oversize rejection. The previous 96-byte fixed-prior /
conditional-escape implementation used incompatible denominators; its
numerical measurements do not certify this corrected approximation.
Reproduce all results on the corrected source before reporting them.

No claim of real material fit (#19), full scene parity (#22), footprint
filtering (#145) or distinct optical constants per layer (#147).
