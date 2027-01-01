// Optional Multi-Item Contract v1 symbols (#221).
// Strictly additive: all ABI 1.0 structs, constants, and functions are unchanged.

use std::collections::BTreeMap;
use std::ffi::{CString, c_char};
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use reachin_export::StaticBody;
use reachin_export::multi_item::{
    ALL_MULTI_ITEM_CAPABILITIES, MultiItemBundle, MultiItemError, MultiItemErrorKind,
    parse_strict_edit_json, parse_strict_request_json,
};

use super::{
    LIVE_MULTI_ITEM_HANDLES, REACHIN_BODY_BUNDLED, REACHIN_BODY_MESH,
    REACHIN_STATUS_GENERATION_FAILED, REACHIN_STATUS_INCOMPATIBLE_VERSION,
    REACHIN_STATUS_INVALID_ARGUMENT, REACHIN_STATUS_INVALID_BODY, REACHIN_STATUS_INVALID_RECIPE,
    REACHIN_STATUS_NOT_AVAILABLE, REACHIN_STATUS_OK, REACHIN_STATUS_OUT_OF_RANGE,
    ReachinStaticAssets, build_handle_from_ref, classify_generation_error, fail, ffi_guard,
    sanitize_c_string,
};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReachinBilateralBodyVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[repr(C)]
pub struct ReachinBilateralBodyView {
    pub vertices: *const ReachinBilateralBodyVertex,
    pub vertex_count: usize,
    pub indices: *const u32,
    pub index_count: usize,
}

struct BilateralBody {
    vertices: Vec<ReachinBilateralBodyVertex>,
    indices: Vec<u32>,
}

impl BilateralBody {
    fn from_bundle(bundle: &MultiItemBundle) -> Option<Self> {
        use reachin_core::BuiltinMannequin;
        use reachin_export::multi_item::{ItemSide, MultiItemLayeringMode};

        if bundle.items.len() != 2
            || bundle.request.layering_mode != MultiItemLayeringMode::DisjointOrSingle
        {
            return None;
        }
        let backing = |side| {
            bundle.items.values().find(|item| {
                item.spec.side == side
                    && item.spec.visible
                    && item.spec.recipe.pose.mannequin == BuiltinMannequin::Cc0FemaleStandard
                    && item.spec.recipe.uses_bundled_cc0()
            })
        };
        let left = &backing(ItemSide::Left)?.assets.assets.body_preview;
        let right = &backing(ItemSide::Right)?.assets.assets.body_preview;
        if left.vertices.is_empty()
            || left.indices.is_empty()
            || left.indices != right.indices
            || left.vertices.len() != right.vertices.len()
            || left
                .vertices
                .iter()
                .zip(&right.vertices)
                .any(|(a, b)| a.position != b.position || a.normal != b.normal)
        {
            return None;
        }
        Some(Self {
            vertices: left
                .vertices
                .iter()
                .map(|v| ReachinBilateralBodyVertex {
                    position: v.position,
                    normal: v.normal,
                })
                .collect(),
            indices: left.indices.clone(),
        })
    }

    fn view(&self) -> ReachinBilateralBodyView {
        ReachinBilateralBodyView {
            vertices: self.vertices.as_ptr(),
            vertex_count: self.vertices.len(),
            indices: self.indices.as_ptr(),
            index_count: self.indices.len(),
        }
    }
}

/// Opaque handle owning a versioned multi-item bundle and independent per-item
/// `ReachinStaticAssets` views.
pub struct ReachinMultiItemBundle {
    bundle: MultiItemBundle,
    bilateral_body: Option<BilateralBody>,
    manifest_json: CString,
    ordered_ids: Vec<CString>,
    /// Keyed by item_id; keyed Arc pointer mirrors `bundle.items[id].assets`.
    item_views: BTreeMap<String, (usize, Arc<ReachinStaticAssets>)>,
}

impl Drop for ReachinMultiItemBundle {
    fn drop(&mut self) {
        LIVE_MULTI_ITEM_HANDLES.fetch_sub(1, Ordering::AcqRel);
    }
}

