/*
 * ReachinStockings Versioned C ABI (v1.0.0)
 *
 * Host-independent C11/C++17 boundary over reachin-export::generate_static_assets
 * and reachin-textile::optics. No GPU, windowing, or host SDK dependencies.
 *
 * ABI Versioning:
 *   - Major version changes break binary or semantic compatibility.
 *   - Minor version changes are strictly additive. Callers pass their compiled
 *     (REACHIN_ABI_MAJOR, REACHIN_ABI_MINOR) and struct_size in requests.
 *   - Generation first reads the fixed three-uint32_t prefix (abi_major,
 *     abi_minor, struct_size). The full request is read only if the major
 *     matches, the minor is supported and struct_size equals the v1 layout.
 *
 * Ownership & Lifetime:
 *   - Rust allocates and owns ReachinStaticAssets handles.
 *   - Callers MUST release every non-null handle with reachin_static_assets_free().
 *   - Calling reachin_static_assets_free(NULL) is a safe no-op.
 *   - All borrowed pointers returned by reachin_assets_get_*() remain valid
 *     until the owning ReachinStaticAssets handle is freed.
 *
 * Threading:
 *   - Last-error state (reachin_last_error_*) is thread-local. Copy borrowed
 *     text before the next fallible call or clear on the same thread, or
 *     before that thread exits.
 *   - A ReachinStaticAssets handle is immutable after creation and may be read
 *     concurrently from multiple threads. Freeing must not race with reads, and
 *     double-free is invalid.
 *   - Unwinding Rust panics at fallible ABI boundaries are converted into
 *     REACHIN_STATUS_INTERNAL_PANIC with a thread-local message.
 *
 * Coordinate & UV Conventions:
 *   - Positions, normals, and tangents are in canonical right-handed Y-up meters.
 *   - Vertex UV uses core bottom-left origin. For glTF top-left origin, compute
 *     v_gltf = 1.0f - vertex.uv[1].
 *   - Bitangent is B = tangent[3] * cross(normal, tangent.xyz).
 */

#ifndef REACHIN_FFI_H
#define REACHIN_FFI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32) && defined(REACHIN_FFI_SHARED_IMPORT)
#define REACHIN_FFI_API __declspec(dllimport)
#else
#define REACHIN_FFI_API
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* ABI version compiled into this header. */
#define REACHIN_ABI_MAJOR 1u
#define REACHIN_ABI_MINOR 0u
#define REACHIN_ABI_PATCH 0u

/* Status codes returned by fallible ABI functions (int32_t). */
#define REACHIN_STATUS_OK 0
#define REACHIN_STATUS_INVALID_ARGUMENT 1
#define REACHIN_STATUS_INCOMPATIBLE_VERSION 2
#define REACHIN_STATUS_INVALID_RECIPE 3
#define REACHIN_STATUS_INVALID_BODY 4
#define REACHIN_STATUS_GENERATION_FAILED 5
#define REACHIN_STATUS_OUT_OF_RANGE 6
#define REACHIN_STATUS_NOT_AVAILABLE 7
#define REACHIN_STATUS_INTERNAL_PANIC 99

/* Capability flags (uint32_t bitmask). */
#define REACHIN_CAP_BUNDLED_BODY (1u << 0)
#define REACHIN_CAP_EXPLICIT_BODY (1u << 1)
#define REACHIN_CAP_OPTICS_V1 (1u << 2)
#define REACHIN_CAP_FILAMENT_PROBE (1u << 3)
#define REACHIN_CAP_OPENPBR_SURFACE (1u << 4)
#define REACHIN_CAP_TEXTURES_RAW (1u << 5)

/* Result flags on ReachinAssetsInfo (uint32_t bitmask). */
#define REACHIN_RESULT_HAS_OPTICS_V1 (1u << 0)
#define REACHIN_RESULT_HAS_ALIGNMENT (1u << 1)
/* Presence in core results; v1.0 has no views for reference/contact data. */
#define REACHIN_RESULT_HAS_REFERENCE (1u << 2)
#define REACHIN_RESULT_HAS_CONTACT (1u << 3)
#define REACHIN_RESULT_NORMAL_DX (1u << 4)

