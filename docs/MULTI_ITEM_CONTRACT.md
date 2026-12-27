# Multi-Item Cross-Host Contract v1 (`#221`)

- Request schema: [multi-item-request.v1.schema.json](schemas/multi-item-request.v1.schema.json)
- Manifest schema: [multi-item-manifest.v1.schema.json](schemas/multi-item-manifest.v1.schema.json)
- Rust module: `reachin_export::multi_item`
- C ABI header: [reachin_ffi.h](../crates/reachin-ffi/include/reachin_ffi.h)

## Guarantees
- Strictly additive on top of C ABI v1.0.0: existing ABI 1.0 structs, flags, `REACHIN_ABI_MAJOR`/`MINOR`, and `reachin_live_handle_count()` remain unchanged.
- Hosts MUST probe `reachin_multi_item_capabilities_v1` and required multi-item symbols BEFORE mutating scene state. Old v1.0 DLLs are rejected without silently dropping layers.
- Each item carries independent `Arc<StaticAssets>` ownership, a stable `item_id`, `design_id` (repeatable across instances), side, layer order, material slot digest, mesh LOD digests (`index_crc32`, `positions_sha256`), texture digests, knit coordinate status, and `item_digest_sha256` independent of `layer_order` and `visible`.
- Transactional edits (`set_visible`, `reorder`, `remove`, `duplicate`, `add`, `regenerate_item`) validate the full target state before compiling any new item and leave the previous bundle untouched on error.
- Fail-closed negative controls reject unknown versions, bad/duplicate IDs, invalid layer order, singular or handedness-mismatched transforms, missing required textures, shared-crotch ambiguity, and unacknowledged same-side overlap. Does NOT claim to solve layered multi-item collision.
