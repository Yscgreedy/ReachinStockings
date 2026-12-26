# Neutral body semantic V1 · part of #210

The optional Rust/JSON contract lives in `reachin_body::semantic`.
It records **supplied witnesses**, not anatomy recognition, a skin binding,
or a garment fit. Product/instance integration and actual body annotation are
separate roadmap tasks (#168, #174); no existing Recipe, FFI, or host entry
point is changed. #210 is deliberately not closed by this standalone module.

## Input and identity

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

## Provenance and unsupported cases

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

## Tests

```sh
cargo test --locked -p reachin-body --test semantic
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
