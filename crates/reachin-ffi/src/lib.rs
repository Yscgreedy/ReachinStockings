//! Versioned C ABI (v1.0.0) over `reachin-export::generate_static_assets`
//! and `reachin-textile::optics`.
//!
//! This crate has no GPU, windowing, or host SDK dependencies. All fallible
//! entrypoints catch Rust panics and store diagnostics in thread-local storage.

mod charted_pair;
mod handle;
mod multi_item;
mod native_attachment;
mod types;

pub use handle::ReachinStaticAssets;
pub use multi_item::*;
pub use types::*;

use handle::{build_handle, build_handle_from_ref, classify_generation_error, sanitize_c_string};
use types::GenerateRequestPrefix;

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicUsize, Ordering};

use reachin_core::Recipe;
use reachin_export::{StaticBody, generate_static_assets};
use reachin_textile::optics::{Filament, opacity_v1};

pub const REACHIN_ABI_MAJOR: u32 = 1;
pub const REACHIN_ABI_MINOR: u32 = 0;
pub const REACHIN_ABI_PATCH: u32 = 0;

pub const REACHIN_STATUS_OK: i32 = 0;
pub const REACHIN_STATUS_INVALID_ARGUMENT: i32 = 1;
pub const REACHIN_STATUS_INCOMPATIBLE_VERSION: i32 = 2;
pub const REACHIN_STATUS_INVALID_RECIPE: i32 = 3;
pub const REACHIN_STATUS_INVALID_BODY: i32 = 4;
pub const REACHIN_STATUS_GENERATION_FAILED: i32 = 5;
pub const REACHIN_STATUS_OUT_OF_RANGE: i32 = 6;
pub const REACHIN_STATUS_NOT_AVAILABLE: i32 = 7;
pub const REACHIN_STATUS_INTERNAL_PANIC: i32 = 99;

pub const REACHIN_CAP_BUNDLED_BODY: u32 = 1 << 0;
pub const REACHIN_CAP_EXPLICIT_BODY: u32 = 1 << 1;
pub const REACHIN_CAP_OPTICS_V1: u32 = 1 << 2;
pub const REACHIN_CAP_FILAMENT_PROBE: u32 = 1 << 3;
pub const REACHIN_CAP_OPENPBR_SURFACE: u32 = 1 << 4;
pub const REACHIN_CAP_TEXTURES_RAW: u32 = 1 << 5;

const ALL_CAPABILITIES: u32 = REACHIN_CAP_BUNDLED_BODY
    | REACHIN_CAP_EXPLICIT_BODY
    | REACHIN_CAP_OPTICS_V1
    | REACHIN_CAP_FILAMENT_PROBE
    | REACHIN_CAP_OPENPBR_SURFACE
    | REACHIN_CAP_TEXTURES_RAW;

pub const REACHIN_RESULT_HAS_OPTICS_V1: u32 = 1 << 0;
pub const REACHIN_RESULT_HAS_ALIGNMENT: u32 = 1 << 1;
pub const REACHIN_RESULT_HAS_REFERENCE: u32 = 1 << 2;
pub const REACHIN_RESULT_HAS_CONTACT: u32 = 1 << 3;
pub const REACHIN_RESULT_NORMAL_DX: u32 = 1 << 4;

pub const REACHIN_LOD_HAS_TANGENTS: u32 = 1 << 0;
pub const REACHIN_LOD_TOPOLOGY_MATCHES: u32 = 1 << 1;

pub const REACHIN_BODY_BUNDLED: u32 = 0;
pub const REACHIN_BODY_MESH: u32 = 1;

pub const REACHIN_TEXTURE_BASE_COLOR: u32 = 0;
pub const REACHIN_TEXTURE_NORMAL: u32 = 1;
pub const REACHIN_TEXTURE_ORM: u32 = 2;
pub const REACHIN_TEXTURE_DENIER_STRETCH_ALPHA: u32 = 3;
pub const REACHIN_TEXTURE_MICRO_DETAIL_NORMAL: u32 = 4;
pub const REACHIN_TEXTURE_BODY_OCCLUSION_MASK: u32 = 5;
pub const REACHIN_TEXTURE_OPTICS_V1: u32 = 6;
pub const REACHIN_TEXTURE_MICRO_KNIT_AXIS: u32 = 7;

