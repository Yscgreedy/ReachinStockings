use std::{
    ffi::{CString, c_char},
    ptr, slice, str,
};

use reachin_core::{Recipe, leg_override::LegSide};
use reachin_export::native_attachment::{
    AttachmentError, NativeAttachmentProbe, compile_native_attachment,
};

use super::{
    REACHIN_STATUS_GENERATION_FAILED, REACHIN_STATUS_INVALID_ARGUMENT, REACHIN_STATUS_INVALID_BODY,
    REACHIN_STATUS_INVALID_RECIPE, REACHIN_STATUS_NOT_AVAILABLE, REACHIN_STATUS_OK,
    ReachinStaticAssets, build_handle, fail, ffi_guard,
};

const MAX_RECIPE_BYTES: usize = 64 * 1024;
const MAX_PROBE_BYTES: usize = 16 * 1024 * 1024;
const MAX_RECEIPT_BYTES: usize = 24 * 1024 * 1024;

/// Generate one native-attachment LOD0 and an immutable owned transfer receipt.
///
/// # Safety
/// The input pointers must refer to readable byte arrays of the given lengths.
/// The result pointer must be valid, writable, disjoint and point to a null slot.
/// The returned handle has the ordinary static asset lifetime and free operation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_generate_native_attachment_v1(
    recipe_utf8: *const u8,
    recipe_len: usize,
    probe_utf8: *const u8,
    probe_len: usize,
    side: u32,
    out_assets: *mut *mut ReachinStaticAssets,
) -> i32 {
    ffi_guard(|| {
        if out_assets.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "null attachment output");
        }
        unsafe { out_assets.write(ptr::null_mut()) };
        if recipe_utf8.is_null()
            || !(1..=MAX_RECIPE_BYTES).contains(&recipe_len)
            || probe_utf8.is_null()
            || !(1..=MAX_PROBE_BYTES).contains(&probe_len)
        {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "invalid attachment input buffers",
            );
        }
        let side = match side {
            0 => LegSide::Left,
            1 => LegSide::Right,
            _ => {
                return fail(
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    "expected explicit left or right side",
                );
            }
        };
        let recipe_bytes = unsafe { slice::from_raw_parts(recipe_utf8, recipe_len) };
        let recipe = match str::from_utf8(recipe_bytes)
            .map_err(|e| e.to_string())
            .and_then(|s| Recipe::from_json(s).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => return fail(REACHIN_STATUS_INVALID_RECIPE, e),
        };
        let probe_bytes = unsafe { slice::from_raw_parts(probe_utf8, probe_len) };
        let probe: NativeAttachmentProbe = match serde_json::from_slice(probe_bytes) {
            Ok(v) => v,
            Err(e) => return fail(REACHIN_STATUS_INVALID_BODY, e.to_string()),
        };
        let (assets, receipt) = match compile_native_attachment(&recipe, side, &probe) {
            Ok(v) => v,
            Err(AttachmentError::InvalidBody(e)) => return fail(REACHIN_STATUS_INVALID_BODY, e),
            Err(AttachmentError::InvalidRecipe(e)) => {
                return fail(REACHIN_STATUS_INVALID_RECIPE, e);
            }
            Err(AttachmentError::Generation(e)) => {
                return fail(REACHIN_STATUS_GENERATION_FAILED, e);
            }
        };
        let json = serde_json::to_vec(&receipt)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                if bytes.len() > MAX_RECEIPT_BYTES {
                    return Err("native attachment receipt exceeds byte limit".into());
                }
                CString::new(bytes).map_err(|e| e.to_string())
            });
        let json = match json {
            Ok(v) => v,
            Err(e) => return fail(REACHIN_STATUS_GENERATION_FAILED, e),
        };
        match build_handle(&recipe, assets) {
            Ok(mut assets) => {
                assets.native_attachment_json = Some(json);
                unsafe { out_assets.write(Box::into_raw(Box::new(assets))) };
                REACHIN_STATUS_OK
            }
            Err(e) => fail(REACHIN_STATUS_GENERATION_FAILED, e),
        }
    })
}

/// Borrow the render-split LOD0 rig receipt, or return NOT_AVAILABLE.
///
/// # Safety
/// A nonnull asset must be a valid live asset handle; output slots must be valid
/// and disjoint. The string is owned by that handle and may not outlive it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_assets_get_native_attachment_json_v1(
    assets: *const ReachinStaticAssets,
    out_utf8: *mut *const c_char,
    out_len: *mut usize,
) -> i32 {
    ffi_guard(|| {
        if assets.is_null() || out_utf8.is_null() || out_len.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "invalid attachment receipt output",
            );
        }
        unsafe {
            out_utf8.write(ptr::null());
            out_len.write(0);
        }
        let Some(json) = (unsafe { &*assets }).native_attachment_json.as_ref() else {
            return REACHIN_STATUS_NOT_AVAILABLE;
        };
        unsafe {
            out_utf8.write(json.as_ptr());
            out_len.write(json.as_bytes().len());
        }
        REACHIN_STATUS_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_attachment_calls_leave_output_unset() {
        let empty_json = b"{}";
        let mut out = ptr::null_mut();
        let bad_side = unsafe {
            reachin_generate_native_attachment_v1(
                empty_json.as_ptr(),
                empty_json.len(),
                empty_json.as_ptr(),
                empty_json.len(),
                2,
                &mut out,
            )
        };
        assert_eq!(bad_side, REACHIN_STATUS_INVALID_ARGUMENT);
        assert!(out.is_null());
        let bad_length = unsafe {
            reachin_generate_native_attachment_v1(
                empty_json.as_ptr(),
                empty_json.len(),
                empty_json.as_ptr(),
                MAX_PROBE_BYTES + 1,
                0,
                &mut out,
            )
        };
        assert_eq!(bad_length, REACHIN_STATUS_INVALID_ARGUMENT);
        assert!(out.is_null());
        let bad_recipe = unsafe {
            reachin_generate_native_attachment_v1(
                b"{".as_ptr(),
                1,
                empty_json.as_ptr(),
                empty_json.len(),
                0,
                &mut out,
            )
        };
        assert_eq!(bad_recipe, REACHIN_STATUS_INVALID_RECIPE);
        assert!(out.is_null());
    }
}
