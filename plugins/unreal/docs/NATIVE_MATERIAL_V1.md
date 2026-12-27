# UE native material candidate (Roadmap #69)

The #68 geometry-only bridge is the prerequisite. Material generation is explicitly
opt-in using the three **+ Native Material** commands in Tools / ReachinStockings.
The existing three geometry-only commands still preserve the assigned material.
This editor workflow uses a rendering-enabled editor and does not change
project settings or auto-save files. Full rendered three-host comparison and
material response limitations remain part of #69.

## Integration seam

1. MaterialEditor, RenderCore and RHI are private module dependencies. The
   existing shared DLL remains optionally loaded. GenerateCoreMesh has an
   opt-in capture argument (false by default): it binds the additional ABI
   info/material/texture getters, checks capability flags, and captures
   bytes while the owning handle lives. The read closure copies the ABI
   error immediately; the returned FCoreMesh.Material owns its bytes.
   The existing mesh-only caller has not been changed.
2. Build the native graph directly in new, unregistered final packages. Texture
   Source and material editor-only subobjects retain their original final
   package from allocation through save; do not rename transient assets.
   The helper still supports transient objects for controlled shader tests.
   If the mesh or material generation fails, discard only these new objects,
   clear their dirty package flags, and do not register them. Existing user
   assets are untouched.
3. Successful generation registers all material dependencies and attaches
   the MIC to the unique stocking slot. An existing nondefault, unrelated
   assigned material is protected: native opt-in refuses that operation. Missing
   or ambiguous imported stocking slots likewise fail closed.
   Geometry-only generation preserves existing assignments (including a
   native bundle). The user can explicitly select the engine default
   material before opting in. Other material slots are preserved.
   Bundle paths are scoped to the generated mesh and a digest of the copied
   ABI payload plus host graph mode. Same-payload re-generation reuses the
   prior bundle, retaining intentional UE edits; different payloads create
   a new bundle or reuse an older matching one. A foreign/incomplete
   destination reserves a distinct folder, never overwrites it. The digest
   identifies generation inputs, not user-edited graph contents. A reused
   receipt describes the original generation and current ABI warnings, not a
   newly compiled/validated user-edited graph.
   Old bundles remain available for editor undo/redo and are not silently
   deleted. Save the generated mesh and all used material dependencies via
   the editor's normal save commands; the plugin never invokes Save All.
   Undo/redo of regeneration restores mesh and material assignment, not
   deletion of old or newly registered bundle packages.
4. Unlike #68 geometry-only commandlet checks, shader compile validation must
   use rendering-enabled editor / commandlet (e.g. AllowCommandletRendering and
   actual DX12 RHI, not NullRHI). The SDK's RecompileMaterial can return an empty
   error array without a renderer; this helper rejects FApp::CanEverRender false.
   Native compile errors are propagated and a complete game-thread shader map
   for the active RHI is required; finish only staged texture compilation and
   require initialized render resources before use. Inspect actual shader logs too.

## Mapping contract

| ABI data | Native representation |
|---|---|
| BaseColor | Texture2D sRGB RGB, straight linear alpha; no multiplication by baked material base tint |
| ORM | linear data, G roughness, B metalness, R native AO (may be ignored by translucent host; never multiply into base color) |
| Normal | linear RGBA8 texture, source convention converted to UE DX once via G=255-G iff source flag is OpenGL; native normalized tangent-space vector |
| OpticsV1 | linear RGB, R=coverage G=covered transmission B=static opacity. Native material function with exact validity and cosine clamp, using unperturbed VertexNormalWS and CameraVectorWS. Replaces alpha, never multiplies by baked alpha, denier or stretch. Invalid descriptor or missing texture uses BaseColor A; missing base map uses scalar geometry_opacity. Invalid sampled coverage partition or G>R falls back. |
| Sheen/fuzz | When Substrate is enabled, Slab FuzzAmount, FuzzColor, FuzzRoughness. Separate named parameters on the editable native master/instance. |
| Coat | Substrate native secondary roughness lobe weight + roughness, explicitly an approximation, not physical coat interface or exact OpenPBR layered clearcoat. No claim of matching coat color/IOR/darkening/anisotropy. |
| Non-Substrate host | Default Lit Surface Forward translucent; native opacity, roughness, metalness, normal still provided. Sheen/coat absent, scalar dielectric F0 maps to UE Specular (clamped), tinted/high-IOR approximation clearly reported. Project settings remain unchanged. |