pub const REACHIN_COLORSPACE_LINEAR: u32 = 0;
pub const REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A: u32 = 1;

const CORE_VERSION_CS: &CStr = match CStr::from_bytes_with_nul(
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes(),
) {
    Ok(s) => s,
    Err(_) => panic!("CARGO_PKG_VERSION contains NUL"),
};

const SCHEMA_VERSION_CS: &CStr = c"0.1.0";

static LIVE_HANDLES: AtomicUsize = AtomicUsize::new(0);
static LIVE_MULTI_ITEM_HANDLES: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

fn set_last_error(message: impl Into<String>) {
    let raw = message.into();
    let sanitized = if raw.as_bytes().contains(&0) {
        raw.replace('\0', "?")
    } else {
        raw
    };
    let cstr = CString::new(sanitized).unwrap_or_else(|_| c"error formatting message".to_owned());
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = cstr;
    });
}

fn clear_last_error() {
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = CString::default();
    });
}

fn fail(status: i32, message: impl Into<String>) -> i32 {
    set_last_error(message);
    status
}

fn ffi_guard<F>(f: F) -> i32
where
    F: FnOnce() -> i32,
{
    clear_last_error();
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(status) => status,
        Err(payload) => {
            let detail = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic payload".to_owned()
            };
            fail(
                REACHIN_STATUS_INTERNAL_PANIC,
                format!("internal Rust panic caught at ABI boundary: {detail}"),
            )
        }
    }
}

