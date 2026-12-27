# Blender 5.3 引擎能力记录

查看材质构建时写入的 `engine_capabilities`，手动改节点或切换引擎后需重新核对。

The native managed material records `engine_capabilities` (schema 1) inside its
existing `reachin_optics_capabilities` JSON property. This is a snapshot of the
**generated graph at build**, not a live inspector after manual node edits or a
scene render-engine switch. The receipt records the then-active engine; both
supported engine assessments are available without changing a scene engine.

Each input has three separate fields:

- `requested`: actual ABI field and value, or the adapter default/derived/explicit
  Alpha-visibility policy. Missing ABI input is recorded as missing (`null`), not
  invented as an authored value.
- `mapped`: read back from the actual Principled socket, its stored default and
  link endpoints. A linked socket's stored default is not the evaluated texture
  value. Missing a known Blender 5.3 socket is now a construction error, not an
  apparently successful mapping; the staged material transaction preserves the
  previous material on failure.
- `effective`: source-conditioned support per Cycles and EEVEE. A consumed input
  can still be inactive for a zero-weight lobe, or conditional on texture sample,
  geometry, lighting and actual lobe weight. These are not measured BRDF results.

The source assessment is scoped to official Blender 5.3.0 build
`02f0899d78e3` ([full revision](https://github.com/blender/blender/tree/02f0899d78e374b63e7181d9061e1f7ab03419cc)).
Other builds still report their actual graph readbacks but mark source behavior
unverified. The relevant upstream files are:

- [Cycles Principled closure](https://github.com/blender/blender/blob/02f0899d78e374b63e7181d9061e1f7ab03419cc/intern/cycles/kernel/svm/closure.h#L220-L247): anisotropic roughness and rotation with a valid tangent; [transmission and diffuse/subsurface branches](https://github.com/blender/blender/blob/02f0899d78e374b63e7181d9061e1f7ab03419cc/intern/cycles/kernel/svm/closure.h#L294-L455).
- [EEVEE Principled GPU shader](https://github.com/blender/blender/blob/02f0899d78e374b63e7181d9061e1f7ab03419cc/source/blender/gpu/shaders/material/gpu_shader_material_principled.bsl.hh#L74-L107): explicitly ignores Diffuse Roughness, Anisotropic, Anisotropic Rotation and Tangent (also dispersion and thin film, not mapped in this adapter). It reads the other mapped inputs and [uses Thin Wall in the multiscatter, transmission and subsurface paths](https://github.com/blender/blender/blob/02f0899d78e374b63e7181d9061e1f7ab03419cc/source/blender/gpu/shaders/material/gpu_shader_material_principled.bsl.hh#L129-L176). The GPU node selects multiscatter from the [distribution flag](https://github.com/blender/blender/blob/02f0899d78e374b63e7181d9061e1f7ab03419cc/source/blender/nodes/shader/nodes/node_shader_bsdf_principled.cc#L453-L477).

| Input | Cycles source-conditioned behavior | EEVEE source-conditioned behavior |
| --- | --- | --- |
| Diffuse Roughness | Consumed when diffuse lobe is active | Ignored |
| Anisotropic / Rotation / Tangent | Consumed when anisotropy is nonzero and tangent valid; inactive for zero fallback | Ignored |
| Thin Wall | Inactive when transmission and subsurface are both constant zero | Inactive when both weights are zero and distribution is already MULTI_GGX; otherwise conditional, including multiscatter selection |
| Transmission Weight | Native policy constant zero; Alpha supplies visibility (source recorded separately) | Same policy |
| Coat/Fuzz roughness, color, related weights | Source-conditioned, inactive for constant zero corresponding weight | Source-conditioned, inactive for constant zero corresponding weight |

The native material still builds the same render method, distribution, Alpha,
Optics V1 and texture paths. The receipt reads `surface_render_method`,
`thickness_mode`, `use_thickness_from_shadow`, `use_raytrace_refraction` and Material
Output Thickness; it does not set these or claim EEVEE transparent-shadow,
ordering, or physical BRDF equivalence. Full EEVEE rendered assessment remains
separate, including thickness and transparent shadow A/B.

The legacy generated importer now clears `use_raytrace_refraction` alongside the
already-existing Thin Wall / zero transmission policy only for validated Reachin
metadata, including strictly positive finite denier/stretch power and nonnegative
finite Fresnel beta/absorption. Missing, malformed or invalid sheet metadata preserves the imported
Thin Wall / transmission / refraction state. The test GLB uses transmission 0.42
and records both valid boolean controls and raw/invalid metadata controls; no
change to unrelated imported material options is implied.

Native mesh UV filling uses Blender 5.3's corner-domain `uv_layer.uv.foreach_set`
with the same loop ordering. The independent fixture compares per-corner float32
UV, tangent and sign CRC against the deprecated loop setter **in the test only**,
with mirrored winding and undo/reopen controls. The installed native ABI/GLB
full regression is still a separate required Native CI gate. The new
`tools/check_blender_engine_capabilities.py` runs actual host graph/readback,
mesh and minimal synthetic GLB controls, not a rendered EEVEE or physical GPU
performance test and not a native ABI build.
