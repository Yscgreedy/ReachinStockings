//! Integration tests calling the C ABI directly with `#60` and `#62` fixtures.

use std::ffi::CStr;
use std::mem::{MaybeUninit, size_of};
use std::ptr;
use std::slice;

use reachin_body::BodySource;
use reachin_core::{BodyInputOrientation, BodyInputUnits, ExternalBodyInput, Recipe};
use reachin_ffi::*;
use serde_json::{Value, json};

const BLACK_RECIPE: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const EXPECTED_JSON: &str = include_str!("../../../../validation/asset-v1/expected.json");

fn bundled_request(json_bytes: &[u8]) -> ReachinGenerateRequest {
    ReachinGenerateRequest {
        abi_major: REACHIN_ABI_MAJOR,
        abi_minor: REACHIN_ABI_MINOR,
        struct_size: size_of::<ReachinGenerateRequest>() as u32,
        body_kind: REACHIN_BODY_BUNDLED,
        recipe_json: json_bytes.as_ptr(),
        recipe_json_len: json_bytes.len(),
        body_positions: ptr::null(),
        body_position_floats: 0,
        body_indices: ptr::null(),
        body_index_count: 0,
    }
}

fn last_error() -> String {
    unsafe { CStr::from_ptr(reachin_last_error_message()) }
        .to_string_lossy()
        .into_owned()
}

fn close_slice(actual: &[f32], expected: &Value, tol: f64) {
    let arr = expected.as_array().unwrap();
    assert_eq!(actual.len(), arr.len());
    for (&a, b) in actual.iter().zip(arr) {
        let bv = b.as_f64().unwrap();
        assert!((f64::from(a) - bv).abs() <= tol, "{a} vs {bv} (tol {tol})");
    }
}

