# ReachinStockings Unreal Editor V1

This is a Win64 Unreal Engine 5.9 **editor** plugin for generating independent,
one-LOD Static Mesh assets. It reads the selected body's LOD0 source
geometry and calls the versioned Rust CPU ABI directly, without Studio, GLB,
or an Unreal runtime dependency on the generator. It uses a default surface
placeholder; the thin-yarn material, texture assets and three-host appearance
comparison belong to #69. Skeletal meshes, retargeting, cloth, collision
generation, cooking and a runtime generator are out of scope.

## Build and install

Use a matching engine/editor build with its Windows C++ prerequisites and a stable
MSVC Rust toolchain. From the repository root, with new staging/package directories:

```powershell
cargo +stable-x86_64-pc-windows-msvc build --locked --release -p reachin-ffi
python plugins/unreal/stage_plugin.py --dll target/release/reachin_ffi.dll --out D:\qa\stage\ReachinStockings
& "$UE\Engine\Build\BatchFiles\RunUAT.bat" BuildPlugin "-Plugin=D:\qa\stage\ReachinStockings\ReachinStockings.uplugin" "-Package=D:\qa\package" -TargetPlatforms=Win64 -Rocket -NoP4
```

`$UE` is the engine install root. Install the packaged directory as
`<Project>/Plugins/ReachinStockings` before opening the project, enable the
plugin, and restart the editor. The package must contain the matching
`Binaries/ThirdParty/Reachin/Win64/reachin_ffi.dll`, ABI header under
`ThirdParty/Reachin/include`, and the frozen recipe in `Resources`.
The editor loads even without a working DLL: generation reports a missing or
incompatible ABI instead of guessing a library on the user's PATH. UE patch
versions with incompatible module binaries need a rebuild.

In **Tools → ReachinStockings**, try **Generate Bundled Stockings** for the
frozen #60 control. To fit a body, choose one source Static Mesh asset in the
Content Browser or one Static Mesh Actor in the level, choose the matching
command, then choose a `.rsk.json` file. The bundled `Resources/black.rsk.json`
is a starting recipe. The output is under `/Game/ReachinStockings/Generated`.
On manual placement of the actor-fitted asset, apply the same world transform
as the selected body's component. The source actor, mesh and material are not
changed. Generation does not place actors or auto-save; review and save the
generated asset explicitly.

Repeated generation updates the owned mesh in place and supports Undo/Redo.
An unrelated destination is never overwritten. New asset creation and saving
are distinct from the regenerative transaction. A failed candidate leaves the
last valid asset in place. Body references with absent LOD0 source polygons,
non-positive or unsupported scale, or core results without usable tangent
frames fail closed. Material edits to the generated slot remain on rebuild.
Loaded recipe paths are read only on explicit selection and never saved onto
the asset; selected input overrides the recipe's external path/axes/units.
Selected bodies are fit as supplied (`target_neutral` after validating any
authored fit basis), retaining authored cuff parameters in the recipe but
avoiding an extra indentation on an already-shaped body. Bundled fixture
generation does not change its recipe. Edited destination build settings that
would recompute or change the mesh are rejected instead of silently reset.

## Geometry contract

The core uses RH Y-up meters, with +Z forward and +X left. UE coordinates
are LH Z-up centimeters: `(x,y,z)_core -> (z,-x,y)_UE * 100`. The inverse
sends selected positions in canonical-compatible axes and meters, with source
build scale and positive component scale applied for fitting. The returned
column-major body alignment reverses core recentering, and only component
scale is removed from local output. Rotation and translation therefore do not
contaminate anatomy-relative fitting. Normals get the inverse transpose and
tangents the forward linear transform in asset space.

UE derives its source triangle normals with the reverse of RH cross order;
the coordinate reflection alone is sufficient, so triplets stay in source
order. The spatial reflection and the `(u, 1-v)` origin flip each reverse the
bitangent basis, leaving its stored sign unchanged. U is not clamped, and
no normals, tangents or lightmap UVs are regenerated. Source vertex and
corner IDs are serialized as MeshDescription attributes for geometry
readback. Render buffers may have different vertex/corner IDs; they are not
the source contract. This test doesn't claim #60 native material coverage.

## Native automation

Stage with `--with-qa` and package as above, then run from a **new** scratch
directory target with no existing project/assets:

```powershell
./plugins/unreal/qa/run_qa.ps1 -Engine "$UE" -Plugin D:\qa\package -Out D:\qa\ue68-check
```

Uses separate hidden UnrealEditor-Cmd processes (NullRHI): fixture generation,
selected scaled public CC0 mannequin alignment, an asymmetric native winding
probe, failure/foreign asset protection and undo/redo; save and reopen in a
fresh editor with independent #60 LOD0 geometry readback (10 anchors, index
CRC), then two isolated negative installs for missing/incompatible DLL.
Each case must produce both the named marker and a UE Automation success
result. The incompatible fixture uses rustc to build a minimal wrong-major
test DLL; it is never part of the normal package. Keep this report separate
from a render/GPU check. No proprietary project, captured image or UE library
belongs in this repository.
