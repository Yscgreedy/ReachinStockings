# Display Scene V1

The export keeps the engineering `stocking_lod*.glb` files in bind pose. Enable
**附导出展示姿势与镜头** in Studio's Export tab or use the CLI for two optional
companions:

```sh
reachin-cli export --recipe design.rsk.json --out package --display-scene
reachin-cli export --recipe design.rsk.json --out package --display-scene \
    --display-camera 1.1,0.9,1.4,0,0.45,0.2
```

- `stocking_display.glb` is a separate display copy of LOD0 with the same
  clothing geometry, materials, skin, inverse binds and morphs. It adds one
  perspective camera and a two-key, constant `ReachinStaticDisplayPose` action.
  It does not replace any engineering GLB. The action makes the pose explicit
  without changing the rig's bind transforms. It contains no walking cycle or
  cloth simulation cache.
- `display_scene.json` records the two asset names, selected static pose
  preset, the complete parent-local joint transforms and the camera's world
  transform, field of view and clip planes. Translations use metres in the
  right-handed, Y-up asset space; quaternions use XYZW. The scene does not
  include the mannequin or any external body source paths.

Studio exports the current orbit camera and the **selected final static
pose**, not a transition midpoint, physics frame or screenshot. The CLI uses
a deterministic camera unless given eye and target coordinates. Orbit cameras
use world +Y as up; vertical, coincident or nonfinite views are rejected.
Turn off Walk Cycle to export a static pose. The option is saved as
`export.display_scene: true`; the off/default state is omitted from recipes.
The recipe does not store the custom camera. For an exact camera replay,
pass the exported sidecar's `camera.eye_m` and `camera.target_m` to
`--display-camera` in that order. A recipe-only CLI replay uses the default
camera.

## Blender

Import `stocking_display.glb` using Blender's native glTF importer. Enable
animation import, select the imported **ReachinDisplayCamera** as the scene
camera. Blender normally activates the imported action; it may append the
armature name to **ReachinStaticDisplayPose**. If the action is inactive,
activate it on the imported armature or unmute its matching NLA track. The action has the same pose at
both keys, so it isn't a time-varying motion. Set the render aspect ratio to
match the source viewport if matching its horizontal framing is important.

This display GLB uses embedded glTF PBR material data. The normal engineering
`import_blender.py` remains bound to the engineering LOD0 and is required
separately for the richer OpenPBR/Optics V1 shader setup. There is no automatic
display-scene lighting reconstruction: the Studio preset is advisory, the
mannequin must be brought in separately, and other renderer settings can
change appearance. This is not a guarantee against skin intersections in
arbitrary poses.

## Other hosts

The descriptor is non-executable data. A host can apply the named joint
transforms to the matching exported rig, convert the camera to its own axes
and units, and separately rebuild lighting. UE import/retargeting is not
automated or verified by this feature. Continue using the engineering GLBs
for rig integration.

## Verification

For a non-bind pose such as Seated, check a real import, pose and camera
transforms, and save/reopen:

```sh
blender --background --factory-startup --python-exit-code 1 \
  --python tools/check_display_scene_blender.py -- package
```

Use a fresh directory when comparing exports; turning the option off does
not remove files from an earlier package in an existing directory.

## Studio sample props (preview only)

The Style tab can independently enable sample heels or loafers, a skirt,
and a round podium or tall stool. All are off by default. These props are
procedural display helpers, not additional editable garment assets. The
available combinations depend on the selected static pose of a bundled CC0
mannequin; heels require the High-Heel pose, and the stool requires a seated
pose. During transitions, walking, or local dynamics, props are hidden rather
than left at the wrong pose. An incompatible or intersecting combination
shows an error instead of silently deforming the body or garment.

The opaque prop meshes cast and receive the Studio key-light shadow map.
Floor contact occlusion is a bounded approximation centered on the actual
selected support geometry. The floor follows the posed support, and a real
podium replaces the Cobalt preset's painted disc. Props are drawn before the
transparent garment's HDR composition. They appear in the shaded beauty view,
not geometry/optics diagnostic views.

The sample shoes are clearance envelopes with an open throat, **not a
pressure simulation**, and the skirt follows static pose bounds rather than
simulating cloth drape. The sample props are saved only in an explicitly
authored Studio recipe (`style.studio_props`); package export strips that
preview setting. Neither engineering GLBs nor the optional display GLB
contain props, and the original stocking geometry, solver, materials, and
exported recipe remain unchanged. There is no automatic Blender or UE prop
export. Real shoe-lining contact and compression need a separate fitted
cavity and mechanical validation.
