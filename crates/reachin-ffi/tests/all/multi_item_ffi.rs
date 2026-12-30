//! Integration tests for additive multi-item C ABI v1 symbols (#221).

use std::ffi::CStr;
use std::ptr;

use reachin_core::{CutType, Recipe};
use reachin_ffi::*;
use serde_json::{Value, json};

const BLACK_RECIPE: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const EXPECTED_JSON: &str = include_str!("../../../../validation/asset-v1/expected.json");

fn thigh_high(color: [f32; 3]) -> Value {
    let mut r = Recipe::from_json(BLACK_RECIPE).unwrap();
    r.silhouette.cut_type = CutType::OverKnee;
    r.silhouette.s_end = 0.62;
    r.export.fit_basis = reachin_core::ExportFitBasis::TargetNeutral;
    r.textile.base_color = color;
    r.textile.top_color = Some(color);
    serde_json::to_value(&r).unwrap()
}

fn identity_transform() -> Value {
    json!({
        "source_units": "m",
        "source_up": "y_up",
        "source_handedness": "right_handed",
        "canonical_from_source": [1.0,0.0,0.0,0.0, 0.0,1.0,0.0,0.0, 0.0,0.0,1.0,0.0, 0.0,0.0,0.0,1.0],
        "host_units": "m",
        "host_up": "y_up",
        "host_handedness": "right_handed",
        "host_from_canonical": [1.0,0.0,0.0,0.0, 0.0,1.0,0.0,0.0, 0.0,0.0,1.0,0.0, 0.0,0.0,0.0,1.0]
    })
}

fn last_error() -> String {
    unsafe { CStr::from_ptr(reachin_last_error_message()) }
        .to_string_lossy()
        .into_owned()
}

