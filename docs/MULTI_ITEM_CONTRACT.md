# Multi-Item Cross-Host Contract v1 (`#221`)

- Request schema: [multi-item-request.v1.schema.json](schemas/multi-item-request.v1.schema.json)
- Manifest schema: [multi-item-manifest.v1.schema.json](schemas/multi-item-manifest.v1.schema.json)
- Rust module: `reachin_export::multi_item`
- C ABI header: [reachin_ffi.h](../crates/reachin-ffi/include/reachin_ffi.h)

## Guarantees
- Strictly additive on top of C ABI v1.0.0: existing ABI 1.0 structs, flags, `REACHIN_ABI_MAJOR`/`MINOR`, and `reachin_live_handle_count()` remain unchanged.
- Hosts MUST probe `reachin_multi_item_capabilities_v1` and required multi-item symbols BEFORE mutating scene state. Old v1.0 DLLs are rejected without silently dropping layers.
- Each item carries independent `Arc<StaticAssets>` ownership, a stable `item_id`, `design_id` (repeatable across instances), side, layer order, material slot digest, mesh LOD digests (indices, positions, and remaining vertex attributes), texture digests including the u16 displacement buffer, knit coordinate status, and `item_digest_sha256` independent of `layer_order` and `visible`.
- Transactional edits (`set_visible`, `reorder`, `remove`, `duplicate`, `add`, `regenerate_item`) validate the full target state before compiling any new item and leave the previous bundle untouched on error.
- Fail-closed negative controls reject unknown versions, bad/duplicate IDs, invalid layer order, contradictory affine transforms, missing required textures, shared-crotch ambiguity, and unacknowledged same-side overlap. Does NOT claim to solve layered multi-item collision.

## Spaces and caller-supplied bodies

Matrices are column-major affine maps. The reference space uses meters, +Y up, and right-handed orientation. `canonical_from_source` converts one declared source unit to meters; `host_from_canonical` converts meters to declared host units. The linear part must be a uniform unit conversion times an orthogonal rotation or reflection, preserving the declared positive up axes and handedness. Translation is allowed; shear, non-uniform scale and perspective are not.

Borrowed mesh buffers remain in canonical space; the host applies its placement exactly once. For explicit raw body buffers, the declared source map must also agree with the alignment actually applied by the existing importer. The bundled mode has no caller-supplied source buffer to match. For an existing bundle, every edit must repeat the same body kind and the same ordered positions and indices when an explicit body is bound. Identity is determined by versioned digest of counted little-endian f32 positions and u32 indices, not pointer address. Different or omitted body buffers are rejected before editing; generate a new bundle to change bodies. Bundled items retain their recipe-selected mannequins.

## Digest scope and ABI receipts

LOD digests cover ordered u32 indices, f32 positions and the remaining ABI vertex fields in fixed little-endian order: normal, tangent, UV, stretch, s parameter, u16 joints, weights. The displacement receipt hashes little-endian u16 words and records dimensions; the other texture receipts hash their original byte buffers. The aggregate item digest also covers the published material and knit-coordinate metadata. It excludes item/storage identity, layer order, visibility, host placement and ancillary solver/diagnostic state, so it is **not** a full generation or scene cache key.

CI links the C11 client to the built shared library on Linux and loads the built libraries in Python on Linux and Windows. The Python client recomputes the LOD and displacement receipts from borrowed buffers, checks the frozen single-item 10-corner fixture, and checks same-content and mismatched explicit body edits through the ABI. The Linux job validates actual request/manifest JSON plus invalid controls against their schemas. The existing legacy C++ and Python checks are unchanged. The preflight rejection control is a missing-symbol mock; it is not a native Blender or Unreal deployment test.