// Retained for future minor bumps where REACHIN_ABI_MINOR > 0.
#[allow(clippy::absurd_extreme_comparisons)]
fn is_version_compatible(major: u32, minor: u32) -> bool {
    major == REACHIN_ABI_MAJOR && minor <= REACHIN_ABI_MINOR
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_abi_version() -> ReachinAbiVersion {
    ReachinAbiVersion {
        abi_major: REACHIN_ABI_MAJOR,
        abi_minor: REACHIN_ABI_MINOR,
        abi_patch: REACHIN_ABI_PATCH,
        capabilities: ALL_CAPABILITIES,
        core_version: CORE_VERSION_CS.as_ptr(),
        recipe_schema_version: SCHEMA_VERSION_CS.as_ptr(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_abi_is_compatible(requested_major: u32, requested_minor: u32) -> bool {
    is_version_compatible(requested_major, requested_minor)
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_last_error_message() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_last_error_len() -> usize {
    LAST_ERROR.with(|slot| slot.borrow().as_bytes().len())
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_clear_last_error() {
    clear_last_error();
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_live_handle_count() -> usize {
    LIVE_HANDLES.load(Ordering::Acquire)
}

/// # Safety
/// A non-null `request` must point to a readable, initialized ABI prefix
/// (three consecutive `u32` values). A compatible prefix declaring the exact
/// request size must be followed by the rest of a valid, aligned request.
/// Request storage and non-empty input buffers must remain initialized,
/// readable, aligned and unchanged through the call.
/// A non-null `out_assets` must point to a separate writable, aligned, initially
/// null slot that does not overlap inputs. This function never frees an existing
/// handle. Copy any borrowed last-error text before the next fallible call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_generate_static_assets(
    request: *const ReachinGenerateRequest,
    out_assets: *mut *mut ReachinStaticAssets,
) -> i32 {
    ffi_guard(|| {
        if out_assets.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "out_assets is null");
        }
        unsafe { out_assets.write(ptr::null_mut()) };
        if request.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "request is null");
        }
        let [abi_major, abi_minor, struct_size] =
            unsafe { request.cast::<GenerateRequestPrefix>().read() };
        if !is_version_compatible(abi_major, abi_minor) {
            return fail(
                REACHIN_STATUS_INCOMPATIBLE_VERSION,
                format!(
                    "incompatible ABI version {abi_major}.{abi_minor}; library is {REACHIN_ABI_MAJOR}.{REACHIN_ABI_MINOR}"
                ),
            );
        }
        let expected_size = size_of::<ReachinGenerateRequest>() as u32;
        if struct_size != expected_size {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                format!(
                    "invalid ReachinGenerateRequest.struct_size {struct_size}; expected {expected_size}"
                ),
            );
        }
        let req = unsafe { request.read() };
        if req.recipe_json.is_null() || req.recipe_json_len == 0 {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "recipe_json is null or empty",
            );
        }
        if req.recipe_json_len > isize::MAX as usize {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "recipe_json_len exceeds maximum addressable slice size",
            );
        }
        let recipe_bytes = unsafe { slice::from_raw_parts(req.recipe_json, req.recipe_json_len) };
        let recipe_str = match std::str::from_utf8(recipe_bytes) {
            Ok(s) => s,
            Err(err) => {
                return fail(
                    REACHIN_STATUS_INVALID_RECIPE,
                    format!("recipe_json is not valid UTF-8: {err}"),
                );
            }
        };
        let recipe = match Recipe::from_json(recipe_str) {
            Ok(r) => r,
            Err(err) => {
                return fail(
                    REACHIN_STATUS_INVALID_RECIPE,
                    format!("failed to parse recipe JSON: {err}"),
                );
            }
        };

        let result = match req.body_kind {
            REACHIN_BODY_BUNDLED => {
                if !req.body_positions.is_null()
                    || req.body_position_floats != 0
                    || !req.body_indices.is_null()
                    || req.body_index_count != 0
                {
                    return fail(
                        REACHIN_STATUS_INVALID_ARGUMENT,
                        "bundled body request must leave explicit mesh buffers null and zero-length",
                    );
                }
                generate_static_assets(&recipe, StaticBody::Bundled)
            }
            REACHIN_BODY_MESH => {
                if req.body_positions.is_null() && req.body_position_floats != 0 {
                    return fail(
                        REACHIN_STATUS_INVALID_ARGUMENT,
                        "body_positions is null with non-zero body_position_floats",
                    );
                }
                if req.body_indices.is_null() && req.body_index_count != 0 {
                    return fail(
                        REACHIN_STATUS_INVALID_ARGUMENT,
                        "body_indices is null with non-zero body_index_count",
                    );
                }
                if req.body_position_floats == 0 || req.body_index_count == 0 {
                    return fail(
                        REACHIN_STATUS_INVALID_BODY,
                        "explicit body mesh has no vertices or no indices",
                    );
                }
                if !req.body_position_floats.is_multiple_of(3) {
                    return fail(
                        REACHIN_STATUS_INVALID_ARGUMENT,
                        "body_position_floats must be a multiple of 3",
                    );
                }
                if !req.body_index_count.is_multiple_of(3) {
                    return fail(
                        REACHIN_STATUS_INVALID_ARGUMENT,
                        "body_index_count must be a multiple of 3",
                    );
                }
                if req.body_position_floats > (isize::MAX as usize) / size_of::<f32>()
                    || req.body_index_count > (isize::MAX as usize) / size_of::<u32>()
                {
                    return fail(
                        REACHIN_STATUS_INVALID_ARGUMENT,
                        "explicit body buffer length exceeds maximum addressable slice size",
                    );
                }
                let pos_slice =
                    unsafe { slice::from_raw_parts(req.body_positions, req.body_position_floats) };
                let indices =
                    unsafe { slice::from_raw_parts(req.body_indices, req.body_index_count) };
                let positions: Vec<[f32; 3]> = pos_slice
                    .as_chunks::<3>().0.iter()
                    .map(|c| [c[0], c[1], c[2]])
                    .collect();
                generate_static_assets(
                    &recipe,
                    StaticBody::Mesh {
                        positions: &positions,
                        indices,
                    },
                )
            }
            other => {
                return fail(
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    format!("unsupported body_kind {other}"),
                );
            }
        };

        match result.and_then(|assets| build_handle(&recipe, assets)) {
            Ok(handle) => {
                let handle = Box::new(handle);
                unsafe { *out_assets = Box::into_raw(handle) };
                REACHIN_STATUS_OK
            }
            Err(err) => {
                let status = classify_generation_error(&err);
                fail(status, err)
            }
        }
    })
}