Textures copy top-down ABI rows unmodified into BGRA8 UE Source. UV0 in #68
already uses V=1-v_core and preserves U seam >1. U Wrap / V Clamp used once;
no texture UV flip, no handedness flip. Alpha/Optics/ORM must not be sRGB decoded,
no compression alpha discard; reference single-mip uncompressed sampling.
No micro-normal scale guess or bump/displacement effect in this scope. Native
Substrate coverage uses Slab + Weight with thin surface and translucent blend;
other render paths use Opacity. Sorting restrictions / display-grade lighting
remain engine approximations. Blendable GBuffer may ignore secondary lobe or
fuzz roughness. Record actual enabled host configuration and read shader output;
do not infer render quality from graph presence.

## Tests and remaining gate

- Compile and run ReachinStockings.Material.PayloadAndOptics on UE5.9; verifies
  descriptor checks, owned copies, BGRA/top-down marker, GL/DX conversion,
  missing/invalid Optics and normal fallback, and CPU-side #60/#62 angles.
- Run ReachinStockings.Material.NativeGraphWithRenderer with actual RHI;
  expects native compile, editable material function/instance connection,
  source flags/bytes, no-Optics/no-normal fallback, and a 32x32 linear floating-
  point unlit angular coupon that samples the real ABI frozen black texel at
  0/60/75 degrees. Its explicit cosine isolates the shader function; source
  graphs independently use geometry normal and camera vector. A malformed
  sampled RGB partition exercises baked-alpha fallback, and a real second
  oiliness recipe exercises linear ORM G. This is not a beauty, lit-gloss,
  normal/tangent render, or three-host equivalence test.
- Native asset lifecycle tests exercise actual selected-body and bundled workflows:
  default geometry-only generation, user slot protection, repeated opt-in,
  collision-preserving generation, injected post-rebuild rollback, undo/redo
  and A/B/A reuse. Save native packages and verify a fresh renderer process
  reads mesh, editable graph, texture flags and each Source byte. The runner
  requires the exact Automation reports and success markers.
- Add controlled UE optical coupon: same frozen three calf angles, linear
  readback without tone mapping/exposure or lit shading, black 20D and light/
  narrow-gloss fixtures. Compare against shared ABI reference and measured
  Blender/Studio report, not a beauty pixel's apparent brightness. Test a real
  malformed optical data negative; sample view angle and source alpha fallback.
  Capture actual hardware/backend and timings; no claim of physical fabric
  calibration. For fixed-view swept illumination and beauty, keep diffuse/spec
  metrics, region masks, camera, display transforms, and lighting mismatch
  explicitly separated. The existing comparison-v1 scene and 384x512 camera
  are the shared fixture. The #62 numeric filament probe is a synthetic model,
  not a per-pixel brightness target.
- Complete normal/tangent parity, two gloss controls, actual texture format/linear
  sample checks, transparent ordering (front/back and overlap), material modes,
  and error diagnostics before closing #69. No skeletal mesh, Chaos, skin/
  contact dynamics, or runtime shipping support in the first editor material bridge.

## Reproducing the focused native test

Stage the packaged UE plugin with the frozen recipe and CC0 resources using
`stage_plugin.py --with-qa` and the UE BuildPlugin workflow. Run the
PowerShell runner against the packaged plugin, not an existing user project:

    ./plugins/unreal/qa/run_material_qa.ps1 -Engine <engine-root> -Plugin <packaged-plugin> -Out <new-QA-dir>