#[test]
fn asset_v1_fixture_matches_through_c_abi() {
    let _guard = crate::lock_ffi_handles();
    let expected: Value = serde_json::from_str(EXPECTED_JSON).unwrap();
    let req = bundled_request(BLACK_RECIPE.as_bytes());
    let mut handle: *mut ReachinStaticAssets = ptr::null_mut();

    let status = unsafe { reachin_generate_static_assets(&req, &mut handle) };
    assert_eq!(status, REACHIN_STATUS_OK, "{}", last_error());
    assert!(!handle.is_null());
    assert_eq!(reachin_last_error_len(), 0);

    let mut unrequested_json = ptr::dangling();
    let mut unrequested_len = 123;
    assert_eq!(
        unsafe {
            reachin_assets_get_render_budget_json_v1(
                handle, &mut unrequested_json, &mut unrequested_len,
            )
        },
        REACHIN_STATUS_NOT_AVAILABLE,
    );
    assert!(unrequested_json.is_null());
    assert_eq!(unrequested_len, 0);


    let ver = reachin_abi_version();
    assert_eq!(ver.abi_major, REACHIN_ABI_MAJOR);
    assert_eq!(ver.abi_minor, REACHIN_ABI_MINOR);
    assert!(reachin_abi_is_compatible(1, 0));
    assert!(!reachin_abi_is_compatible(2, 0));
    assert!(!reachin_abi_is_compatible(1, 1));

    let mut info = MaybeUninit::<ReachinAssetsInfo>::uninit();
    assert_eq!(
        unsafe { reachin_assets_get_info(handle, info.as_mut_ptr()) },
        REACHIN_STATUS_OK
    );
    let info = unsafe { info.assume_init() };
    assert_eq!(info.lod_count, 3);
    assert_eq!(info.topology_warning_count, 0);
    assert_eq!(info.tangent_warning_count, 0);
    assert_eq!(info.texture_resolution, 512);
    assert_eq!(info.optics_v1_width, 512);
    assert_eq!(info.optics_v1_height, 512);
    assert_ne!(info.result_flags & REACHIN_RESULT_HAS_OPTICS_V1, 0);
    assert_ne!(info.result_flags & REACHIN_RESULT_HAS_REFERENCE, 0);
    assert_ne!(info.result_flags & REACHIN_RESULT_HAS_CONTACT, 0);
    assert_ne!(info.result_flags & REACHIN_RESULT_HAS_ALIGNMENT, 0);

    let mut lod0 = MaybeUninit::<ReachinLodMeshView>::uninit();
    assert_eq!(
        unsafe { reachin_assets_get_lod_mesh(handle, 0, lod0.as_mut_ptr()) },
        REACHIN_STATUS_OK
    );
    let lod0 = unsafe { lod0.assume_init() };
    assert_ne!(lod0.flags & REACHIN_LOD_HAS_TANGENTS, 0);
    assert_ne!(lod0.flags & REACHIN_LOD_TOPOLOGY_MATCHES, 0);
    assert_eq!(expected["vertex_count"], lod0.vertex_count);
    assert_eq!(expected["triangles"], lod0.triangle_count);

    let indices = unsafe { slice::from_raw_parts(lod0.indices, lod0.index_count) };
    let vertices = unsafe { slice::from_raw_parts(lod0.vertices, lod0.vertex_count) };
    let pieces = unsafe { slice::from_raw_parts(lod0.piece_triangles, lod0.piece_count as usize) };
    assert_eq!(expected["piece_triangles"], json!(pieces));

    let mut crc = crc32fast::Hasher::new();
    for &idx in indices {
        crc.update(&idx.to_le_bytes());
    }
    assert_eq!(expected["index_crc32"], format!("{:08x}", crc.finalize()));

    let mut mat = MaybeUninit::<ReachinOpenPbrSurface>::uninit();
    assert_eq!(
        unsafe { reachin_assets_get_material(handle, mat.as_mut_ptr()) },
        REACHIN_STATUS_OK
    );
    let mat = unsafe { mat.assume_init() };
    let em = &expected["material"];
    close_slice(&mat.fuzz_color, &em["glb_sheen"], 1e-6);
    for (name, actual) in [
        ("glb_coat", mat.coat_weight),
        ("glb_anisotropy", mat.specular_roughness_anisotropy),
        ("specular_ior", mat.specular_ior),
        ("specular_roughness", mat.specular_roughness),
        ("denier", mat.stocking_ext.denier),
        ("stretch_power", mat.stocking_ext.stretch_power),
        ("fresnel_beta", mat.stocking_ext.fresnel_beta),
        ("absorption_k", mat.stocking_ext.absorption_k),
    ] {
        let ev = em[name].as_f64().unwrap();
        assert!((f64::from(actual) - ev).abs() <= 1e-6, "{name}: {actual} vs {ev}");
    }

    let mut base_tex = MaybeUninit::<ReachinImageView>::uninit();
    assert_eq!(
        unsafe {
            reachin_assets_get_texture_u8(handle, REACHIN_TEXTURE_BASE_COLOR, base_tex.as_mut_ptr())
        },
        REACHIN_STATUS_OK
    );
    let base_tex = unsafe { base_tex.assume_init() };
    assert_eq!(base_tex.channels, 4);
    assert_eq!(base_tex.color_space, REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A);
    let base_px = unsafe { slice::from_raw_parts(base_tex.data, base_tex.byte_len) };

    let mut opt_tex = MaybeUninit::<ReachinImageView>::uninit();
    assert_eq!(
        unsafe {
            reachin_assets_get_texture_u8(handle, REACHIN_TEXTURE_OPTICS_V1, opt_tex.as_mut_ptr())
        },
        REACHIN_STATUS_OK
    );
    let opt_tex = unsafe { opt_tex.assume_init() };
    assert_eq!(opt_tex.channels, 3);
    assert_eq!(opt_tex.color_space, REACHIN_COLORSPACE_LINEAR);
    let opt_px = unsafe { slice::from_raw_parts(opt_tex.data, opt_tex.byte_len) };

    for sample in expected["samples"].as_array().unwrap() {
        let corner = sample["corner"].as_u64().unwrap() as usize;
        let v = &vertices[indices[corner] as usize];
        close_slice(&v.position, &sample["position_m"], 1e-5);
        close_slice(&v.normal, &sample["normal"], 1e-4);
        close_slice(&v.tangent, &sample["tangent"], 1e-4);
        let uv_gltf = [v.uv[0], 1.0 - v.uv[1]];
        close_slice(&uv_gltf, &sample["uv"], 1e-6);

        let x = (uv_gltf[0].rem_euclid(1.0) * base_tex.width as f32) as u32;
        let y = ((uv_gltf[1] * base_tex.height as f32) as u32).min(base_tex.height - 1);
        assert_eq!(sample["pixel"], json!([x, y]));

        let p = (x + y * base_tex.width) as usize;
        assert!(
            sample["alpha8"]
                .as_u64()
                .unwrap()
                .abs_diff(u64::from(base_px[4 * p + 3]))
                <= 1
        );
        for c in 0..3 {
            assert!(
                sample["optics_rgb8"][c]
                    .as_u64()
                    .unwrap()
                    .abs_diff(u64::from(opt_px[3 * p + c]))
                    <= 1
            );
        }
    }

    // Displacement buffer accessor check
    let mut disp_ptr: *const u16 = ptr::null();
    let mut dw = 0u32;
    let mut dh = 0u32;
    let mut dlen = 0usize;
    assert_eq!(
        unsafe {
            reachin_assets_get_displacement_u16(
                handle,
                &mut disp_ptr,
                &mut dw,
                &mut dh,
                &mut dlen,
            )
        },
        REACHIN_STATUS_OK
    );
    assert!(!disp_ptr.is_null());
    assert_eq!(dlen, (dw as usize) * (dh as usize));

    // Bundled CC0 mannequin also provides source alignment (meters).
    let mut align = MaybeUninit::<ReachinBodyAlignment>::uninit();
    assert_eq!(
        unsafe { reachin_assets_get_alignment(handle, align.as_mut_ptr()) },
        REACHIN_STATUS_OK
    );
    let align = unsafe { align.assume_init() };
    assert!((align.meters_per_position_unit - 1.0).abs() <= 1e-6);

    // #62 Optical sampling check on calf pixel (223, 405)
    let calf_idx = (223 + 405 * 512) * 3;
    let calf_rgb8 = [opt_px[calf_idx], opt_px[calf_idx + 1], opt_px[calf_idx + 2]];
    let calf_f = calf_rgb8.map(|b| f32::from(b) / 255.0);
    let mut opacity = 0.0f32;
    assert_eq!(
        unsafe {
            reachin_eval_opacity_v1(
                calf_f.as_ptr(),
                base_px[(223 + 405 * 512) * 4 + 3] as f32 / 255.0,
                1.0,
                mat.stocking_ext.fresnel_beta,
                &mut opacity,
            )
        },
        REACHIN_STATUS_OK
    );
    let alpha_f = base_px[(223 + 405 * 512) * 4 + 3] as f32 / 255.0;
    assert!((opacity - alpha_f).abs() <= 1.0 / 255.0 + 1e-6);

    let mut fil_in = MaybeUninit::<ReachinFilamentInput>::uninit();
    assert_eq!(
        unsafe {
            reachin_filament_from_v1_rgb8(
                calf_rgb8.as_ptr(),
                mat.specular_ior,
                mat.specular_roughness,
                0.048,
                1,
                0.0,
                fil_in.as_mut_ptr(),
            )
        },
        REACHIN_STATUS_OK
    );
    let fil_in = unsafe { fil_in.assume_init() };
    let view = [-0.5f32, 0.0, 0.75f32.sqrt()];
    let light = [0.5f32, 0.0, 0.75f32.sqrt()];
    let mut resp = MaybeUninit::<ReachinFilamentResponse>::uninit();
    assert_eq!(
        unsafe {
            reachin_sample_filament(&fil_in, view.as_ptr(), light.as_ptr(), resp.as_mut_ptr())
        },
        REACHIN_STATUS_OK
    );
    let resp = unsafe { resp.assume_init() };
    assert_eq!(resp.has_directional, 1);
    let sum = resp.hole + resp.yarn + resp.reflected + resp.residual;
    assert!((sum - 1.0).abs() <= 1e-5, "energy budget sum = {sum}");

    // Static welt pixel cannot be decomposed into a filament probe
    let welt_idx = (213 + 193 * 512) * 3;
    let welt_rgb8 = [opt_px[welt_idx], opt_px[welt_idx + 1], opt_px[welt_idx + 2]];
    let mut dummy = MaybeUninit::<ReachinFilamentInput>::uninit();
    assert_eq!(
        unsafe {
            reachin_filament_from_v1_rgb8(
                welt_rgb8.as_ptr(),
                1.54,
                0.34,
                0.048,
                1,
                0.0,
                dummy.as_mut_ptr(),
            )
        },
        REACHIN_STATUS_NOT_AVAILABLE
    );

    // Analytical reference point from docs/OPTICAL_REFERENCE.md
    let ref_input = ReachinFilamentInput {
        coverage: 0.6,
        beer_normal: (-0.45f32).exp(),
        ior: 1.53,
        roughness: 0.32,
        spread: 0.048,
        axis_rad: 0.0,
        has_axis: 1,
    };
    let mut ref_resp = MaybeUninit::<ReachinFilamentResponse>::uninit();
    assert_eq!(
        unsafe {
            reachin_sample_filament(
                &ref_input,
                view.as_ptr(),
                light.as_ptr(),
                ref_resp.as_mut_ptr(),
            )
        },
        REACHIN_STATUS_OK
    );
    let ref_resp = unsafe { ref_resp.assume_init() };
    assert!(
        (ref_resp.directional - 0.086_448_87).abs() <= 1e-6,
        "got {}",
        ref_resp.directional
    );

    // Isotropic fallback (has_axis == 0)
    let mut iso_in = ref_input;
    iso_in.has_axis = 0;
    let mut iso_resp = MaybeUninit::<ReachinFilamentResponse>::uninit();
    assert_eq!(
        unsafe {
            reachin_sample_filament(&iso_in, view.as_ptr(), light.as_ptr(), iso_resp.as_mut_ptr())
        },
        REACHIN_STATUS_OK
    );
    let iso_resp = unsafe { iso_resp.assume_init() };
    assert_eq!(iso_resp.has_directional, 0);

    unsafe { reachin_static_assets_free(handle) };
    unsafe { reachin_static_assets_free(ptr::null_mut()) };
}