fn classify_multi_item_error(err: &MultiItemError) -> i32 {
    match err.kind {
        MultiItemErrorKind::UnsupportedVersion => REACHIN_STATUS_INCOMPATIBLE_VERSION,
        MultiItemErrorKind::InvalidBodyBinding => REACHIN_STATUS_INVALID_BODY,
        MultiItemErrorKind::InvalidItemId
        | MultiItemErrorKind::InvalidLayerOrder
        | MultiItemErrorKind::InvalidTransform
        | MultiItemErrorKind::InvalidSide
        | MultiItemErrorKind::SharedCrotchAmbiguity
        | MultiItemErrorKind::LayeredCollisionUnsolved
        | MultiItemErrorKind::MissingRequiredTexture
        | MultiItemErrorKind::InvalidRequest => REACHIN_STATUS_INVALID_RECIPE,
        MultiItemErrorKind::GenerationFailed => classify_generation_error(&err.message),
    }
}

fn wrap_multi_item_bundle(
    bundle: MultiItemBundle,
    previous: Option<&BTreeMap<String, (usize, Arc<ReachinStaticAssets>)>>,
) -> Result<ReachinMultiItemBundle, String> {
    let manifest_str = bundle.manifest_json_pretty().map_err(|e| e.to_string())?;
    let manifest_json = sanitize_c_string(manifest_str);
    let ordered_ids = bundle
        .manifest
        .inner_to_outer
        .iter()
        .map(|id| sanitize_c_string(id.clone()))
        .collect();
    let mut item_views = BTreeMap::new();
    for (id, owned) in &bundle.items {
        let key_ptr = Arc::as_ptr(&owned.assets) as usize;
        if let Some(prev_map) = previous
            && let Some((prev_ptr, prev_arc)) = prev_map.get(id)
            && *prev_ptr == key_ptr
        {
            item_views.insert(id.clone(), (*prev_ptr, Arc::clone(prev_arc)));
            continue;
        }
        let view = build_handle_from_ref(&owned.spec.recipe, &owned.assets)?;
        item_views.insert(id.clone(), (key_ptr, Arc::new(view)));
    }
    let bilateral_body = BilateralBody::from_bundle(&bundle);
    LIVE_MULTI_ITEM_HANDLES.fetch_add(1, Ordering::AcqRel);
    Ok(ReachinMultiItemBundle {
        bundle,
        bilateral_body,
        manifest_json,
        ordered_ids,
        item_views,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_multi_item_capabilities_v1() -> u32 {
    ALL_MULTI_ITEM_CAPABILITIES
}

#[unsafe(no_mangle)]
pub extern "C" fn reachin_live_multi_item_handle_count() -> usize {
    LIVE_MULTI_ITEM_HANDLES.load(Ordering::Acquire)
}

type ParsedBodyInputs = (Vec<[f32; 3]>, Vec<u32>, bool);

unsafe fn parse_body_inputs(
    body_kind: u32,
    body_positions: *const f32,
    body_position_floats: usize,
    body_indices: *const u32,
    body_index_count: usize,
) -> Result<ParsedBodyInputs, (i32, String)> {
    match body_kind {
        REACHIN_BODY_BUNDLED => {
            if !body_positions.is_null()
                || body_position_floats != 0
                || !body_indices.is_null()
                || body_index_count != 0
            {
                return Err((
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    "bundled body request must leave explicit mesh buffers null and zero-length"
                        .into(),
                ));
            }
            Ok((Vec::new(), Vec::new(), false))
        }
        REACHIN_BODY_MESH => {
            if body_positions.is_null() && body_position_floats != 0 {
                return Err((
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    "body_positions is null with non-zero body_position_floats".into(),
                ));
            }
            if body_indices.is_null() && body_index_count != 0 {
                return Err((
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    "body_indices is null with non-zero body_index_count".into(),
                ));
            }
            if body_position_floats == 0 || body_index_count == 0 {
                return Err((
                    REACHIN_STATUS_INVALID_BODY,
                    "explicit body mesh has no vertices or no indices".into(),
                ));
            }
            if !body_position_floats.is_multiple_of(3) || !body_index_count.is_multiple_of(3) {
                return Err((
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    "body_position_floats and body_index_count must be multiples of 3".into(),
                ));
            }
            if body_position_floats > (isize::MAX as usize) / size_of::<f32>()
                || body_index_count > (isize::MAX as usize) / size_of::<u32>()
            {
                return Err((
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    "explicit body buffer length exceeds maximum addressable slice size".into(),
                ));
            }
            let pos = unsafe { slice::from_raw_parts(body_positions, body_position_floats) };
            let idx = unsafe { slice::from_raw_parts(body_indices, body_index_count) };
            Ok((
                pos.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2]]).collect(),
                idx.to_vec(),
                true,
            ))
        }
        other => Err((
            REACHIN_STATUS_INVALID_ARGUMENT,
            format!("unsupported body_kind {other}"),
        )),
    }
}