The runner uses an isolated project and writable cache, the installed UE DDC
read-only when available, actual DX12 SM6, native Substrate, and exact
automation report states plus 63 readback markers. Of these, 12 evaluate
the native opacity function at two angles for open and blocked controls and
four [#232 synthetic inputs](../../../docs/SKIN_COUPLING.md). Another 45 cover
[the #100 grazing sweep](../../../docs/GRAZING.md) on nine inputs. They do not
exercise skin shading, shadowing or translucency sorting. Unreal can exit zero
despite a failing test; the JSON report is authoritative. A cold shader
bootstrap timeout is not a test pass. A dedicated existing QA cache may
be explicitly supplied with -LocalCache for repeated QA only.

Native Win64 UE5.9 BuildPlugin and both material tests passed on a physical
RTX 4060 Laptop GPU (DX12 SM6, Substrate thin Slab+Weight), with the following
linear readbacks using the frozen public black recipe:

| Probe | Reference | Native |
|---|---:|---:|
| transmittance 0 degrees | 0.7843137 | 0.7843138 |
| transmittance 60 degrees | 0.6607585 | 0.6607585 |
| transmittance 75 degrees | 0.5642201 | 0.5642202 |
| malformed partition -> baked linear A | 0.7843137 | 0.7843137 |
| ORM G, oiliness 0.25 | 0.3490196 | 0.3490196 |
| ORM G, oiliness 0.75 | 0.2313726 | 0.2313725 |

An earlier run exposed two newly-created texture placeholders (malformed
partition T=1, glossy ORM G=0); waiting only for the staging texture
compilation and actual initialized RHI resources fixed these without
loosening assertions. The map-free fallback also compiled. These are
controlled **linear material input/function probes**, not a lit specular
lobe, physical calibration, beauty render or complete plugin workflow.

The lifecycle runner adds separate Generate and Reopen editor processes to
the shader/data coupon. These verify persistent native asset contents, not
lit appearance or upload of source imagery. The earlier coupon numbers above
remain the measured phase-one evidence.


### Native persistent material lifecycle evidence

On Win64 UE5.9 (physical RTX 4060 Laptop, DX12 SM6 with Substrate), the
packaged plugin passed both material data/shader tests, the independent
Generate and Reopen editor tests, and their exact automation markers.
The lifecycle checks use only the public frozen recipe/CC0 QA body.

| Test | Result |
|---|---:|
| Material NativeGraphWithRenderer + PayloadAndOptics | 2/2 |
| MaterialAssets.Generate | 1/1 |
| MaterialAssets.Reopen (fresh process) | 1/1 |
| Automation failures / warnings / skips | 0 / 0 / 0 |
| Saved native dependency assets | 14 (two seven-asset bundles) |
| Native selected-body placement error vs independent ABI | max 0.00000395 cm |

Generation preserved the unrelated slot and collision fixture, rejected
missing/ambiguous imported slots and user material overrides, preserved
geometry + material assignment after an injected in-place rebuild failure,
and retained both bundles through undo/redo/repeat and A/B/A reuse.
The fresh process loaded both saved material graphs, verified four byte-exact
native texture Sources per bundle, transfer/channel flags, MIC parameter links
and the Optics function, and reused the persisted packages without dirtying
the material assets. This is asset and controlled material-function acceptance;
it is not a production lit-look/beauty, transparent-ordering, calibrated
material, or three-host appearance acceptance.
## Layered micro normals (opt-in)

The new **Generate … + Layered Micro Normals** editor actions opt in to ABI texture kind 4. Existing geometry-only and native-material actions do not request it and retain their legacy material graph, image settings and content digest. The same generated mesh can switch between its owned legacy and layered material bundles without losing unrelated slots. Layered mode's separately content-addressed bundle adds `TF_MicroNormal` and `MF_LayeredNormals`; the digest includes micro image bytes, image dimensions, tile periods and its graph version. A missing optional map, unusable tangent frame, absent/invalid/non-power-of-two micro dimensions or an unknown kind in an older DLL keeps the legacy normal behavior with a receipt limitation. Other ABI failures still fail transactionally.

- The ABI map is linear RGBA8; the host copies to BGRA, flipping green only for GL input, with no texture-level green flip. Micro data uses wrap on both axes, uncompressed source, averaged mip generation and trilinear filtering. At a 1024² power-of-two texture this is approximately 5.33 MiB of uncompressed RGBA8 data including mips; the legacy path adds no texture or GPU sampling.
- The tile period follows Blender's public recipe adapter: reference plain-sheer counts, effective clamped/open-toe span, f32 frequency and positive half-up count rounding. If the reference period is not usable (including other weaves), the receipt states the nominal 6×6 fallback. This is not a measured fiber period. A non-power-of-two micro map (e.g. 257²) is explicitly skipped, because UE mip generation may clamp source addressing; no hidden resize or altered normal pixels.
- Mesh UV0 has already been reflected to top-left by the static bridge. For tile (uTiles,vTiles) sample `(U*uTiles, 1-(1-V)*vTiles)` with wrap, not merely `UV*tile`; fractional axial phase and derivatives are preserved. The actual UV0 tangent sign is left to the UE mesh shader frame.
- The native material function decodes the detail normal once; Blender's Cycles tangent strength .35 scales the raw detail XY and interpolates Z toward one before normalization. It rotates the detail normal by the shortest arc from the tangent-space surface normal to the normalized macro normal, with antiparallel and degenerate guards. No macro map uses the surface normal as the base. Both native Substrate and Default Lit paths connect this normal; neither changes opacity, coverage, sheen/coat/roughness parameters, geometry, or project render settings. The latter still lacks native sheen and coat.
- Averaged mips and a trilinear sampler provide a filtering policy, not proof of near/mid/far or moving-image quality. No directional map, physically measured scattering, or cross-host gloss matching is claimed by this opt-in. Those remain separate validation and implementation tasks.

Run `qa/run_micro_qa.ps1 -Engine <UE5.9> -Plugin <packaged plugin> -Out <new private QA directory>` on a rendering-enabled Windows editor with a physical D3D12 SM6 adapter. The test runner uses four isolated editor runs: ABI optional capture/default geometry invariance, actual shader coupon (flat, quantized flat, tilted, mirror-reflected vectors, base guards) plus asymmetric periodic GPU sampling (fractional V phase, negative/mirrored UVs and U/V boundary repeats), native legacy/layered asset reuse, and fresh-editor load/readback. Use `-DisableSubstrate` in a separate output directory to verify Default Lit. These shader coupons use controlled constant UV/tangent-vector inputs; they do not by themselves establish world-space mirrored mesh shading, moving-image stability or filtered minification. The graph test follows the concrete FrontMaterial → Weight → Slab normal link (or the Default Lit normal), the macro sample, and the separate opacity link. Continue running the existing native material acceptance script for the unchanged legacy mode.


## Nominal knit direction (opt-in, Substrate)

**Generate … + Knit Direction** requests both layered micro normals (kind 4) and the optional ABI linear RGBA8 knit line field (kind 7) on the same valid power-of-two tile. The existing geometry, native-material and layered-micro-normal actions never request kind 7; their graph and content digest are unchanged. Default Lit retains layered normals and legacy anisotropy with an explicit receipt warning, and does not request or stage kind 7. Missing kind 7 (including an older ABI-compatible DLL or an unsupported weave), a malformed/missing matching micro tile, invalid tangents or NPOT dimensions retain the prior material path. Other ABI failures still fail transactionally. Only a valid captured knit map adds the separately content-addressed `TF_KnitAxis` asset and direction graph version.

- Kind 7 stores coverage-weighted double-angle moments: `(255*RG-128)/127 = (a,b)`; B is coverage, A opaque. It is **not a normal map** and its G byte is unchanged for either normal convention. Keep all channels linear and uncompressed, wrap/wrap, averaged mip and trilinear filtering. Decode after native sampling, with half-angle from the filtered moment; `length(a,b)` scales the authored anisotropy once. B is only an empty-coverage guard, not another coverage multiplication. Zero/cancelled moments, empty coverage or degenerate native frames yield zero anisotropy, not invented oriented highlights.
- The native normal and knit-axis samples share the exact periodic coordinate graph `(U*uTiles,1-(1-V)*vTiles)`. Positive core V is negative UE top-left V, in the actual signed UE tangent basis. Transform the three native basis vectors into world, normalize/re-orthogonalize, recover bitangent parity from native B and project the resultant line onto the existing layered shading normal. Explicit world-space Slab Normal and Tangent each receive the native TwoSidedSign once: UE's Substrate translator applies it automatically only in tangent-normal mode. No change to Optics V1 or independent roughness mapping; no measured yarn strain field or exact cross-host lobe equivalence is claimed. UE's static-mesh vertex factory removes component scale in its tangent frame; this is the signed native rendering frame under that host policy, not a claim of physically sheared UV-derivative reconstruction under arbitrary transforms.
- A valid direction uses the actual FrontMaterial -> Weight -> Slab Tangent and Anisotropy pins. Zero direction retains a finite arbitrary tangent only to keep the shader well-defined, with zero anisotropy. Asset ownership, repeated generation and reopen follow the same material bundle protocol; kind 7 is not read when off.

Native acceptance: `qa/run_knit_qa.ps1 -Engine <UE5.9> -Plugin <packaged current plugin> -LegacyDLL <ABI-compatible pre-kind7 DLL> -Out <new private QA directory>` tests current and prior DLLs; repeat with `-DisableSubstrate` in a distinct output directory. The runner requires a physical D3D12 SM6 adapter and separates actual GPU tile sampling (eight asymmetric phase/wrap points) from real StaticMesh world-axis/strength/normal readbacks on authored mirrored UV/tangent signs, a rotated nonuniform scale case, backface, cancelled moments, low/zero coverage and axial seam. It also exercises unchanged material inputs, actual production graph links, persistent generation and fresh-process reopen. These are controlled nominal direction/readback gates, not a lit beauty, dynamic mip/temporal, forward/translucent anisotropy-visibility, renderer parity or physical calibration proof. The host may omit anisotropic response in simplified rendering, particularly translucent forward paths; do not infer actual light-lobe acceptance from a compiled pin or unlit probe.