#[test]
fn multi_item_ffi_lifecycle_parity_and_transactional_edit() {
    let _guard = crate::lock_ffi_handles();
    let base_single = reachin_live_handle_count();
    let base_multi = reachin_live_multi_item_handle_count();
    let caps = reachin_multi_item_capabilities_v1();
    assert_ne!(caps, 0);

    // 1. Bilateral #60 fixture through multi-item ABI.
    let expected: Value = serde_json::from_str(EXPECTED_JSON).unwrap();
    let req60 = json!({
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [{
            "item_id": "asset60",
            "design_id": "sheer_20d_black",
            "side": "both",
            "visible": true,
            "recipe": serde_json::from_str::<Value>(BLACK_RECIPE).unwrap(),
            "required_textures": ["base_color", "normal", "orm"]
        }],
        "inner_to_outer": ["asset60"]
    });
    let req60_bytes = serde_json::to_vec(&req60).unwrap();
    let mut bundle60: *mut ReachinMultiItemBundle = ptr::null_mut();
    assert_eq!(
        unsafe {
            reachin_generate_multi_item_v1(
                req60_bytes.as_ptr(),
                req60_bytes.len(),
                REACHIN_BODY_BUNDLED,
                ptr::null(),
                0,
                ptr::null(),
                0,
                &mut bundle60,
            )
        },
        REACHIN_STATUS_OK,
        "{}",
        last_error()
    );
    // Standalone single-item counter must NOT be polluted by bundle-owned views.
    assert_eq!(reachin_live_handle_count(), base_single);
    assert_eq!(reachin_live_multi_item_handle_count(), base_multi + 1);

    let mut body = std::mem::MaybeUninit::<ReachinBilateralBodyView>::uninit();
    assert_eq!(
        unsafe { reachin_multi_item_borrow_bilateral_body_v1(bundle60, body.as_mut_ptr()) },
        REACHIN_STATUS_NOT_AVAILABLE
    );
    let missing = unsafe { body.assume_init_ref() };
    assert!(missing.vertices.is_null() && missing.indices.is_null());
    assert_eq!((missing.vertex_count, missing.index_count), (0, 0));

    let mut borrowed: *const ReachinStaticAssets = ptr::null();
    assert_eq!(
        unsafe {
            reachin_multi_item_borrow_item_assets_v1(
                bundle60,
                b"asset60".as_ptr(),
                b"asset60".len(),
                &mut borrowed,
            )
        },
        REACHIN_STATUS_OK
    );
    let mut info = std::mem::MaybeUninit::<ReachinAssetsInfo>::zeroed();
    assert_eq!(unsafe { reachin_assets_get_info(borrowed, info.as_mut_ptr()) }, REACHIN_STATUS_OK);
    let mut lod0 = std::mem::MaybeUninit::<ReachinLodMeshView>::zeroed();
    assert_eq!(unsafe { reachin_assets_get_lod_mesh(borrowed, 0, lod0.as_mut_ptr()) }, REACHIN_STATUS_OK);
    let lod0 = unsafe { lod0.assume_init() };
    assert_eq!(lod0.vertex_count, expected["vertex_count"].as_u64().unwrap() as usize);
    assert_eq!(lod0.triangle_count, expected["triangles"].as_u64().unwrap() as usize);

    unsafe { reachin_multi_item_bundle_free(bundle60) };
    assert_eq!(reachin_live_multi_item_handle_count(), base_multi);

    // 2. Left-black / right-white + reorder + failed edit leaves original intact.
    let req_lr = json!({
        "contract_version": 1,
        "space_transform": identity_transform(),
        "items": [
            { "item_id": "left_black", "design_id": "shared_design", "side": "left", "visible": true, "recipe": thigh_high([0.04, 0.04, 0.045]) },
            { "item_id": "right_white", "design_id": "shared_design", "side": "right", "visible": true, "recipe": thigh_high([0.92, 0.92, 0.94]) }
        ],
        "inner_to_outer": ["left_black", "right_white"]
    });
    let req_lr_bytes = serde_json::to_vec(&req_lr).unwrap();
    let mut b_lr: *mut ReachinMultiItemBundle = ptr::null_mut();
    assert_eq!(
        unsafe {
            reachin_generate_multi_item_v1(
                req_lr_bytes.as_ptr(),
                req_lr_bytes.len(),
                REACHIN_BODY_BUNDLED,
                ptr::null(),
                0,
                ptr::null(),
                0,
                &mut b_lr,
            )
        },
        REACHIN_STATUS_OK,
        "{}",
        last_error()
    );

    assert_eq!(
        unsafe { reachin_multi_item_borrow_bilateral_body_v1(b_lr, body.as_mut_ptr()) },
        REACHIN_STATUS_OK
    );
    let shared = unsafe { body.assume_init_ref() };
    assert_eq!((shared.vertex_count, shared.index_count), (3900, 7796 * 3));
    let vertices = unsafe { std::slice::from_raw_parts(shared.vertices, shared.vertex_count) };
    let indices = unsafe { std::slice::from_raw_parts(shared.indices, shared.index_count) };
    assert_eq!(vertices[0].position, [-0.121_14, 1.081_6, 0.055_85]);
    assert!(vertices.iter().flat_map(|v| v.normal).all(f32::is_finite));
    assert!(indices.iter().all(|&i| (i as usize) < vertices.len()));
    assert_eq!(
        unsafe { reachin_multi_item_borrow_bilateral_body_v1(ptr::null(), body.as_mut_ptr()) },
        REACHIN_STATUS_INVALID_ARGUMENT
    );
    assert!(unsafe { body.assume_init_ref() }.vertices.is_null());
    assert_eq!(
        unsafe { reachin_multi_item_borrow_bilateral_body_v1(b_lr, ptr::null_mut()) },
        REACHIN_STATUS_INVALID_ARGUMENT
    );

    let mut left_ptr_before: *const ReachinStaticAssets = ptr::null();
    assert_eq!(
        unsafe {
            reachin_multi_item_borrow_item_assets_v1(
                b_lr,
                b"left_black".as_ptr(),
                b"left_black".len(),
                &mut left_ptr_before,
            )
        },
        REACHIN_STATUS_OK
    );

    let reorder = serde_json::to_vec(&json!({ "op": "reorder", "inner_to_outer": ["right_white", "left_black"] })).unwrap();
    let mut b_reordered: *mut ReachinMultiItemBundle = ptr::null_mut();
    assert_eq!(
        unsafe {
            reachin_multi_item_apply_edit_v1(
                b_lr,
                reorder.as_ptr(),
                reorder.len(),
                REACHIN_BODY_BUNDLED,
                ptr::null(),
                0,
                ptr::null(),
                0,
                &mut b_reordered,
            )
        },
        REACHIN_STATUS_OK
    );
    let mut left_ptr_after: *const ReachinStaticAssets = ptr::null();
    assert_eq!(
        unsafe {
            reachin_multi_item_borrow_item_assets_v1(
                b_reordered,
                b"left_black".as_ptr(),
                b"left_black".len(),
                &mut left_ptr_after,
            )
        },
        REACHIN_STATUS_OK
    );
    assert_eq!(left_ptr_before, left_ptr_after);

    let bad_edit = serde_json::to_vec(&json!({ "op": "remove", "item_id": "nonexistent" })).unwrap();
    let mut b_bad: *mut ReachinMultiItemBundle = ptr::null_mut();
    assert_ne!(
        unsafe {
            reachin_multi_item_apply_edit_v1(
                b_reordered,
                bad_edit.as_ptr(),
                bad_edit.len(),
                REACHIN_BODY_BUNDLED,
                ptr::null(),
                0,
                ptr::null(),
                0,
                &mut b_bad,
            )
        },
        REACHIN_STATUS_OK
    );
    assert!(b_bad.is_null());

    unsafe { reachin_multi_item_bundle_free(b_reordered) };
    unsafe { reachin_multi_item_bundle_free(b_lr) };
    assert_eq!(reachin_live_multi_item_handle_count(), base_multi);
    assert_eq!(reachin_live_handle_count(), base_single);
}