/// # Safety
/// `assets` must be null or a handle previously returned by
/// `reachin_generate_static_assets` that has not yet been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_static_assets_free(assets: *mut ReachinStaticAssets) {
    if !assets.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            drop(unsafe { Box::from_raw(assets) });
        }));
    }
}

/// Borrowed UTF-8 JSON receipt for an explicit static LOD0 render triangle budget.
/// No receipt is present for the legacy, null or omitted request.
///
/// # Safety
/// `assets` must be a valid live handle; `out_utf8` and `out_len` must be valid
/// writable pointers. The returned string remains valid until handle release.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_render_budget_json_v1(
    assets: *const ReachinStaticAssets,
    out_utf8: *mut *const c_char,
    out_len: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() || out_utf8.is_null() || out_len.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "assets, out_utf8 or out_len is null",
            );
        }
        unsafe {
            *out_utf8 = ptr::null();
            *out_len = 0;
        }
        match unsafe { &*assets }.render_budget_json.as_ref() {
            Some(json) => {
                unsafe {
                    *out_utf8 = json.as_ptr();
                    *out_len = json.as_bytes().len();
                }
                REACHIN_STATUS_OK
            }
            None => REACHIN_STATUS_NOT_AVAILABLE,
        }
    })
}

/// # Safety
/// `assets` and `out_info` must be valid, properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_info(
    assets: *const ReachinStaticAssets,
    out_info: *mut ReachinAssetsInfo,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() || out_info.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "assets or out_info is null",
            );
        }
        let handle = unsafe { &*assets };
        unsafe { *out_info = handle.info };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// `assets` and `out_view` must be valid, properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_lod_mesh(
    assets: *const ReachinStaticAssets,
    lod_index: u32,
    out_view: *mut ReachinLodMeshView,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() || out_view.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "assets or out_view is null",
            );
        }
        let handle = unsafe { &*assets };
        let Some(lod) = handle.lods.get(lod_index as usize) else {
            return fail(
                REACHIN_STATUS_OUT_OF_RANGE,
                format!(
                    "lod_index {lod_index} out of range (lod_count = {})",
                    handle.lods.len()
                ),
            );
        };
        unsafe {
            *out_view = ReachinLodMeshView {
                lod_index,
                flags: lod.flags,
                vertices: lod.vertices.as_ptr(),
                vertex_count: lod.vertices.len(),
                indices: lod.indices.as_ptr(),
                index_count: lod.indices.len(),
                triangle_count: lod.indices.len() / 3,
                expected_pieces: lod.expected_pieces,
                piece_count: lod.piece_triangles.len() as u32,
                piece_triangles: lod.piece_triangles.as_ptr(),
            };
        }
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// `assets` and `out_alignment` must be valid, properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_alignment(
    assets: *const ReachinStaticAssets,
    out_alignment: *mut ReachinBodyAlignment,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() || out_alignment.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "assets or out_alignment is null",
            );
        }
        let handle = unsafe { &*assets };
        let Some(alignment) = handle.alignment else {
            return fail(
                REACHIN_STATUS_NOT_AVAILABLE,
                "body alignment is not available for this body profile",
            );
        };
        unsafe { *out_alignment = alignment };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// `assets` and `out_material` must be valid, properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_material(
    assets: *const ReachinStaticAssets,
    out_material: *mut ReachinOpenPbrSurface,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() || out_material.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "assets or out_material is null",
            );
        }
        let handle = unsafe { &*assets };
        unsafe { *out_material = handle.material };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// `assets` and `out_view` must be valid, properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_texture_u8(
    assets: *const ReachinStaticAssets,
    kind: u32,
    out_view: *mut ReachinImageView,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() || out_view.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "assets or out_view is null",
            );
        }
        let handle = unsafe { &*assets };
        let t = &handle.textures;
        let view = match kind {
            REACHIN_TEXTURE_BASE_COLOR => ReachinImageView {
                width: t.base_color.width,
                height: t.base_color.height,
                channels: 4,
                color_space: REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A,
                data: t.base_color.pixels.as_ptr(),
                byte_len: t.base_color.pixels.len(),
            },
            REACHIN_TEXTURE_NORMAL => ReachinImageView {
                width: t.normal.width,
                height: t.normal.height,
                channels: 4,
                color_space: REACHIN_COLORSPACE_LINEAR,
                data: t.normal.pixels.as_ptr(),
                byte_len: t.normal.pixels.len(),
            },
            REACHIN_TEXTURE_ORM => ReachinImageView {
                width: t.orm.width,
                height: t.orm.height,
                channels: 4,
                color_space: REACHIN_COLORSPACE_LINEAR,
                data: t.orm.pixels.as_ptr(),
                byte_len: t.orm.pixels.len(),
            },
            REACHIN_TEXTURE_DENIER_STRETCH_ALPHA => ReachinImageView {
                width: t.denier_stretch_alpha.width,
                height: t.denier_stretch_alpha.height,
                channels: 4,
                color_space: REACHIN_COLORSPACE_LINEAR,
                data: t.denier_stretch_alpha.pixels.as_ptr(),
                byte_len: t.denier_stretch_alpha.pixels.len(),
            },
            REACHIN_TEXTURE_MICRO_DETAIL_NORMAL => ReachinImageView {
                width: t.micro_detail_normal.width,
                height: t.micro_detail_normal.height,
                channels: 4,
                color_space: REACHIN_COLORSPACE_LINEAR,
                data: t.micro_detail_normal.pixels.as_ptr(),
                byte_len: t.micro_detail_normal.pixels.len(),
            },
            REACHIN_TEXTURE_BODY_OCCLUSION_MASK => ReachinImageView {
                width: t.body_occlusion_mask.width,
                height: t.body_occlusion_mask.height,
                channels: 4,
                color_space: REACHIN_COLORSPACE_LINEAR,
                data: t.body_occlusion_mask.pixels.as_ptr(),
                byte_len: t.body_occlusion_mask.pixels.len(),
            },
            REACHIN_TEXTURE_MICRO_KNIT_AXIS => {
                let Some(axis) = &t.micro_knit_axis else {
                    return fail(REACHIN_STATUS_NOT_AVAILABLE, "weave has no knit axis");
                };
                ReachinImageView {
                    width: axis.width,
                    height: axis.height,
                    channels: 4,
                    color_space: REACHIN_COLORSPACE_LINEAR,
                    data: axis.pixels.as_ptr(),
                    byte_len: axis.pixels.len(),
                }
            }
            REACHIN_TEXTURE_OPTICS_V1 => {
                let Some(optics) = handle.optical_footprint.as_ref() else {
                    return fail(
                        REACHIN_STATUS_NOT_AVAILABLE,
                        "Optics V1 texture was not enabled in the recipe",
                    );
                };
                ReachinImageView {
                    width: optics.width,
                    height: optics.height,
                    channels: 3,
                    color_space: REACHIN_COLORSPACE_LINEAR,
                    data: optics.pixels_rgb.as_ptr(),
                    byte_len: optics.pixels_rgb.len(),
                }
            }
            other => {
                return fail(
                    REACHIN_STATUS_OUT_OF_RANGE,
                    format!("unknown texture kind {other}"),
                );
            }
        };
        unsafe { *out_view = view };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// All non-null output pointers must be valid and properly aligned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_displacement_u16(
    assets: *const ReachinStaticAssets,
    out_data: *mut *const u16,
    out_width: *mut u32,
    out_height: *mut u32,
    out_len: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null()
            || out_data.is_null()
            || out_width.is_null()
            || out_height.is_null()
            || out_len.is_null()
        {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "one or more displacement arguments are null",
            );
        }
        let handle = unsafe { &*assets };
        let t = &handle.textures;
        unsafe {
            *out_data = t.displacement_u16.as_ptr();
            *out_width = t.displacement_width;
            *out_height = t.displacement_height;
            *out_len = t.displacement_u16.len();
        }
        REACHIN_STATUS_OK
    })
}