/* LOD flags on ReachinLodMeshView (uint32_t bitmask). */
#define REACHIN_LOD_HAS_TANGENTS (1u << 0)
#define REACHIN_LOD_TOPOLOGY_MATCHES (1u << 1)

/* Body input kind for ReachinGenerateRequest.body_kind. */
#define REACHIN_BODY_BUNDLED 0u
#define REACHIN_BODY_MESH 1u

/* Raw 8-bit texture channels returned by reachin_assets_get_texture_u8(). */
#define REACHIN_TEXTURE_BASE_COLOR 0u
#define REACHIN_TEXTURE_NORMAL 1u
#define REACHIN_TEXTURE_ORM 2u
#define REACHIN_TEXTURE_DENIER_STRETCH_ALPHA 3u
#define REACHIN_TEXTURE_MICRO_DETAIL_NORMAL 4u
#define REACHIN_TEXTURE_BODY_OCCLUSION_MASK 5u
#define REACHIN_TEXTURE_OPTICS_V1 6u
/* Optional linear RGBA8, tiled like micro normal. RG = 128 + 127 * coverage-weighted
 * (cos 2theta, sin 2theta), B = loop coverage, A = 255. UV convention even for DX. */
#define REACHIN_TEXTURE_MICRO_KNIT_AXIS 7u

/* Texture color space markers on ReachinImageView.color_space. */
#define REACHIN_COLORSPACE_LINEAR 0u
#define REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A 1u

/* Opaque handle owning generated static assets. */
typedef struct ReachinStaticAssets ReachinStaticAssets;
typedef struct ReachinVerifiedChartedPair ReachinVerifiedChartedPair;

typedef struct ReachinAbiVersion {
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t abi_patch;
    uint32_t capabilities;
    const char* core_version;
    const char* recipe_schema_version;
} ReachinAbiVersion;

typedef struct ReachinGenerateRequest {
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t struct_size;
    uint32_t body_kind;
    const uint8_t* recipe_json;
    size_t recipe_json_len;
    const float* body_positions;
    size_t body_position_floats;
    const uint32_t* body_indices;
    size_t body_index_count;
} ReachinGenerateRequest;

typedef struct ReachinAssetsInfo {
    uint32_t lod_count;
    uint32_t result_flags;
    uint32_t topology_warning_count;
    uint32_t tangent_warning_count;
    uint32_t texture_resolution;
    uint32_t micro_detail_resolution;
    uint32_t optics_v1_width;
    uint32_t optics_v1_height;
    uint32_t displacement_width;
    uint32_t displacement_height;
} ReachinAssetsInfo;

typedef struct ReachinVertex {
    float position[3];
    float normal[3];
    float tangent[4];
    float uv[2];
    float stretch;
    float s_param;
    uint16_t joints[4];
    float weights[4];
} ReachinVertex;

typedef struct ReachinLodMeshView {
    uint32_t lod_index;
    uint32_t flags;
    const ReachinVertex* vertices;
    size_t vertex_count;
    const uint32_t* indices;
    size_t index_count;
    size_t triangle_count;
    uint32_t expected_pieces;
    uint32_t piece_count;
    const uint32_t* piece_triangles;
} ReachinLodMeshView;

typedef struct ReachinBodyAlignment {
    double canonical_from_positions[16];
    double positions_from_canonical[16];
    float meters_per_position_unit;
    float shift_meters[3];
    uint32_t rotated_z_up;
} ReachinBodyAlignment;

typedef struct ReachinStockingOpticalExt {
    float denier;
    float stretch_power;
    float fresnel_beta;
    float absorption_k;
} ReachinStockingOpticalExt;

typedef struct ReachinOpenPbrSurface {
    float base_weight;
    float base_color[3];
    float base_diffuse_roughness;
    float base_metalness;

    float specular_weight;
    float specular_color[3];
    float specular_roughness;
    float specular_roughness_anisotropy;
    float specular_ior;

    float coat_weight;
    float coat_color[3];
    float coat_roughness;
    float coat_roughness_anisotropy;
    float coat_ior;
    float coat_darkening;

    float fuzz_weight;
    float fuzz_color[3];
    float fuzz_roughness;

    uint32_t geometry_thin_walled;
    float geometry_opacity;

    ReachinStockingOpticalExt stocking_ext;
} ReachinOpenPbrSurface;

