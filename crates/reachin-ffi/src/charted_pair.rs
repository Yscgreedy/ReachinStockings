//! Optional exact retained charted-pair verification ABI. All paths remain
//! caller-owned; no disk or host graph is read/written by this entrypoint.
use std::{ptr, slice};

use reachin_export::charted_pair::{
    MAX_VERIFIED_PAIR_GLB_BYTES, MAX_VERIFIED_PAIR_RECEIPT_BYTES, MAX_VERIFIED_PAIR_RECIPE_BYTES,
    VerifiedChartedPair, verify_charted_pair,
};

use super::{
    REACHIN_COLORSPACE_LINEAR, REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A,
    REACHIN_STATUS_GENERATION_FAILED, REACHIN_STATUS_INVALID_ARGUMENT, REACHIN_STATUS_OK,
    REACHIN_TEXTURE_BASE_COLOR, REACHIN_TEXTURE_MICRO_DETAIL_NORMAL, REACHIN_TEXTURE_NORMAL,
    REACHIN_TEXTURE_OPTICS_V1, REACHIN_TEXTURE_ORM, ReachinImageView, fail, ffi_guard,
};

/// # Safety
/// Input pointers refer to readable arrays of their lengths, and the output
/// is a valid disjoint writable handle slot. On failure the slot is null.
/// On success the result must be freed once with reachin_charted_pair_free_v1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_verify_charted_pair_v1(
    recipe: *const u8,
    recipe_len: usize,
    receipt: *const u8,
    receipt_len: usize,
    glb: *const u8,
    glb_len: usize,
    out_pair: *mut *mut VerifiedChartedPair,
) -> i32 {
    ffi_guard(|| {
        if out_pair.is_null() {
            return fail(REACHIN_STATUS_INVALID_ARGUMENT, "null charted pair output");
        }
        unsafe { out_pair.write(ptr::null_mut()) };
        if recipe.is_null()
            || receipt.is_null()
            || glb.is_null()
            || !(1..=MAX_VERIFIED_PAIR_RECIPE_BYTES).contains(&recipe_len)
            || !(1..=MAX_VERIFIED_PAIR_RECEIPT_BYTES).contains(&receipt_len)
            || !(1..=MAX_VERIFIED_PAIR_GLB_BYTES).contains(&glb_len)
        {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "invalid bounded charted pair buffers",
            );
        }
        let pair = verify_charted_pair(
            unsafe { slice::from_raw_parts(recipe, recipe_len) },
            unsafe { slice::from_raw_parts(receipt, receipt_len) },
            unsafe { slice::from_raw_parts(glb, glb_len) },
        );
        match pair {
            Ok(pair) => {
                unsafe { out_pair.write(Box::into_raw(Box::new(pair))) };
                REACHIN_STATUS_OK
            }
            Err(e) => fail(REACHIN_STATUS_GENERATION_FAILED, e),
        }
    })
}

/// # Safety
/// Pair is a valid live verification handle. Output is valid/writable. A
/// returned byte view may be read only before freeing the owner.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_charted_pair_get_texture_v1(
    pair: *const VerifiedChartedPair,
    domain: u32,
    kind: u32,
    out_view: *mut ReachinImageView,
) -> i32 {
    ffi_guard(|| {
        if pair.is_null() || out_view.is_null() {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "null charted pair texture argument",
            );
        }
        let Some(chart) = (unsafe { &*pair }).domains.get(domain as usize) else {
            return fail(
                REACHIN_STATUS_INVALID_ARGUMENT,
                "invalid charted pair domain",
            );
        };
        let image = match kind {
            REACHIN_TEXTURE_BASE_COLOR => &chart.base_color,
            REACHIN_TEXTURE_NORMAL => &chart.normal,
            REACHIN_TEXTURE_ORM => &chart.orm,
            REACHIN_TEXTURE_MICRO_DETAIL_NORMAL => &chart.micro_normal,
            REACHIN_TEXTURE_OPTICS_V1 => &chart.optics,
            _ => {
                return fail(
                    REACHIN_STATUS_INVALID_ARGUMENT,
                    "unsupported charted pair texture",
                );
            }
        };
        unsafe {
            out_view.write(ReachinImageView {
                width: image.width,
                height: image.height,
                channels: image.channels,
                color_space: if kind == REACHIN_TEXTURE_BASE_COLOR {
                    REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A
                } else {
                    REACHIN_COLORSPACE_LINEAR
                },
                data: image.pixels.as_ptr(),
                byte_len: image.pixels.len(),
            })
        };
        REACHIN_STATUS_OK
    })
}

/// # Safety
/// Handle is null or an owned result of reachin_verify_charted_pair_v1.
/// It must not be used or freed again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reachin_charted_pair_free_v1(pair: *mut VerifiedChartedPair) {
    if !pair.is_null() {
        unsafe { drop(Box::from_raw(pair)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charted_pair_bad_input_clears_handle_and_null_reads_fail() {
        let mut out = ptr::dangling_mut::<VerifiedChartedPair>();
        let status = unsafe {
            reachin_verify_charted_pair_v1(ptr::null(), 0, ptr::null(), 0, ptr::null(), 0, &mut out)
        };
        assert_eq!(status, REACHIN_STATUS_INVALID_ARGUMENT);
        assert!(out.is_null());
        assert_eq!(
            unsafe {
                reachin_charted_pair_get_texture_v1(
                    ptr::null(),
                    0,
                    REACHIN_TEXTURE_OPTICS_V1,
                    ptr::null_mut(),
                )
            },
            REACHIN_STATUS_INVALID_ARGUMENT
        );
        unsafe { reachin_charted_pair_free_v1(ptr::null_mut()) };
    }
}