fn get_warning_entry(
    warnings: &[CString],
    index: u32,
    out_utf8: *mut *const c_char,
    out_len: *mut usize,
) -> i32 {
    if out_utf8.is_null() || out_len.is_null() {
        return fail(
            REACHIN_STATUS_INVALID_ARGUMENT,
            "out_utf8 or out_len is null",
        );
    }
    let Some(msg) = warnings.get(index as usize) else {
        return fail(
            REACHIN_STATUS_OUT_OF_RANGE,
            format!("warning index {index} out of range (count = {})", warnings.len()),
        );
    };
    unsafe {
        *out_utf8 = msg.as_ptr();
        *out_len = msg.as_bytes().len();
    }
    REACHIN_STATUS_OK
}

/// # Safety
/// `assets`, `out_utf8`, and `out_len` must be valid, properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_topology_warning(
    assets: *const ReachinStaticAssets,
    index: u32,
    out_utf8: *mut *const c_char,
    out_len: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "assets is null");
        }
        let handle = unsafe { &*assets };
        get_warning_entry(&handle.topology_warnings, index, out_utf8, out_len)
    })
}

/// # Safety
/// `assets`, `out_utf8`, and `out_len` must be valid, properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_tangent_warning(
    assets: *const ReachinStaticAssets,
    index: u32,
    out_utf8: *mut *const c_char,
    out_len: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "assets is null");
        }
        let handle = unsafe { &*assets };
        get_warning_entry(&handle.tangent_warnings, index, out_utf8, out_len)
    })
}