typedef struct ReachinImageView {
    uint32_t width;
    uint32_t height;
    uint32_t channels;
    uint32_t color_space;
    const uint8_t* data;
    size_t byte_len;
} ReachinImageView;

typedef struct ReachinFilamentInput {
    float coverage;
    float beer_normal;
    float ior;
    float roughness;
    float spread;
    float axis_rad;
    uint32_t has_axis;
} ReachinFilamentInput;

typedef struct ReachinFilamentResponse {
    float hole;
    float yarn;
    float reflected;
    float residual;
    float directional;
    uint32_t has_directional;
} ReachinFilamentResponse;

/* Version & diagnostics */
REACHIN_FFI_API ReachinAbiVersion reachin_abi_version(void);
REACHIN_FFI_API bool reachin_abi_is_compatible(uint32_t requested_major, uint32_t requested_minor);
REACHIN_FFI_API const char* reachin_last_error_message(void);
REACHIN_FFI_API size_t reachin_last_error_len(void);
REACHIN_FFI_API void reachin_clear_last_error(void);
REACHIN_FFI_API size_t reachin_live_handle_count(void);

/* Generation & lifetime
 * Non-null request must have a readable, aligned prefix. On a compatible
 * version/size it must be a complete, initialized ReachinGenerateRequest.
 * Nonempty input buffers must be readable, aligned, initialized and unchanged
 * for the call. Non-null out_assets must be a separate writable, aligned slot
 * initialized to NULL. Failures leave it NULL; no previous handle is freed.
 */
REACHIN_FFI_API int32_t reachin_generate_static_assets(
    const ReachinGenerateRequest* request,
    ReachinStaticAssets** out_assets
);
REACHIN_FFI_API void reachin_static_assets_free(ReachinStaticAssets* assets);

/* Optional, versioned native attachment extension. side: 0 = left, 1 = right.
 * Request pointers hold UTF-8 recipe and neutral HostRigV1 probe JSON. Input
 * buffers must be readable, unchanged, <=64 KiB recipe / <=16 MiB probe.
 * out_assets starts NULL, remains NULL on failure; normal asset free applies.
 * The borrowed receipt describes the render-split LOD0 vertex order.
 * get_native_attachment returns NOT_AVAILABLE for ordinary static handles.
 */
REACHIN_FFI_API int32_t reachin_generate_native_attachment_v1(
    const uint8_t* recipe_utf8, size_t recipe_len,
    const uint8_t* probe_utf8, size_t probe_len, uint32_t side,
    ReachinStaticAssets** out_assets
);
/* Optional dyed request, <=1 MiB UTF-8 JSON; same probe, side, ownership,
 * and output slot rules. The receipt adds a "dyed" subrecord (material hashes,
 * product identity and resolved recipe); the old generator is unchanged.
 * The request names an explicit absolute retained layer file; PNG / static SVG masks
 * are read via the existing checked retained-document contract. Native receipt
 * document names the verified source basename (not an archive path);
 * source_document_embedded/source_resources_embedded are false.
 */
REACHIN_FFI_API int32_t reachin_generate_dyed_native_attachment_v1(
    const uint8_t* request_utf8, size_t request_len,
    const uint8_t* probe_utf8, size_t probe_len, uint32_t side,
    ReachinStaticAssets** out_assets
);
/* Optional pose-optics snapshot, <=16 MiB UTF-8 JSON.
 * Requires exact canonical neutral render-split LOD0 positions, indices, UVs,
 * and corresponding posed positions for one plain Standard open-toe side.
 * Returned assets keep neutral LOD0 and contain refreshed nominal material
 * textures; the borrowed receipt schema is reachin-native-pose-optics.v1.
 * Same output ownership/limits as above. No collision or live-pose claim.
 */
