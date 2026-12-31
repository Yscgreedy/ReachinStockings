# Blender 单腿针织点交接 V1（#165、#217）

在 Blender 5.3 中检查稀疏针织点，生成前先验证输入与来源。

This is a separate **opt-in** standard-glTF import for the generated
`single-leg --chart-map` package (#217/#193). It is not the legacy
`import_blender.py` or native ABI add-on operator, and does not edit either.
A product has one independent stocking on one selected anatomical side, with
the full neutral reference rig. The imported chart remains a nominal,
caller-supplied sparse LOD0 diagnostic. It is not a native optical shader,
a PatternLayer application, a body fitting/physics model, a measured
fiber/strain chart, UE export, animation, or cross-host visual parity claim.

## 调用方法

Export a new directory using the actual CLI described in
[chart-reference-v1](../chart-reference-v1/README.md). Use the documented
bundled standard/athletic neutral independent open-toe side, one visible
piece, and an explicit sparse source chart. This handoff V1 intentionally
supports the bounded **one-product, one-piece** generated wardrobe document,
not arbitrary multi-product hidden cases or raw GLB.

```sh
blender --background --factory-startup --python-exit-code 1 \
  --python tools/import_single_leg_blender.py -- \
  --package /path/to/selected-leg --out /existing/parent/new-file.blend
```

`--out` is optional. If present, the destination must be new; the helper
saves a temporary copy in that parent and installs it via an atomic
no-overwrite hard link. Filesystems that cannot support this operation fail
without changing an existing file; in an interactive Blender session the
caller may instead save normally. The callable
`import_single_leg_blender.import_package(path, expected_sha256=None, out=None)`
can be imported from this tools directory in Blender 5.3 Object mode. It
returns a new collection and a receipt, retaining the existing scene and
prior selection/active layer/object. Each import has a distinct owner even
for an identical package. No existing contents or named datablock are
replaced. Disable the collection's visibility or delete that collection's
objects as ordinary Blender assets; this does not require rewriting other
owners' materials. No automatic deletion of user scene assets is performed.

### 已安装插件的入口（Blender 5.3）

Build and install the usual [ReachinStockings ZIP](../../plugins/blender/README.md)
and enable it. In Object mode, View3D → Sidebar → Reachin → **Import Verified
Single-Leg Package**, select the manifest or package directory. Absolute
local paths and saved .blend-relative `//` paths are accepted; relative
process paths, unsaved ambiguous paths, network paths and wrong manifest
names fail. Optional expected package SHA256 uses the same pin as below.
The operator calls the exact same `import_package(out=None)` implementation,
not a second loader or the native Generate/Rebuild ABI route. It does not
require a packed FFI library. Each new collection is independent; no new
undo/redo assertion or render/shading parity is made.

The installed ZIP regression is a distinct native Blender process. Local
verified Blender 5.3.0 actually installed the no-FFI ZIP and invoked
`bpy.ops.reachin.import_single_leg_package` on synthetic left/right input.
The canonical module bytes inside the ZIP and installed package matched,
global tools module names and `sys.path` stayed untouched, and FFI library
load count was zero. Absolute manifest, directory and a saved
Blender-relative path were exercised, plus Object/Edit mode poll, seven
path/hash/malformed refusals, actual reversed-clone rollback, repeated owner
independence, original source file hashes, scene/recipe/selection
preservation, and saved/reopened mesh/rig/UV/packed material and exact Text
metadata after the imported private package paths disappeared. This is a real
registered operator execution in background mode, not interactive file
browser/UI automation or actual CLI production evidence.

The additional native CI step reuses the original actual CLI left/right
package directories from the standalone gate (private copies for the
unavailable-path reopen), requires the distinct installed-actual marker,
and does not replace the standalone gate or rebuild the CLI. To run the
installed synthetic test locally without a core DLL:

```sh
blender --background --factory-startup --threads 1 --python-exit-code 1   --python plugins/blender/test_single_leg_addon.py
```

## 来源与预检

`reachin_single_leg_package.inspect_package` loads the **seven exact
regular-file snapshots consumed by this LOD0 handoff** (manifest, wardrobe,
overrides, full source preview OBJ, authored map, exact samples, GLB).
No symbolic links, named arbitrary external files, extra GLB chunks, external
buffers/textures, alternate scenes, morphs, animations or other mesh/geometry
extensions are consumed. Limits are explicit: source map ≤2 MiB, GLB ≤128 MiB,
address receipt ≤64 MiB, up to 250,000 prepared vertices (<2²⁴) and 500,000
triangles, authored faces ≤8192, generated PNG header dimensions ≤4096. LOD1/2
are explicitly unavailable in the reviewed sparse V1 receipts and not
imported. The exact additional #283 manifest link to
`chart_retained_lods.json` is accepted (file/version/v1 reference only);
that separate file is **not read, hashed, verified or imported**. This is a generated-package reader, not a universal glTF validator
or a parser for arbitrary foreign assets.

Before Blender import, check original byte SHA256 bindings, strict duplicate
JSON keys/types, manifest/profile, wardrobe/product/body/rest and active
anatomical side, known neutral scene/skin structure and internally consistent
inverse binds, positive side-owned weights, bounded GLB streams and oriented
triangles; reconstruct the original body topology digest and check each
authored source winding and selected source domain. Validate chart identity,
explicit counts, ordered source face and actual prepared corner indices,
sparse/unavailable coverage, exact unit-corner winding/index and zero/nonzero
fraction identity, relative lifted
needle/course phase (≤1e−6 stitch units) and canonical/declared mm
readback including no false endpoint alias. Only when comparing a raw
continuous authored f64 dimension or unit-corner fraction to its producer
checked value, permit at most two adjacent positive finite f64
representations (two ULP); Python and serde_json default decimal parsing
can differ by a last bit. A continuous positive mm value can decode to/from
an integral-valued f64 by one ULP. Integer categorical fields, zero,
winding/index, identity, terminal and counts remain exact; no
relative/absolute near-zero tolerance. Projection uses the actual validated checked dimensions, and
stored receipt bytes are **never rewritten**. This verifies the declared
source map and generated package; the wardrobe check is a source identity,
neutral profile and narrowly supported active override compatibility check,
not a full ProductDocument parser or re-resolution of the entire generated
material/coverage/Recipe. It trusts the producing CLI for that validation
and cannot reconstruct physical meshing or prove a correctly authored map.

The receipt `lod0_package_sha256` hashes a domain tag and each of the seven
fixed filenames plus its exact byte SHA256, sorted by name. It identifies
the snapshots actually consumed; it does **not** hash unused LOD1/2 GLBs,
and is not a signature or proof of trusted origin. Optionally provide
`--expected-sha256` from a trusted receipt to pin that digest. Without an
out-of-band known digest, verification only establishes internal consistency.
Only import packages supplied by a trusted source. No original file is edited.

## Blender 原生能力边界

Blender's standard glTF importer can compact unused prepared vertices.
A private temporary **verified clone**, keeping the original logical BIN
prefix, adds one SCALAR FLOAT `_REACHIN_VERTEX_ID` (exact original prepared
vertex index). The original package is not handed to the importer or written.
Use `merge_vertices=False`, pack images, scene extras disabled, and
`disable_bone_shape=True` to avoid creating an unrelated Icosphere display
helper. This doesn't change the source rig or skin weights. Require exactly
one garment mesh and one armature, valid unique POINT IDs covering the
original used vertex set, and a bijection between each imported triangle
and the original prepared triple. A cyclic orientation is legal; a reversal,
duplicate, ambiguity or missing ID is not. Compare imported neutral world
positions via standard Y-up→Z-up glTF conversion (4 μm data tolerance),
actual imported neutral bone hierarchy and head positions (same tolerance,
not bone tails/orientation/animation), vertex-group weights/selected side,
active render UV after glTF V flip, and each actual standard Principled role
upstream image hash (base/alpha→BaseColor, roughness/linked metallic→ORM,
normal→Normal). GLB standard integer fields, generated sampler enums and
finite [0,1] known factors are checked before import; the generated
anisotropy angle is matched to the emitter's π/2 value. Private material
payload remains unconsumed. These are static data/graph checks, **not** native Reachin optics,
lighting, physical rendering or animation tests.

The existing render UV/material/skin remain as imported by glTF. Additional
CORNER attributes are independent diagnostics:

| Attribute | Semantics |
| --- | --- |
| `reachin_output_triangle`, `reachin_output_corner` | actual original prepared output triangle/corner ordinal for every imported loop |
| `reachin_chart_valid` | sparse chart reference found; false means no new chart sample |
| `reachin_chart_uv` | approximate f32 nominal canonical (U,V,0); FLOAT_VECTOR, **not a UV layer** |
| `reachin_chart_source_face`, `reachin_chart_source_corner` | original source face, and source corner ordinal only for a unit barycentric; -1 for interpolation/no mapping |
| `reachin_chart_source_barycentric` | approximate original ordered triangle barycentric vector; unmapped uses zero placeholder |

The validity marker is mandatory; placeholder zeros are not material points.
Every owner has a Blender Text with `use_fake_user`, schema
`reachin.blender.single_leg_handoff.v1`, identity, all file hashes,
and the original UTF-8 **chart map and chart samples bytes base64 encoded**.
This preserves exact serialized float64 needle/course fractions, original
reference metadata, source barycentrics and U winding. After source files
become unavailable the Text still carries exact original samples, retrievable
by the output triangle/corner attributes. No requirement to store exact f64
in Blender's f32 mesh attribute externally. The raw standard glTF material
does not use private OpticsV1/micro or the new nominal chart automatically.

If an import fails after creating Blender contents, rollback removes only
newly created datablocks and restores pre-existing active/selected objects.
No material reconstruction or legacy importer fallback is silently attempted.

## 验证方法

```sh
blender --background --factory-startup --threads 1 --python-exit-code 1 \
  --python tools/test_blender_single_leg.py
```

Local verified Blender 5.3.0 build 02f0899d78e3 actual **synthetic** test:
each of two mocked package shapes has 5 prepared vertices including an unused
index → 4 imported vertices, two oriented polygons, three mapped and three
unmapped loops, one new garment/armature, exact neutral positions/weights/
render UV and packed standard image role byte checks, 26 preflight negatives
including rehashed malformed GLB standard integer/sampler/material fields,
duplicate map key, wrong retained link, pinned caller hash, positive
near-origin fraction collapsed to zero or falsely zero readback and
more-than-two-ULP decimal mismatch. Emulated positive one-ULP checked
dimension/fraction discrepancies, including both directions across an
integral-valued continuous mm dimension, are accepted on the synthetic
right case; optional exact retained link is nonconsuming even with ignored
supplemental bytes. Actual temporary clone reversed-polygon rollback,
repeat independent owner, hide/remove repeat
without affecting other owners, exact metadata/geometry/graph save/reopen
with both source package directories unavailable. This synthetic test does
not prove native CLI acceptance.

Native Blender CI reuses its already-built release CLI and verified 5.3
installation (GHCR where authorized; existing route otherwise). It runs
`tools/test_blender_single_leg.py -- --cli target/release/reachin-cli --work ...`
to generate two **actual** bundled standard neutral open-toe selected-leg
256×256 packages (different piece/product namespaces, explicit sparse
near-seam source faces from the existing #193 fixture and right-side uniform
turn shift). Actual right input also uses alternate continuous dimensions
including a nextafter-integral mm value and the known positive tiny serde_json decimal witness from #193 in source
course fractions; report actual checked dimension/unit fraction ULP
differences rather than asserting a parser discrepancy if none occurs.
It performs the same native tests and requires the distinct
`BLENDER_SINGLE_LEG_ACTUAL_PASS` marker. No renderer, duplicate Rust build,
or external file upload. `.github/workflows/blender-native.yml` runs both
`tools/test_blender_single_leg.py -- --cli target/release/reachin-cli` and
`plugins/blender/test_single_leg_addon.py` in CI; no local Cargo/Blender run
is claimed in this documentation audit. #165/#217 are partial:
no LOD1/2 handoff, native Product operator, actual pattern application,
host optical/visual parity, physical or posed character acceptance.
