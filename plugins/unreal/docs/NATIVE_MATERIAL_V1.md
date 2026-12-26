# UE native material candidate (Roadmap #69)

This is an **editor-side helper candidate**, not an integrated plugin milestone.
The #68 mesh-only bridge is the prerequisite. The candidate is compiled as
a Win64 UE5.9 editor plugin and the bounded physical GPU coupon passes.
#69 still needs asset publication, save/reopen, and complete three-host response comparison.
The helper does not change project settings, modify an existing asset, or write
a package. Do not report material creation/visual acceptance based on #68 mesh
tests alone.

## Integration seam

1. MaterialEditor, RenderCore and RHI are private module dependencies. The
   existing shared DLL remains optionally loaded. GenerateCoreMesh has an
   opt-in capture argument (false by default): it binds the additional ABI
   info/material/texture getters, checks capability flags, and captures
   bytes while the owning handle lives. The read closure copies the ABI
   error immediately; the returned FCoreMesh.Material owns its bytes.
   The existing mesh-only caller has not been changed.
2. Allocate new strongly owned RF_Transient objects in GetTransientPackage():
   base/normal/ORM/Optics UTexture2D only if present (zero absent pointers),
   UMaterialFunction only if Optics is present, UMaterial, UMaterialInstanceConstant.
   Pass them to BuildNativeMaterialStage. Keep all strongly rooted until
   publication. A failed/exceptional stage is disposable; never update an
   existing mesh or material in that case.
3. The caller integrates with #68's existing asset ownership/transaction.
   Rename **all** staged assets into unique plugin-owned package names, retaining
   object references, and clear RF_Transient only at publish. Verify no name
   conflicts. Attach the instance to the stocking slot; do not replace a user's
   unrelated assigned material. Include registry announcements and save/reopen
   for function, master, instance and every used texture. Asset replacement,
   undo/redo and cleanup are caller responsibilities; this candidate does not
   implement them independently in #68. The staging helper refuses non-transient
   or pre-populated targets. A failed publication may not leave a half-created
   user's asset. Retain arbitrary source/recipe values for unsupported mappings.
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
- Add integration tests on #68's actual selected-body and bundled #60 path:
  create native assets, save and reopen, replace a recipe twice, undo/redo and
  failure preserve prior correct asset; verify each loaded Texture2D Source
  bytewise, flags, texture parameters and native graph wiring. Test wrong RGB
  ordering, sRGB Optics, invalid R+B/G>R, and DX/GL asymmetry; unsupported
  geometry/texture/tangent data must fail or degrade visibly. No user material
  edits or project-setting changes.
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
  sample checks, transparent ordering (front/back and overlap), asset lifecycle,
  and error diagnostics before closing #69. No skeletal mesh, Chaos, skin/
  contact dynamics, or runtime shipping support in the first editor material bridge.

## Reproducing the focused native test

Stage the packaged UE plugin with the frozen recipe and CC0 resources using
the existing stage_plugin.py and UE BuildPlugin workflow. Run the new
PowerShell runner against the packaged plugin, not an existing user project:

    ./plugins/unreal/qa/run_material_qa.ps1 -Engine <engine-root> -Plugin <packaged-plugin> -Out <new-QA-dir>

The runner uses an isolated project and writable cache, the installed UE DDC
read-only when available, actual DX12 SM6, native Substrate, and exact
automation report states plus six readback markers. Unreal can exit zero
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