/// # Safety
/// All pointers must be valid for the requested lengths. `out_bundle` must be a
/// writable non-null slot initialized to null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_generate_multi_item_v1(
    request_json: *const u8,
    request_json_len: usize,
    body_kind: u32,
    body_positions: *const f32,
    body_position_floats: usize,
    body_indices: *const u32,
    body_index_count: usize,
    out_bundle: *mut *mut ReachinMultiItemBundle,
) -> i32 {
    ffi_guard(|| {
        if out_bundle.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "out_bundle is null");
        }
        unsafe { out_bundle.write(ptr::null_mut()) };
        if request_json.is_null() || request_json_len == 0 {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "request_json is null or empty",
            );
        }
        if request_json_len > isize::MAX as usize {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "request_json_len exceeds maximum addressable slice size",
            );
        }
        let bytes = unsafe { slice::from_raw_parts(request_json, request_json_len) };
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => return fail(REACHIN_STATUS_INVALID_RECIPE, format!("invalid UTF-8: {e}")),
        };
        let req = match parse_strict_request_json(text) {
            Ok(r) => r,
            Err(e) => return fail(classify_multi_item_error(&e), e.to_string()),
        };
        let (positions, indices, is_mesh) = match unsafe {
            parse_body_inputs(
                body_kind,
                body_positions,
                body_position_floats,
                body_indices,
                body_index_count,
            )
        } {
            Ok(v) => v,
            Err((code, msg)) => return fail(code, msg),
        };
        let body = if is_mesh {
            StaticBody::Mesh {
                positions: &positions,
                indices: &indices,
            }
        } else {
            StaticBody::Bundled
        };
        let bundle = match MultiItemBundle::generate(req, body) {
            Ok(b) => b,
            Err(e) => return fail(classify_multi_item_error(&e), e.to_string()),
        };
        match wrap_multi_item_bundle(bundle, None) {
            Ok(wrapped) => {
                unsafe { out_bundle.write(Box::into_raw(Box::new(wrapped))) };
                REACHIN_STATUS_OK
            }
            Err(e) => fail(REACHIN_STATUS_GENERATION_FAILED, e),
        }
    })
}

/// # Safety
/// `bundle` must be a valid live handle. `out_next_bundle` must be a writable
/// non-null slot initialized to null. On failure, `bundle` remains untouched.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_multi_item_apply_edit_v1(
    bundle: *const ReachinMultiItemBundle,
    edit_json: *const u8,
    edit_json_len: usize,
    body_kind: u32,
    body_positions: *const f32,
    body_position_floats: usize,
    body_indices: *const u32,
    body_index_count: usize,
    out_next_bundle: *mut *mut ReachinMultiItemBundle,
) -> i32 {
    ffi_guard(|| {
        if out_next_bundle.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "out_next_bundle is null");
        }
        unsafe { out_next_bundle.write(ptr::null_mut()) };
        if bundle.is_null() || edit_json.is_null() || edit_json_len == 0 {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "bundle or edit_json is null or empty",
            );
        }
        if edit_json_len > isize::MAX as usize {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "edit_json_len exceeds maximum addressable slice size",
            );
        }
        let bytes = unsafe { slice::from_raw_parts(edit_json, edit_json_len) };
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => return fail(REACHIN_STATUS_INVALID_RECIPE, format!("invalid UTF-8: {e}")),
        };
        let edit = match parse_strict_edit_json(text) {
            Ok(e) => e,
            Err(e) => return fail(classify_multi_item_error(&e), e.to_string()),
        };
        let (positions, indices, is_mesh) = match unsafe {
            parse_body_inputs(
                body_kind,
                body_positions,
                body_position_floats,
                body_indices,
                body_index_count,
            )
        } {
            Ok(v) => v,
            Err((code, msg)) => return fail(code, msg),
        };
        let body = if is_mesh {
            StaticBody::Mesh {
                positions: &positions,
                indices: &indices,
            }
        } else {
            StaticBody::Bundled
        };
        let current = unsafe { &*bundle };
        let next = match current.bundle.apply_edit(&edit, body) {
            Ok(b) => b,
            Err(e) => return fail(classify_multi_item_error(&e), e.to_string()),
        };
        match wrap_multi_item_bundle(next, Some(&current.item_views)) {
            Ok(wrapped) => {
                unsafe { out_next_bundle.write(Box::into_raw(Box::new(wrapped))) };
                REACHIN_STATUS_OK
            }
            Err(e) => fail(REACHIN_STATUS_GENERATION_FAILED, e),
        }
    })
}

