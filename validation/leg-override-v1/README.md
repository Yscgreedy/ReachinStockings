# Independent bilateral override descriptors (part of #214)

`reachin_core::leg_override` binds to an exact live Wardrobe piece ID,
product key/revision, and anatomical scope. Shared product and scene data
remain immutable. This is an optional descriptor/editing contract; it is
not used by the old Recipe solver, exporter, ABI or geometry. Do not infer
render completeness, remove faces, or close #214/#158 on the basis of this
module. #217 must make active sides and authored resource keys real in the
mesher and export paths. Real product binding, material interpretation and
visual testing are later tasks.

## Resolution and scope

An explicit left and right record uses the same anatomical side labels as
Wardrobe Scope; no world coordinate/projection is used to select a side.
It independently chooses the normalized length and relaxed longitudinal
length (mm), material donor, knit donor, toe opening/reinforcement, and
pattern. Each field has a named `inherit` (base product), `override` (typed
value) or `disabled` state. Disabling a required length/material/knit/toe
field gives an explicit unsupported result, not a hidden default. Disabling
the pattern turns it off. To represent a bare side, set the side state to
`disabled`; this retains the latent field overrides for a possible explicit
restore. The resolved descriptor distinguishes outside scope, hidden
Wardrobe piece and intentionally disabled leg. There is still no generated
mesh. Outside-scope changes and swapping a unilaterally scoped piece are
rejected.

The first supported family is the legacy Stocking template. Each donor is
an exact **product** key/revision in the Wardrobe catalog. A hidden donor
can be present without an extra visible piece. The resolver reports both
the donor and actual material/knit asset key, and the corresponding
legacy visual color source. A Legacy Knit contains physical/optical fields
as well as the color, pattern and toe options. Different donor products
are accepted only if their legacy industrial specifications, optical
layers and their coupled textile fields agree (the retired import-only
filament switch is provenance, not physical behavior), aside from the explicitly separated base/top dye,
motif fields and toe reinforcement. For example a dye-only donor can be
selected while inheriting an equal-material knit. To select a different
industrial construction such as fishnet, choose the matching material
and knit donor. Incompatible mixes are explicitly unsupported, not
converted or reinterpreted. The descriptor does not implement a new textile
solver; typed Fabric/nominal or other unsupported garments remain unsupported.
Pantyhose/shared-waist scope remains unsupported regardless of an individual
length edit; an override cannot split shared waist geometry. The old
single-Recipe paths remain untouched.

A descriptor records raw normalized start/end and declared relaxed length.
The authored end must satisfy exactly the old f32 minimum end
`(s_start + 0.08).min(1.0)`; the resolver rejects the immediately preceding
representable value rather than allowing a future legacy clamp. The
open-toe effective lower bound preserves the old 0.065 rule. Invalid
dimensions, references, explicit resource versions and colors are rejected
or reported unsupported, never silently clamped. Motif scale is finite
positive, opacity and linear RGB are 0..1. No actual industrial yarn
consumption or physical deformation is calculated here.

## Editing and wire format

Use `LegOverrides::new(&wardrobe, piece_id)`, `from_json`/checked serde, or
`TryFrom<LegOverrideInput>` for structural validation; call `resolve(&wardrobe)`
to check current references and return a side descriptor. A stale piece
product revision/scope or unresolved donor fails the contextual check,
including hidden/disabled latent donors. Named JSON records, unique side
IDs, explicit state and field modes, exact resource revisions and finite
numeric values are required. All tagged field/edit/command readers require
objects with string tags, including direct and nested serde use, with
duplicate and unknown tags/fields rejected; positional arrays and numeric
variant indices are not alternate wire forms. Serialized snapshots are checked against a
readback by `to_json_pretty`.

`EditCommand` supplies typed field changes, field reset, whole-side reset,
copy, mirror and swap. Copy copies field modes/latent state as-is, while
retaining the destination's stable anatomical identity. Mirror explicitly
requests `reflect_material_u`, copies the same state and material/knit
references, and reflects only the selected circumferential motif coordinate
(`u -> 1-u`, leaving V untouched). If the motif was inherited, the current
base motif is made explicit before reflecting; if disabled it stays disabled.
No SCY/DCY hand, actual yarn direction, 3D mesh or source transform is altered.
Swapping moves both sets of overrides between the fixed side IDs; doing so
twice restores the complete original document. An edit is an atomic
validated new descriptor, not mutation of the Wardrobe or its templates.
The caller can save the typed edit sequence and replay it against its
original checked snapshot.

## Tests

```sh
cargo test --locked -p reachin-core --test leg_override
```

The integration tests use the existing frozen black legacy asset, a synthetic
pale dye-only donor and a paired fishnet donor with its explicit existing
industrial specification. The fixtures demonstrate black/pale, net/sheer,
different lengths, bare side, disabled vs inherited fields, explicit toe
settings, non-paired donor rejection, fixed side IDs, scope, shared-waist
and typed-product unsupported, copy/mirror/swap/reset, save/reopen, and command
replay. Malformed direct or JSON fields, stale references and object/array
wire substitutions are negative controls. The tests verify field metadata
and resource selection only, not actual garment geometry or photo realism.
