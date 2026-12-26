# Native OpenPBR mapping audit (#99)

The following pre-change baseline at 7f6eba70 is historical evidence, not
an active compatibility claim. Blender 4.x is retired; current native CI
targets Blender 5.3.0. It documents where supported values
actually enter each native stocking material. A value appearing in the Rust
surface, C ABI, a node default, or a receipt is not proof of shader response.
This audit does not implement new controls and does not close #99. For the current Blender 5.3 native Specular Tint
adapter, controlled native response, managed GLB UV basis and GLB/MaterialX/USD
delivery bounds, see [the later exchange audit](BLENDER53_EXCHANGE_AUDIT.md).
The baseline paragraphs below are intentionally historical.

The machine-readable matrix is
[validation/openpbr-mapping-v1/baseline.json](../validation/openpbr-mapping-v1/baseline.json).
It names four routes: Studio Photoreal, Blender Principled, UE Substrate, and
UE Default Lit (no Substrate). Some Studio style-specific exceptions are
annotated rather than generalized to its NPR pipeline.

## Current gaps and precedence

- **Main roughness:** Blender and both UE routes take linear ORM.G, including a
  literal zero channel, before falling back to the compiled scalar when the
  texture is absent. The Blender scalar default is .35 if the field itself is
  absent. Studio's procedural stocking shader does not sample ORM.G for
  this; its scalar is changed by live tension, weave, grain, and normal
  variance. A single knob can drive both routes, but identical scalar readback
  does not imply identical per-pixel effective roughness or highlight width.
- **Base reflection:** Studio currently derives F0 from IOR and does not pack
  the shared specular weight or tint for this path. Blender reads IOR but
  leaves Specular IOR Level at its native default (.5 in the tested builds)
  and leaves Specular Tint untouched. UE Substrate scales the dielectric F0
  by weight and RGB tint before metallic interpolation; Default Lit divides
  the scalar dielectric result by .08, clamps it, and cannot carry RGB tint.
  Driving F0 to zero is not the same as disabling a lobe at grazing angles.
  Treat base lobe gain, IOR, and coverage as three separate concepts; do not
  multiply the entire material or its opacity by reflection weight.
- **Coat/Fuzz:** Blender assigns available Principled Coat and Sheen sockets.
  Studio uses a different secondary model and adds a local silicone
  contribution even if the shared Coat Weight is zero. UE's linked second
  GGX is not a layered dielectric coat, and the blendable path can omit the
  second lobe or fuzz roughness. UE Default Lit has neither. A successful
  material compile or a connected pin is not sufficient to label a
  path-dependent property as active.
- **Anisotropy:** Studio has a local frame and tension contribution, so a
  zero compiled scalar cannot guarantee isotropy. At this baseline Blender
  uses a UV tangent, and UE links the scalar in its mesh tangent frame;
  missing tangents force zero. Do not conflate scalar strength, a direction
  map, or filtered/no-seam correctness. The optional line field proposed in
  #96 is not yet a mainline dependency of this baseline.
- **Diffuse roughness:** Studio has its own rough diffuse term and veil;
  Blender 4.2.10 lacks the Principled socket, but 4.3.2 and 5.3.0 have it.
  Both UE routes lacked equivalent mapping at that baseline.
- **Opacity:** Blender and UE replace baked alpha with the guarded Optics V1
  result, not multiply it again. Missing/invalid Optics uses baked base
  alpha when available, else scalar fallback. The production Studio shader
  evaluates live coverage/transmission and composites against its scene
  background. The Studio portable-equation parity probe is not evidence
  that its production fragment reads baked Optics V1.

## Baseline probe

Run outside an interactive editor in a disposable process:

    blender -b --factory-startup -t 1 --python-exit-code 1 \
      -P tools/check_openpbr_mapping_blender.py

The script builds through the native add-on's production material builder
on synthetic input and records a versioned JSON record prefixed by
REACHIN_OPENPBR_GRAPH. It checks 32 single-field perturbations, two crossed
texture/scalar ORM cases (including a literal zero G), five opacity cases,
the no-tangent fallback, and absent-data defaults. It checks linked source
sockets and packed linear pixels, rather than treating hidden defaults on
linked sockets as effective values. No original references, DLL, or user
assets are needed. The original baseline was verified on 4.2.10, 4.3.2,
and 5.3.0; the updated graph probe now requires 5.3 and does not skip a
missing Diffuse Roughness. It checks the production mapping
`Specular IOR Level = 0.5 * specular_weight` (not the historical ignored
weight), plus two Thin Wall boolean controls with the same authoritative
Optics V1 Alpha link and zero Principled Transmission Weight. This does
not exercise FFI struct reading, measure the resulting BRDF, or prove
physical transmission. The frozen historical matrix is not rebaselined.

The baseline's Studio and UE matrix entries are source evidence, not runtime
coverage. Keep an observed “missing”, “ignored”, or “path conditional”
classification until the relevant route demonstrates an actual effect.

## Acceptance gates for follow-up

1. **Shared field isolation (#95/#99):** use unchanged base recipe, implicit
   default, explicit null, valid zero where in domain, low/high nonzero, and
   invalid/non-finite. Compare ABI fields, packed uniforms, texture channel
   bytes and geometry hashes. Only explicitly affected data should change;
   e.g., changing main roughness may change the scalar and ORM.G but not
   Optics V1, normal maps, Coat, Fuzz, or geometry. The no-override case must
   preserve the established outputs. Record requested values separately
   from effective values and the derivative limits/modulation.
2. **Runtime source selection:** for every host and material path, report
   field, fixture, source/token, effective value, fallback reason and
   evidence layer. Read the actual linked socket/uniform/expression.
   Contradict scalar and packed ORM.G, omit the texture, and feed an
   authoritative zero texel. Exercise known unsupported sockets and missing
   tangents. Reopen persisted assets in a separate process. For UE, capture
   separate Substrate and Default Lit receipts, plugin/engine build, RHI and
   approximation/support flags without mutating the user's project settings.
3. **Renderer response (#100):** same neutral fixture, camera, gray card,
   linear lights and sample window; fixed light with view sweep, then fixed
   view with light sweep. Measure linear excess specular energy, peak angle,
   half-width and directional contrast. In parallel black/white backed
   captures, derive a background contribution proxy from the linear
   difference and report it separately from highlights. Render with
   reflection-only or response-isolating controls and verify coverage does
   not get multiplied again. Zero Coat/Fuzz needs a nonzero positive control;
   a zero-anisotropy target must avoid the hidden tension addition when an
   explicit override is implemented. Treat invisible linked UE lobes as
   unsupported by the tested RHI path, not as equivalent.
4. **Visual regression (#101/#102):** use the known two fixed poses/cameras
   and multi-frame/angled transparent overlap tests after the component
   checks. Compare linear buffers and display images separately. Do not
   use underlying skin differences or tone mapping as evidence of a material
   parameter's action. Physical calibration remains #19.