REACHIN_FFI_API int32_t reachin_generate_native_pose_optics_v1(
    const uint8_t* recipe_utf8, size_t recipe_len,
    const uint8_t* snapshot_utf8, size_t snapshot_len, uint32_t side,
    ReachinStaticAssets** out_assets
);
REACHIN_FFI_API int32_t reachin_assets_get_native_attachment_json_v1(
    const ReachinStaticAssets* assets, const char** out_utf8, size_t* out_len
);

/* Optional exact three-file charted-pair V1 verification. Bounded input,
 * regenerated canonical byte equality, no file access or pose binding.
 * Domains 0 left, 1 right, 2 shared transition. Texture pointers valid only
 * while the owned result lives. Free exactly once. Missing symbol = unsupported.
 */
REACHIN_FFI_API int32_t reachin_verify_charted_pair_v1(
    const uint8_t* recipe_utf8, size_t recipe_len,
    const uint8_t* receipt_utf8, size_t receipt_len,
    const uint8_t* glb, size_t glb_len,
    ReachinVerifiedChartedPair** out_pair
);
REACHIN_FFI_API int32_t reachin_charted_pair_get_texture_v1(
    const ReachinVerifiedChartedPair* pair, uint32_t domain, uint32_t kind,
    ReachinImageView* out_view
);
REACHIN_FFI_API void reachin_charted_pair_free_v1(ReachinVerifiedChartedPair* pair);

/* Read-only result accessors (pointers valid until reachin_static_assets_free) */
REACHIN_FFI_API int32_t reachin_assets_get_info(
    const ReachinStaticAssets* assets,
    ReachinAssetsInfo* out_info
);
REACHIN_FFI_API int32_t reachin_assets_get_lod_mesh(
    const ReachinStaticAssets* assets,
    uint32_t lod_index,
    ReachinLodMeshView* out_view
);
REACHIN_FFI_API int32_t reachin_assets_get_alignment(
    const ReachinStaticAssets* assets,
    ReachinBodyAlignment* out_alignment
);
REACHIN_FFI_API int32_t reachin_assets_get_material(
    const ReachinStaticAssets* assets,
    ReachinOpenPbrSurface* out_material
);
REACHIN_FFI_API int32_t reachin_assets_get_texture_u8(
    const ReachinStaticAssets* assets,
    uint32_t kind,
    ReachinImageView* out_view
);
REACHIN_FFI_API int32_t reachin_assets_get_displacement_u16(
    const ReachinStaticAssets* assets,
    const uint16_t** out_data,
    uint32_t* out_width,
    uint32_t* out_height,
    size_t* out_len
);
REACHIN_FFI_API int32_t reachin_assets_get_topology_warning(
    const ReachinStaticAssets* assets,
    uint32_t index,
    const char** out_utf8,
    size_t* out_len
);
REACHIN_FFI_API int32_t reachin_assets_get_tangent_warning(
    const ReachinStaticAssets* assets,
    uint32_t index,
    const char** out_utf8,
    size_t* out_len
);

/*
 * Optional symbol: verify availability before requesting a triangle budget on
 * an unknown DLL. Returns borrowed NUL-terminated UTF-8 JSON, out_len excluding
 * the terminator. NOT_AVAILABLE means no explicit request (null/zero outputs).
 * Upgraded libraries leave existing 1.0 structs and flags unchanged.
 */
REACHIN_FFI_API int32_t reachin_assets_get_render_budget_json_v1(
    const ReachinStaticAssets* assets,
    const char** out_utf8,
    size_t* out_len
);

/* Optical reference sampling (matches reachin_textile::optics) */
REACHIN_FFI_API int32_t reachin_eval_opacity_v1(
    const float* optics_rgb_or_null,
    float fallback_alpha,
    float ndotv,
    float fresnel_beta,
    float* out_opacity
);
REACHIN_FFI_API int32_t reachin_filament_from_v1_rgb8(
    const uint8_t optics_rgb8[3],
    float ior,
    float roughness,
    float spread,
    uint32_t has_axis,
    float axis_rad,
    ReachinFilamentInput* out_input
);
REACHIN_FFI_API int32_t reachin_sample_filament(
    const ReachinFilamentInput* input,
    const float view_tbn[3],
    const float light_tbn[3],
    ReachinFilamentResponse* out_response
);

