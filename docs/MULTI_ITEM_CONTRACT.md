# 多件跨宿主契约 V1（#221）

从请求、清单和 ABI 回执核对每件资产的身份、空间与资源归属。

- Request schema: [multi-item-request.v1.schema.json](schemas/multi-item-request.v1.schema.json)
- Manifest schema: [multi-item-manifest.v1.schema.json](schemas/multi-item-manifest.v1.schema.json)
- Rust module: `reachin_export::multi_item`
- C ABI header: [reachin_ffi.h](../crates/reachin-ffi/include/reachin_ffi.h)（实现：`crates/reachin-ffi/src/multi_item.rs`）

## 接口保证
- Strictly additive on top of C ABI v1.0.0: existing ABI 1.0 structs, flags, `REACHIN_ABI_MAJOR`/`MINOR`, and `reachin_live_handle_count()` remain unchanged.
- Hosts MUST probe `reachin_multi_item_capabilities_v1` and required multi-item symbols BEFORE mutating scene state. Old v1.0 DLLs are rejected without silently dropping layers.
- Each item carries independent `Arc<StaticAssets>` ownership, a stable `item_id`, `design_id` (repeatable across instances), side, layer order, material slot digest, mesh LOD digests (indices, positions, and remaining vertex attributes), texture digests including the u16 displacement buffer, knit coordinate status, and `item_digest_sha256` independent of `layer_order` and `visible`.
- Transactional edits (`set_visible`, `reorder`, `remove`, `duplicate`, `add`, `regenerate_item`) validate the full target state before compiling any new item and leave the previous bundle untouched on error.
- Fail-closed negative controls reject unknown versions, bad/duplicate IDs, invalid layer order, contradictory affine transforms, missing required textures, shared-crotch ambiguity, and unacknowledged same-side overlap. Does NOT claim to solve layered multi-item collision.

## 坐标空间与调用方提供的人体

Matrices are column-major affine maps. The reference space uses meters, +Y up, and right-handed orientation. `canonical_from_source` converts one declared source unit to meters; `host_from_canonical` converts meters to declared host units. The linear part must be a uniform unit conversion times an orthogonal rotation or reflection, preserving the declared positive up axes and handedness. Translation is allowed; shear, non-uniform scale and perspective are not.

Borrowed mesh buffers remain in canonical space; the host applies its placement exactly once. For explicit raw body buffers, the declared source map must also agree with the alignment actually applied by the existing importer. The bundled mode has no caller-supplied source buffer to match. For an existing bundle, every edit must repeat the same body kind and the same ordered positions and indices when an explicit body is bound. Identity is determined by versioned digest of counted little-endian f32 positions and u32 indices, not pointer address. Different or omitted body buffers are rejected before editing; generate a new bundle to change bodies. Bundled items retain their recipe-selected mannequins.

## 摘要覆盖范围与 ABI 回执

LOD digests cover ordered u32 indices, f32 positions and the remaining ABI vertex fields in fixed little-endian order: normal, tangent, UV, stretch, s parameter, u16 joints, weights. The displacement receipt hashes little-endian u16 words and records dimensions; the other texture receipts hash their original byte buffers. The aggregate item digest also covers the published material and knit-coordinate metadata. It excludes item/storage identity, layer order, visibility, host placement and ancillary solver/diagnostic state, so it is **not** a full generation or scene cache key.

CI links the C11 client to the built shared library on Linux and loads the built libraries in Python on Linux and Windows. The Python client recomputes the LOD and displacement receipts from borrowed buffers, checks the frozen single-item 10-corner fixture, and checks same-content and mismatched explicit body edits through the ABI. The Linux job validates actual request/manifest JSON plus invalid controls against their schemas. The existing legacy C++ and Python checks are unchanged. The preflight rejection control is a missing-symbol mock; it is not a native Blender or Unreal deployment test.


## Blender 独立 L/R 的公共参考人台

可选符号 `reachin_multi_item_borrow_bilateral_body_v1` 在恰好有两件可见、
互相独立的左/右袜、同为 bundled Standard 且两边的中立预览位置、法线与索引完全相同
时，借出一个共有的参考网格。位置、法线和三角索引保留 canonical Y-up 米制；
宿主只放置一次。旧 ABI 版本与多件 capability bits 不变；需要此视图的宿主另外探测
该符号。两种缓冲都由 bundle 持有，在释放 bundle 后失效。其他组合报告
`REACHIN_STATUS_NOT_AVAILABLE` 并清空视图；不选择或臆测一个可替代人体。

Blender 5.3 安装版 [Independent Bilateral](../plugins/blender/docs/IMPORT_AND_PACKAGING.md#独立双腿交付225165)
通过该视图与每件原有静态借用视图生成真实原生网格和分离材质，交付 LOD0。
它不实现同侧叠穿、共有上下层光学、外部角色或额外宿主映射。