#[test]
fn explicit_mesh_alignment_and_error_retry_lifecycle() {
    let _guard = crate::lock_ffi_handles();
    let (points, _, indices, _, _) = BodySource::BUNDLED_DEFAULT
        .load()
        .unwrap()
        .preview_mesh_override()
        .unwrap();
    let positions_flat: Vec<f32> = points
        .iter()
        .flat_map(|p| [p.x * 100.0, p.y * 100.0, p.z * 100.0])
        .collect();

    let mut recipe = Recipe::from_json(BLACK_RECIPE).unwrap();
    recipe.body_mesh_required = true;
    recipe.body_mesh_path = Some("must-not-be-read.glb".into());
    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::YUpPositiveZ,
        units: BodyInputUnits::Cm,
    });
    recipe.export.export_lods = false;
    recipe.export.optics_v1 = false;
    recipe.export.macro_resolution = 64;
    recipe.export.micro_resolution = 32;
    let json_bytes = recipe.to_json_pretty().unwrap().into_bytes();

    // Negative cases before retry
    let mut out: *mut ReachinStaticAssets = ptr::null_mut();

    // Null args
    assert_eq!(
        unsafe { reachin_generate_static_assets(ptr::null(), &mut out) },
        REACHIN_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe { reachin_generate_static_assets(&bundled_request(b"{}"), ptr::null_mut()) },
        REACHIN_STATUS_INVALID_ARGUMENT
    );

    // Incompatible version
    let mut bad_ver = bundled_request(BLACK_RECIPE.as_bytes());
    bad_ver.abi_major = 99;
    assert_eq!(
        unsafe { reachin_generate_static_assets(&bad_ver, &mut out) },
        REACHIN_STATUS_INCOMPATIBLE_VERSION
    );

    // Bad struct_size
    let mut bad_size = bundled_request(BLACK_RECIPE.as_bytes());
    bad_size.struct_size -= 4;
    assert_eq!(
        unsafe { reachin_generate_static_assets(&bad_size, &mut out) },
        REACHIN_STATUS_INVALID_ARGUMENT
    );

    // Empty / invalid recipe
    let empty_req = ReachinGenerateRequest {
        recipe_json: ptr::null(),
        recipe_json_len: 0,
        ..bundled_request(b"")
    };
    assert_eq!(
        unsafe { reachin_generate_static_assets(&empty_req, &mut out) },
        REACHIN_STATUS_INVALID_ARGUMENT
    );
    assert_eq!(
        unsafe { reachin_generate_static_assets(&bundled_request(b"{not-json"), &mut out) },
        REACHIN_STATUS_INVALID_RECIPE
    );

    // Non-multiple-of-3 explicit mesh lengths
    let bad_len_req = ReachinGenerateRequest {
        body_kind: REACHIN_BODY_MESH,
        body_positions: positions_flat.as_ptr(),
        body_position_floats: 5,
        body_indices: indices.as_ptr(),
        body_index_count: 3,
        ..bundled_request(&json_bytes)
    };
    assert_eq!(
        unsafe { reachin_generate_static_assets(&bad_len_req, &mut out) },
        REACHIN_STATUS_INVALID_ARGUMENT
    );

    // NaN coordinate
    let nan_pos = [0.0f32, 0.0, 0.0, 1.0, f32::NAN, 0.0, 0.0, 1.0, 0.0];
    let tri_idx = [0u32, 1, 2];
    let nan_req = ReachinGenerateRequest {
        body_kind: REACHIN_BODY_MESH,
        body_positions: nan_pos.as_ptr(),
        body_position_floats: nan_pos.len(),
        body_indices: tri_idx.as_ptr(),
        body_index_count: tri_idx.len(),
        ..bundled_request(&json_bytes)
    };
    assert_eq!(
        unsafe { reachin_generate_static_assets(&nan_req, &mut out) },
        REACHIN_STATUS_INVALID_BODY
    );
    assert!(last_error().contains("non-finite"), "{}", last_error());

    // Valid explicit mesh retry immediately after errors
    let mesh_req = ReachinGenerateRequest {
        body_kind: REACHIN_BODY_MESH,
        body_positions: positions_flat.as_ptr(),
        body_position_floats: positions_flat.len(),
        body_indices: indices.as_ptr(),
        body_index_count: indices.len(),
        ..bundled_request(&json_bytes)
    };
    let mut h1: *mut ReachinStaticAssets = ptr::null_mut();
    let mut h2: *mut ReachinStaticAssets = ptr::null_mut();
    assert_eq!(
        unsafe { reachin_generate_static_assets(&mesh_req, &mut h1) },
        REACHIN_STATUS_OK,
        "{}",
        last_error()
    );
    assert_eq!(reachin_last_error_len(), 0);
    assert_eq!(
        unsafe { reachin_generate_static_assets(&mesh_req, &mut h2) },
        REACHIN_STATUS_OK,
        "{}",
        last_error()
    );

    let mut align = MaybeUninit::<ReachinBodyAlignment>::uninit();
    assert_eq!(
        unsafe { reachin_assets_get_alignment(h1, align.as_mut_ptr()) },
        REACHIN_STATUS_OK
    );
    let align = unsafe { align.assume_init() };
    assert!((align.meters_per_position_unit - 0.01).abs() <= 1e-7);

    // Verify canonical_from_positions * positions_from_canonical ≈ I
    for r in 0..4 {
        for c in 0..4 {
            let mut sum = 0.0f64;
            for k in 0..4 {
                sum += align.canonical_from_positions[k * 4 + r]
                    * align.positions_from_canonical[c * 4 + k];
            }
            let expected = if r == c { 1.0 } else { 0.0 };
            assert!((sum - expected).abs() <= 1e-9, "({r},{c}) = {sum}");
        }
    }

    // Optics V1 disabled -> NOT_AVAILABLE
    let mut opt_view = MaybeUninit::<ReachinImageView>::uninit();
    assert_eq!(
        unsafe {
            reachin_assets_get_texture_u8(h1, REACHIN_TEXTURE_OPTICS_V1, opt_view.as_mut_ptr())
        },
        REACHIN_STATUS_NOT_AVAILABLE
    );

    // Invalid LOD / texture index -> OUT_OF_RANGE
    let mut lod_view = MaybeUninit::<ReachinLodMeshView>::uninit();
    assert_eq!(
        unsafe { reachin_assets_get_lod_mesh(h1, 1, lod_view.as_mut_ptr()) },
        REACHIN_STATUS_OUT_OF_RANGE
    );
    assert_eq!(
        unsafe { reachin_assets_get_texture_u8(h1, 99, opt_view.as_mut_ptr()) },
        REACHIN_STATUS_OUT_OF_RANGE
    );

    unsafe {
        reachin_static_assets_free(h1);
        reachin_static_assets_free(h2);
    }
}