/* Optional Multi-Item Contract v1 symbols (#221).
 * Strictly additive: existing ABI 1.0 structs, flags and entrypoints remain unchanged.
 * Hosts MUST verify symbol availability and capabilities before mutating scene state.
 */
#define REACHIN_MULTI_ITEM_CAP_BUNDLED (1u << 0)
#define REACHIN_MULTI_ITEM_CAP_EXPLICIT_BODY (1u << 1)
#define REACHIN_MULTI_ITEM_CAP_SINGLE_LEG (1u << 2)
#define REACHIN_MULTI_ITEM_CAP_MANIFEST_V1 (1u << 3)
#define REACHIN_MULTI_ITEM_CAP_TRANSACTIONAL_EDIT (1u << 4)

typedef struct ReachinMultiItemBundle ReachinMultiItemBundle;

REACHIN_FFI_API uint32_t reachin_multi_item_capabilities_v1(void);
REACHIN_FFI_API size_t reachin_live_multi_item_handle_count(void);
REACHIN_FFI_API int32_t reachin_generate_multi_item_v1(
    const uint8_t* request_json,
    size_t request_json_len,
    uint32_t body_kind,
    const float* body_positions,
    size_t body_position_floats,
    const uint32_t* body_indices,
    size_t body_index_count,
    ReachinMultiItemBundle** out_bundle
);
/* Repeat the original body kind and, for an explicit mesh, the identical ordered
 * position and index values (a different buffer address is fine). A missing or
 * different explicit body returns REACHIN_STATUS_INVALID_BODY; generate a new
 * bundle to change bodies. An error leaves the original handle valid. */
REACHIN_FFI_API int32_t reachin_multi_item_apply_edit_v1(
    const ReachinMultiItemBundle* bundle,
    const uint8_t* edit_json,
    size_t edit_json_len,
    uint32_t body_kind,
    const float* body_positions,
    size_t body_position_floats,
    const uint32_t* body_indices,
    size_t body_index_count,
    ReachinMultiItemBundle** out_next_bundle
);
REACHIN_FFI_API void reachin_multi_item_bundle_free(ReachinMultiItemBundle* bundle);
REACHIN_FFI_API int32_t reachin_multi_item_get_manifest_json_v1(
    const ReachinMultiItemBundle* bundle,
    const char** out_utf8,
    size_t* out_len
);
REACHIN_FFI_API int32_t reachin_multi_item_get_item_count_v1(
    const ReachinMultiItemBundle* bundle,
    size_t* out_count
);
REACHIN_FFI_API int32_t reachin_multi_item_get_item_id_v1(
    const ReachinMultiItemBundle* bundle,
    size_t index,
    const char** out_utf8,
    size_t* out_len
);
/* Optional common neutral Standard body view: exactly one visible independent
 * item per leg, both with identical canonical backing. Buffers borrow the
 * bundle, in right-handed Y-up meters, and are not separately freed. */
typedef struct ReachinBilateralBodyVertex {
    float position[3];
    float normal[3];
} ReachinBilateralBodyVertex;
typedef struct ReachinBilateralBodyView {
    const ReachinBilateralBodyVertex* vertices;
    size_t vertex_count;
    const uint32_t* indices;
    size_t index_count;
} ReachinBilateralBodyView;
REACHIN_FFI_API int32_t reachin_multi_item_borrow_bilateral_body_v1(
    const ReachinMultiItemBundle* bundle,
    ReachinBilateralBodyView* out_view
);
/* Borrowed view valid until bundle free; do NOT pass to reachin_static_assets_free. */
REACHIN_FFI_API int32_t reachin_multi_item_borrow_item_assets_v1(
    const ReachinMultiItemBundle* bundle,
    const uint8_t* item_id_utf8,
    size_t item_id_len,
    const ReachinStaticAssets** out_assets
);

#ifdef __cplusplus
}
#endif

#endif /* REACHIN_FFI_H */