/// # Safety
/// `bundle` must be null or a live handle returned by
/// `reachin_generate_multi_item_v1` / `reachin_multi_item_apply_edit_v1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_multi_item_bundle_free(bundle: *mut ReachinMultiItemBundle) {
    if !bundle.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            drop(unsafe { Box::from_raw(bundle) });
        }));
    }
}

/// # Safety
/// All pointers must be valid. Returned UTF-8 stays valid until bundle release.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_multi_item_get_manifest_json_v1(
    bundle: *const ReachinMultiItemBundle,
    out_utf8: *mut *const c_char,
    out_len: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if bundle.is_null() || out_utf8.is_null() || out_len.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "bundle, out_utf8 or out_len is null",
            );
        }
        let h = unsafe { &*bundle };
        unsafe {
            *out_utf8 = h.manifest_json.as_ptr();
            *out_len = h.manifest_json.as_bytes().len();
        }
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// All pointers must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_multi_item_get_item_count_v1(
    bundle: *const ReachinMultiItemBundle,
    out_count: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if bundle.is_null() || out_count.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "bundle or out_count is null",
            );
        }
        let h = unsafe { &*bundle };
        unsafe { *out_count = h.ordered_ids.len() };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// All pointers must be valid. Returned UTF-8 stays valid until bundle release.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_multi_item_get_item_id_v1(
    bundle: *const ReachinMultiItemBundle,
    index: usize,
    out_utf8: *mut *const c_char,
    out_len: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if bundle.is_null() || out_utf8.is_null() || out_len.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "bundle, out_utf8 or out_len is null",
            );
        }
        let h = unsafe { &*bundle };
        let Some(id) = h.ordered_ids.get(index) else {
            return fail(
                REACHIN_STATUS_OUT_OF_RANGE,
                format!("item index {index} out of range"),
            );
        };
        unsafe {
            *out_utf8 = id.as_ptr();
            *out_len = id.as_bytes().len();
        }
        REACHIN_STATUS_OK
    })
}

/// Borrow the common canonical neutral Standard mannequin from a bundle of
/// two visible independent items, one per leg. Other compositions have no view.
///
/// # Safety
/// `bundle` must be live and `out_view` writable. The immutable buffers
/// remain valid until bundle release; never free them separately.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_multi_item_borrow_bilateral_body_v1(
    bundle: *const ReachinMultiItemBundle,
    out_view: *mut ReachinBilateralBodyView,
) -> i32 {
    ffi_guard(|| {
        if out_view.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "out_view is null");
        }
        unsafe {
            out_view.write(ReachinBilateralBodyView {
                vertices: ptr::null(),
                vertex_count: 0,
                indices: ptr::null(),
                index_count: 0,
            });
        }
        if bundle.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "bundle is null");
        }
        let Some(body) = (unsafe { &*bundle }).bilateral_body.as_ref() else {
            return fail(
                REACHIN_STATUS_NOT_AVAILABLE,
                "no common independent bilateral Standard body",
            );
        };
        unsafe { out_view.write(body.view()) };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// All pointers must be valid. Returned `*const ReachinStaticAssets` is
/// borrowed from `bundle` and must NOT be passed to `reachin_static_assets_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_multi_item_borrow_item_assets_v1(
    bundle: *const ReachinMultiItemBundle,
    item_id_utf8: *const u8,
    item_id_len: usize,
    out_assets: *mut *const ReachinStaticAssets,
) -> i32 {
    ffi_guard(|| {
        if out_assets.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "out_assets is null");
        }
        unsafe { *out_assets = ptr::null() };
        if bundle.is_null() || item_id_utf8.is_null() || item_id_len == 0 {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "bundle or item_id is null or empty",
            );
        }
        if item_id_len > isize::MAX as usize {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "item_id_len exceeds maximum addressable slice size",
            );
        }
        let bytes = unsafe { slice::from_raw_parts(item_id_utf8, item_id_len) };
        let Ok(id) = std::str::from_utf8(bytes) else {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "item_id is not UTF-8");
        };
        let h = unsafe { &*bundle };
        let Some((_, view)) = h.item_views.get(id) else {
            return fail(
                REACHIN_STATUS_NOT_AVAILABLE,
                format!("unknown item_id {id:?}"),
            );
        };
        unsafe { *out_assets = Arc::as_ptr(view) };
        REACHIN_STATUS_OK
    })
}