/// # Safety
/// `out_opacity` must be valid and properly aligned. If `optics_rgb_or_null` is
/// non-null, it must point to 3 readable `f32` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_eval_opacity_v1(
    optics_rgb_or_null: *const f32,
    fallback_alpha: f32,
    ndotv: f32,
    fresnel_beta: f32,
    out_opacity: *mut f32,
) -> i32 {
    ffi_guard(|| {
        if out_opacity.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "out_opacity is null");
        }
        let rgb = if optics_rgb_or_null.is_null() {
            None
        } else {
            let s = unsafe { slice::from_raw_parts(optics_rgb_or_null, 3) };
            Some([s[0], s[1], s[2]])
        };
        unsafe { *out_opacity = opacity_v1(rgb, fallback_alpha, ndotv, fresnel_beta) };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// `optics_rgb8` must point to 3 readable `u8` values and `out_input` must be
/// valid and properly aligned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_filament_from_v1_rgb8(
    optics_rgb8: *const u8,
    ior: f32,
    roughness: f32,
    spread: f32,
    has_axis: u32,
    axis_rad: f32,
    out_input: *mut ReachinFilamentInput,
) -> i32 {
    ffi_guard(|| {
        if optics_rgb8.is_null() || out_input.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "optics_rgb8 or out_input is null",
            );
        }
        if has_axis > 1 {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                format!("has_axis must be 0 or 1, got {has_axis}"),
            );
        }
        let rgb_slice = unsafe { slice::from_raw_parts(optics_rgb8, 3) };
        let rgb = [rgb_slice[0], rgb_slice[1], rgb_slice[2]];
        let axis = (has_axis == 1).then_some(axis_rad);
        let Some(filament) = Filament::from_v1(rgb, ior, roughness, spread, axis) else {
            return fail(
                REACHIN_STATUS_NOT_AVAILABLE,
                "static or invalid Optics V1 texel cannot be decomposed into a filament probe",
            );
        };
        unsafe {
            *out_input = ReachinFilamentInput {
                coverage: filament.coverage,
                beer_normal: filament.beer_normal,
                ior: filament.ior,
                roughness: filament.roughness,
                spread: filament.spread,
                axis_rad: filament.axis_rad.unwrap_or(0.0),
                has_axis: u32::from(filament.axis_rad.is_some()),
            };
        }
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// `input`, `view_tbn`, `light_tbn`, and `out_response` must be valid and
/// properly aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_sample_filament(
    input: *const ReachinFilamentInput,
    view_tbn: *const f32,
    light_tbn: *const f32,
    out_response: *mut ReachinFilamentResponse,
) -> i32 {
    ffi_guard(|| {
        if input.is_null() || view_tbn.is_null() || light_tbn.is_null() || out_response.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "one or more reachin_sample_filament arguments are null",
            );
        }
        let inp = unsafe { *input };
        if inp.has_axis > 1 {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                format!("has_axis must be 0 or 1, got {}", inp.has_axis),
            );
        }
        let v = unsafe { slice::from_raw_parts(view_tbn, 3) };
        let l = unsafe { slice::from_raw_parts(light_tbn, 3) };
        let filament = Filament {
            coverage: inp.coverage,
            beer_normal: inp.beer_normal,
            ior: inp.ior,
            roughness: inp.roughness,
            spread: inp.spread,
            axis_rad: (inp.has_axis == 1).then_some(inp.axis_rad),
        };
        match filament.sample([v[0], v[1], v[2]], [l[0], l[1], l[2]]) {
            Ok(resp) => {
                unsafe {
                    *out_response = ReachinFilamentResponse {
                        hole: resp.view.hole,
                        yarn: resp.view.yarn,
                        reflected: resp.view.reflected,
                        residual: resp.view.residual,
                        directional: resp.directional.unwrap_or(0.0),
                        has_directional: u32::from(resp.directional.is_some()),
                    };
                }
                REACHIN_STATUS_OK
            }
            Err(msg) => fail(REACHIN_STATUS_INVALID_ARGUMENT, msg),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::SCHEMA_VERSION;
    use reachin_geometry::GarmentVertex;
    use std::mem::offset_of;

    #[test]
    fn static_version_strings_match_crates() {
        assert_eq!(CORE_VERSION_CS.to_str().unwrap(), env!("CARGO_PKG_VERSION"));
        assert_eq!(SCHEMA_VERSION_CS.to_str().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn vertex_layout_matches_garment_vertex() {
        assert_eq!(size_of::<ReachinVertex>(), 80);
        assert_eq!(size_of::<ReachinVertex>(), size_of::<GarmentVertex>());
        assert_eq!(
            offset_of!(ReachinVertex, position),
            offset_of!(GarmentVertex, position)
        );
        assert_eq!(
            offset_of!(ReachinVertex, normal),
            offset_of!(GarmentVertex, normal)
        );
        assert_eq!(
            offset_of!(ReachinVertex, tangent),
            offset_of!(GarmentVertex, tangent)
        );
        assert_eq!(
            offset_of!(ReachinVertex, uv),
            offset_of!(GarmentVertex, uv)
        );
        assert_eq!(
            offset_of!(ReachinVertex, stretch),
            offset_of!(GarmentVertex, stretch)
        );
        assert_eq!(
            offset_of!(ReachinVertex, s_param),
            offset_of!(GarmentVertex, s_param)
        );
        assert_eq!(
            offset_of!(ReachinVertex, joints),
            offset_of!(GarmentVertex, joints)
        );
        assert_eq!(
            offset_of!(ReachinVertex, weights),
            offset_of!(GarmentVertex, weights)
        );
    }

    #[test]
    fn classifies_known_validation_errors_but_not_failed_fit() {
        assert_eq!(
            classify_generation_error("triangle index 3 out of bounds for vertex count 3"),
            REACHIN_STATUS_INVALID_BODY,
        );
        assert_eq!(
            classify_generation_error("Unsupported schema_version"),
            REACHIN_STATUS_INVALID_RECIPE,
        );
        assert_eq!(
            classify_generation_error("No garment triangles at this cut range on the selected body"),
            REACHIN_STATUS_GENERATION_FAILED,
        );
    }

    #[test]
    fn ffi_guard_catches_panic_and_clears_on_retry() {
        let status = ffi_guard(|| panic!("simulated panic"));
        assert_eq!(status, REACHIN_STATUS_INTERNAL_PANIC);
        let msg = unsafe { CStr::from_ptr(reachin_last_error_message()) }
            .to_str()
            .unwrap();
        assert!(msg.contains("simulated panic"), "{msg}");

        let ok = ffi_guard(|| REACHIN_STATUS_OK);
        assert_eq!(ok, REACHIN_STATUS_OK);
        assert_eq!(reachin_last_error_len(), 0);
    }
}