#[test]
fn render_budget_receipt_matches_final_abi_geometry_and_invalid_target_fails_closed() {
    let _guard = crate::lock_ffi_handles();
    let mut recipe: Value = serde_json::from_str(BLACK_RECIPE).unwrap();
    recipe["export"]["macro_resolution"] = json!(256);
    recipe["export"]["micro_resolution"] = json!(64);
    recipe["export"]["render_triangle_budget"] = json!({"mode": "custom", "triangles": 30_000});
    let json_bytes = serde_json::to_vec(&recipe).unwrap();
    let mut handle = ptr::null_mut();
    assert_eq!(
        unsafe { reachin_generate_static_assets(&bundled_request(&json_bytes), &mut handle) },
        REACHIN_STATUS_OK,
        "{}", last_error(),
    );
    let mut receipt = ptr::null();
    let mut len = 0;
    assert_eq!(
        unsafe { reachin_assets_get_render_budget_json_v1(handle, &mut receipt, &mut len) },
        REACHIN_STATUS_OK,
    );
    let receipt = unsafe { CStr::from_ptr(receipt) }.to_bytes();
    assert_eq!(len, receipt.len());
    let receipt: Value = serde_json::from_slice(receipt).unwrap();

    let mut view = MaybeUninit::<ReachinLodMeshView>::uninit();
    assert_eq!(
        unsafe { reachin_assets_get_lod_mesh(handle, 0, view.as_mut_ptr()) },
        REACHIN_STATUS_OK,
    );
    let view = unsafe { view.assume_init() };
    assert_eq!(receipt["target_triangles"], 30_000);
    assert_eq!(receipt["subdivision_levels"], 1);
    assert_eq!(receipt["shortfall"], "between_uniform_steps");
    assert_eq!(receipt["actual_triangles"], view.triangle_count);
    assert_eq!(receipt["topology_basis"], "inherited_original_dyadic");
    assert!(receipt["proximity_diagnostic"].is_object());
    assert_eq!(
        receipt["original_triangles"].as_u64().unwrap() * 4,
        view.triangle_count as u64,
    );
    assert_ne!(view.flags & REACHIN_LOD_HAS_TANGENTS, 0);
    let vertices = unsafe { slice::from_raw_parts(view.vertices, view.vertex_count) };
    assert!(vertices.iter().all(|v| {
        matches!(v.tangent[3], -1.0 | 1.0) &&
            v.tangent[..3].iter().any(|x| x.abs() > 1e-4)
    }));
    unsafe { reachin_static_assets_free(handle) };

    recipe["export"]["render_triangle_budget"]["triangles"] = json!(1);
    let json_bytes = serde_json::to_vec(&recipe).unwrap();
    handle = ptr::null_mut();
    assert_eq!(
        unsafe { reachin_generate_static_assets(&bundled_request(&json_bytes), &mut handle) },
        REACHIN_STATUS_INVALID_RECIPE,
    );
    assert!(handle.is_null());
    assert!(last_error().starts_with("render_triangle_budget: "));
}
