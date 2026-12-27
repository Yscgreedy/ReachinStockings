# 中立人体语义 V1（#210）

核对人体身份、输入来源和显式校正的适用范围。

The optional Rust/JSON contract lives in `reachin_body::semantic`.
It records **supplied witnesses**, not anatomy recognition, a skin binding,
or a garment fit. Product/instance integration and actual body annotation are
separate roadmap tasks (#168, #174); no existing Recipe, FFI, or host entry
point is changed. The opt-in Rust import below covers surface vertex annotations only.

## 输入与身份

Read through `BodySemanticV1::from_json` or the checked serde entry point;
for Rust inputs use `BodySemanticV1::try_from(BodySemanticInput)`.
The wire is named JSON fields, with duplicate and unknown fields rejected.
`source` fixes the caller-owned mesh identity/revision and declared neutral
reference pose identity/revision. The independent semantic revision starts
at a positive integer. It changes upon an accepted annotation correction,
not upon a body fit or rendering. The stable marker key is
`(side, region)` scoped by that source identity. Marker ordering is canonical
and not tied to vertex indices. Every left/right waist, crotch, hip, knee,
ankle, heel, forefoot, and toe-region slot is explicitly provided, even if
unknown.

The supplied frame has a source-space sagittal origin, three orthonormal
directions (towards anatomical left, up, and forward), and explicit units
(m, dm, cm, or mm). It must be a proper right-handed frame; reflection, shear,
anisotropic scaling, and silently guessed axis conventions are rejected.
The canonical frame is right-handed +X left, +Y up, +Z forward, metres.
Conversions use the existing explicit body's scale representation and
validate representability (1e−5 m roundtrip budget; this is a numerical
tolerance, **not** a physical fit tolerance). `NeutralFrame::from_explicit_alignment`
accepts the existing importer's explicit position normalization, not Auto
or GLB scene placement. Its origin is the actual normalization origin; it
does not infer that the author chose a true sagittal plane.

`LegacyLandmarkEvidence::try_from(BodyLandmarks)` exposes the existing finite
scalar calibration observations without converting them into full bilateral
points or using them to establish readiness. Those old scalar heuristics
can exist even for a cylinder. They do not constitute recognition.

## 来源与未支持情形

Each point is either an explicit authored point, a caller-reported
geometry inference with a stable evidence ID, or unknown with a reason.
A #117 observation may supply an ankle band center, heel band center,
forefoot section witness, or distal surface prominence in the source
position space. It must reference the *same side's* declared diagnostic
receipt and corresponding region. This preserves a shape observation
without inventing a toe joint or binding. #117 still runs in reachin-geometry;
this module neither duplicates it nor creates a dependency cycle.

A caller reports each foot's support from a host-authored record, a #117
diagnostic status (supported, partial, unsupported), or an unknown reason.
A partial diagnostic may retain a measured point but is not reported
supported. An unsupported receipt cannot supply a #117-inferred point,
even when its ID matches. Such a slot remains unknown or has separately
declared authored/external evidence; it is not claimed as an observation
from the unsupported diagnostic. Known points that cross the declared side or reverse the broad
neutral vertical/forward ordering are rejected. There is deliberately no
general posed-body recognizer, mesh segmentation, or automatic foot
classification: a cylinder, missing foot, merged foot, unannotated body,
or ambiguous observation must retain unknown/unsupported evidence unless
a host actually supplies a separate authored assessment. A falsely labelled
author record cannot be independently proved correct by this numerical
contract. `readiness.supplied_witnesses_complete` means only that consistent
supplied annotation, neutral declaration, and declared foot support are
present. It does not certify true anatomy or fit. Legacy static import
remains independent.

`Correction` serializes one side-scoped authored replacement (or explicit
unknown) with the exact source, previous semantic revision/expected value,
next revision, and correction record ID. Witness preconditions require exact
provenance/IDs and a 1e−9 m numerical coordinate tolerance (for JSON floating
roundoff); source and revisions must match exactly. `apply_correction` stages and validates
a complete new document or fails without changing the old one. Repeating a
stale command fails. When replacing a foot diagnostic receipt, first replace
its dependent markers explicitly so no stale evidence is relabelled. The host
owns the command log and can replay the serialized commands against its
original document; the model does not overwrite the source mesh.

## 可选的 Rust 表面顶点导入

Load a host-owned base document and ordered JSON array of corrections.
Keep both files to retain the full audit history, including correction IDs.
Use the expected mesh and neutral pose identity from the host asset registry.

```rust
use reachin_body::{BodySource, semantic::{BodySemanticV1, Correction}};

let source = BodySource::ExternalConfigured(path, axes_and_units);
let base = BodySemanticV1::from_json(&base_json)?;
let edits: Vec<Correction> = serde_json::from_str(&edits_json)?;
let checked = source.load_with_semantics(&expected_asset, &base, &edits)?;
let body = checked.body();
let revised_json = checked.document().to_json_pretty()?;
let imported_metres = checked.position_m(marker_id);
```

OBJ file coordinates and GLB POSITION accessor coordinates use the explicit
import axes and units. Scene placement stays separate. The authored origin
can differ from the importer’s bounding-box centre and ground. The document
retains the authored frame. The returned points include the same translation
as the imported mesh. For arbitrary proper rigid frames use
`reachin_body::metahuman::SemanticBody::from_positions` with source f64 points
and triangle indices. Its inner body alignment refers to the intermediate
Y-up metre mesh after the authored transform.

The import fails atomically for stale corrections, incomplete or unsupported
evidence, a side lost to recentring, or a point farther than 1e−5 m from
every vertex of a nondegenerate triangle. There is no nearest-point snapping.
Interior joint centres and off-vertex #117 observations remain valid document
evidence but cannot bind through this surface-only entry point. The host
owns mesh revision correctness. Matching sixteen points cannot certify the
entire topology, anatomy, foot classification or any rig. The legacy loader
remains available separately, with no automatic downgrade on semantic failure.

## 测试方法

```sh
cargo test --locked -p reachin-body -- --test-threads=1
cargo test --locked -p reachin-export --test static_assets
cargo test --locked -p reachin-ffi --test ffi_lifecycle asset_v1_fixture_matches_through_c_abi
```

`cc0_witnesses.json` fixes actual source surface vertices from the repository's
three bundled CC0 frames as **synthetic authored coordinate test probes**.
The specific file blob IDs are recorded with each fixture. The declared
mesh/pose revisions and support record IDs are local test identities, not
a claim of measured anatomy, actual skeletal landmarks, or clinical data.
Tests verify that the coordinates are on source vertices, that source vertex
reordering with remapped triangles preserves IDs/positions, and that
Y-up/Z-up, metres/centimetres, arbitrary proper rigid rotation and translation
recover the same witness coordinates. An asymmetric synthetic fixture
exercises independent sides and correction, and negative cases include
invalid frame/unit placement, mirror, wrong-side/reversed points, duplicate
IDs, missing/merged/unsupported foot and cylinder, stale correction,
non-finite values, and positional JSON arrays. Existing host/ABI/asset checks
must still pass unchanged. Physical deformation, arbitrary poses, source
rig/weights, and true geometry-derived labels remain out of scope.
