//! Versioned C ABI (v1.0.0) over `reachin-export::generate_static_assets`
//! and `reachin-textile::optics`.
//!
//! This crate has no GPU, windowing, or host SDK dependencies. All fallible
//! entrypoints catch Rust panics and store diagnostics in thread-local storage.

mod charted_pair;
mod native_attachment;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};
use std::mem::{offset_of, size_of};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use reachin_core::{NormalConvention, OpenPbrSurface, Recipe};
use reachin_export::multi_item::{
    ALL_MULTI_ITEM_CAPABILITIES, MultiItemBundle, MultiItemError, MultiItemErrorKind,
    parse_strict_edit_json, parse_strict_request_json,
};
use reachin_export::{StaticAssets, StaticBody, generate_static_assets};
use reachin_geometry::GarmentVertex;
use reachin_textile::optics::{Filament, opacity_v1};
use reachin_textile::{BakedOpticsV1, BakedTextureSet};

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

fn is_version_compatible(major: u32, minor: u32) -> bool {
    major == REACHIN_ABI_MAJOR && minor <= REACHIN_ABI_MINOR
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinAbiVersion {
    pub abi_major: u32,
    pub abi_minor: u32,
    pub abi_patch: u32,
    pub capabilities: u32,
    pub core_version: *const c_char,
    pub recipe_schema_version: *const c_char,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinGenerateRequest {
    pub abi_major: u32,
    pub abi_minor: u32,
    pub struct_size: u32,
    pub body_kind: u32,
    pub recipe_json: *const u8,
    pub recipe_json_len: usize,
    pub body_positions: *const f32,
    pub body_position_floats: usize,
    pub body_indices: *const u32,
    pub body_index_count: usize,
}

// The request prefix stays unchanged across ABI versions. Inspect it without
// first reading a ReachinGenerateRequest, whose tail a different ABI may lack.
type GenerateRequestPrefix = [u32; 3];
const _: () = {
    assert!(offset_of!(ReachinGenerateRequest, abi_major) == 0);
    assert!(offset_of!(ReachinGenerateRequest, abi_minor) == size_of::<u32>());
    assert!(offset_of!(ReachinGenerateRequest, struct_size) == 2 * size_of::<u32>());
    assert!(offset_of!(ReachinGenerateRequest, body_kind) == size_of::<GenerateRequestPrefix>());
};

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinAssetsInfo {
    pub lod_count: u32,
    pub result_flags: u32,
    pub topology_warning_count: u32,
    pub tangent_warning_count: u32,
    pub texture_resolution: u32,
    pub micro_detail_resolution: u32,
    pub optics_v1_width: u32,
    pub optics_v1_height: u32,
    pub displacement_width: u32,
    pub displacement_height: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub stretch: f32,
    pub s_param: f32,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

impl From<&GarmentVertex> for ReachinVertex {
    fn from(v: &GarmentVertex) -> Self {
        Self {
            position: v.position,
            normal: v.normal,
            tangent: v.tangent,
            uv: v.uv,
            stretch: v.stretch,
            s_param: v.s_param,
            joints: v.joints,
            weights: v.weights,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinLodMeshView {
    pub lod_index: u32,
    pub flags: u32,
    pub vertices: *const ReachinVertex,
    pub vertex_count: usize,
    pub indices: *const u32,
    pub index_count: usize,
    pub triangle_count: usize,
    pub expected_pieces: u32,
    pub piece_count: u32,
    pub piece_triangles: *const u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinBodyAlignment {
    pub canonical_from_positions: [f64; 16],
    pub positions_from_canonical: [f64; 16],
    pub meters_per_position_unit: f32,
    pub shift_meters: [f32; 3],
    pub rotated_z_up: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinStockingOpticalExt {
    pub denier: f32,
    pub stretch_power: f32,
    pub fresnel_beta: f32,
    pub absorption_k: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinOpenPbrSurface {
    pub base_weight: f32,
    pub base_color: [f32; 3],
    pub base_diffuse_roughness: f32,
    pub base_metalness: f32,

    pub specular_weight: f32,
    pub specular_color: [f32; 3],
    pub specular_roughness: f32,
    pub specular_roughness_anisotropy: f32,
    pub specular_ior: f32,

    pub coat_weight: f32,
    pub coat_color: [f32; 3],
    pub coat_roughness: f32,
    pub coat_roughness_anisotropy: f32,
    pub coat_ior: f32,
    pub coat_darkening: f32,

    pub fuzz_weight: f32,
    pub fuzz_color: [f32; 3],
    pub fuzz_roughness: f32,

    pub geometry_thin_walled: u32,
    pub geometry_opacity: f32,

    pub stocking_ext: ReachinStockingOpticalExt,
}

impl From<&OpenPbrSurface> for ReachinOpenPbrSurface {
    fn from(m: &OpenPbrSurface) -> Self {
        Self {
            base_weight: m.base_weight,
            base_color: m.base_color,
            base_diffuse_roughness: m.base_diffuse_roughness,
            base_metalness: m.base_metalness,
            specular_weight: m.specular_weight,
            specular_color: m.specular_color,
            specular_roughness: m.specular_roughness,
            specular_roughness_anisotropy: m.specular_roughness_anisotropy,
            specular_ior: m.specular_ior,
            coat_weight: m.coat_weight,
            coat_color: m.coat_color,
            coat_roughness: m.coat_roughness,
            coat_roughness_anisotropy: m.coat_roughness_anisotropy,
            coat_ior: m.coat_ior,
            coat_darkening: m.coat_darkening,
            fuzz_weight: m.fuzz_weight,
            fuzz_color: m.fuzz_color,
            fuzz_roughness: m.fuzz_roughness,
            geometry_thin_walled: u32::from(m.geometry_thin_walled),
            geometry_opacity: m.geometry_opacity,
            stocking_ext: ReachinStockingOpticalExt {
                denier: m.stocking_ext.denier,
                stretch_power: m.stocking_ext.stretch_power,
                fresnel_beta: m.stocking_ext.fresnel_beta,
                absorption_k: m.stocking_ext.absorption_k,
            },
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinImageView {
    pub width: u32,
    pub height: u32,
    pub channels: u32,
    pub color_space: u32,
    pub data: *const u8,
    pub byte_len: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinFilamentInput {
    pub coverage: f32,
    pub beer_normal: f32,
    pub ior: f32,
    pub roughness: f32,
    pub spread: f32,
    pub axis_rad: f32,
    pub has_axis: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ReachinFilamentResponse {
    pub hole: f32,
    pub yarn: f32,
    pub reflected: f32,
    pub residual: f32,
    pub directional: f32,
    pub has_directional: u32,
}

struct PreparedLod {
    flags: u32,
    vertices: Vec<ReachinVertex>,
    indices: Vec<u32>,
    expected_pieces: u32,
    piece_triangles: Vec<u32>,
}

/// Opaque handle owning generated static assets.
pub struct ReachinStaticAssets {
    info: ReachinAssetsInfo,
    lods: Vec<PreparedLod>,
    alignment: Option<ReachinBodyAlignment>,
    material: ReachinOpenPbrSurface,
    textures: BakedTextureSet,
    optical_footprint: Option<BakedOpticsV1>,
    topology_warnings: Vec<CString>,
    tangent_warnings: Vec<CString>,
    render_budget_json: Option<CString>,
    owned_standalone: bool,
    native_attachment_json: Option<CString>,
}

impl Drop for ReachinStaticAssets {
    fn drop(&mut self) {
        if self.owned_standalone {
            LIVE_HANDLES.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn sanitize_c_string(s: String) -> CString {
    if s.as_bytes().contains(&0) {
        CString::new(s.replace('\0', "?")).unwrap_or_else(|_| CString::default())
    } else {
        CString::new(s).unwrap_or_else(|_| CString::default())
    }
}

struct PreparedHandle {
    info: ReachinAssetsInfo,
    lods: Vec<PreparedLod>,
    alignment: Option<ReachinBodyAlignment>,
    material: ReachinOpenPbrSurface,
    render_budget_json: Option<CString>,
}

impl PreparedHandle {
    fn finish(
        self,
        textures: BakedTextureSet,
        optical_footprint: Option<BakedOpticsV1>,
        topology_warnings: Vec<CString>,
        tangent_warnings: Vec<CString>,
        owned_standalone: bool,
    ) -> ReachinStaticAssets {
        let handle = ReachinStaticAssets {
            info: self.info,
            lods: self.lods,
            alignment: self.alignment,
            material: self.material,
            textures,
            optical_footprint,
            topology_warnings,
            tangent_warnings,
            render_budget_json: self.render_budget_json,
            owned_standalone,
            native_attachment_json: None,
        };
        if owned_standalone {
            LIVE_HANDLES.fetch_add(1, Ordering::AcqRel);
        }
        handle
    }
}

fn build_handle(recipe: &Recipe, generated: StaticAssets) -> Result<ReachinStaticAssets, String> {
    let prepared = prepare_handle(recipe, &generated)?;
    // Keep the ABI 1.0 ownership path: large owned buffers are moved, not copied.
    Ok(prepared.finish(
        generated.textures,
        generated.optical_footprint,
        generated
            .topology_warnings
            .into_iter()
            .map(sanitize_c_string)
            .collect(),
        generated
            .tangent_warnings
            .into_iter()
            .map(sanitize_c_string)
            .collect(),
        true,
    ))
}

fn build_handle_from_ref(
    recipe: &Recipe,
    generated: &StaticAssets,
) -> Result<ReachinStaticAssets, String> {
    let prepared = prepare_handle(recipe, generated)?;
    Ok(prepared.finish(
        generated.textures.clone(),
        generated.optical_footprint.clone(),
        generated
            .topology_warnings
            .iter()
            .cloned()
            .map(sanitize_c_string)
            .collect(),
        generated
            .tangent_warnings
            .iter()
            .cloned()
            .map(sanitize_c_string)
            .collect(),
        false,
    ))
}

fn prepare_handle(recipe: &Recipe, generated: &StaticAssets) -> Result<PreparedHandle, String> {
    let render_budget_json = generated
        .render_triangle_budget
        .map(|report| {
            let mut receipt = serde_json::to_value(report)
                .map_err(|err| format!("serialize render budget receipt: {err}"))?;
            if let Some(proximity) = generated
                .lods
                .first()
                .and_then(|lod| lod.proximity_diagnostic.as_ref())
            {
                receipt["topology_basis"] = serde_json::json!("inherited_original_dyadic");
                receipt["proximity_diagnostic"] = serde_json::json!({
                    "matches_style": proximity.matches_style(),
                    "collapsed_faces": proximity.collapsed_faces,
                    "ambiguous_weld_vertices": proximity.ambiguous_weld_vertices,
                    "invalid_faces": proximity.invalid_faces,
                    "duplicate_faces": proximity.duplicate_faces,
                    "nonmanifold_edges": proximity.nonmanifold_edges,
                });
            }
            let bytes = serde_json::to_vec(&receipt)
                .map_err(|err| format!("serialize render budget receipt: {err}"))?;
            CString::new(bytes).map_err(|err| format!("invalid render budget receipt: {err}"))
        })
        .transpose()?;
    let lods: Vec<PreparedLod> = generated
        .lods
        .iter()
        .map(|lod| {
            let mesh = lod.mesh();
            let mut flags = 0u32;
            if lod.has_tangents() {
                flags |= REACHIN_LOD_HAS_TANGENTS;
            }
            if lod.topology.matches_style() {
                flags |= REACHIN_LOD_TOPOLOGY_MATCHES;
            }
            let mut piece_triangles: Vec<u32> = lod
                .topology
                .pieces
                .iter()
                .map(|p| p.triangles as u32)
                .collect();
            piece_triangles.sort_unstable();
            PreparedLod {
                flags,
                vertices: mesh.vertices.iter().map(ReachinVertex::from).collect(),
                indices: mesh.indices.clone(),
                expected_pieces: lod.topology.expected_pieces as u32,
                piece_triangles,
            }
        })
        .collect();

    let alignment = generated.alignment.map(|a| {
        let m = a.normalization.canonical_from_positions();
        let inv = m.inverse();
        ReachinBodyAlignment {
            canonical_from_positions: m.to_cols_array(),
            positions_from_canonical: inv.to_cols_array(),
            meters_per_position_unit: a.normalization.meters_per_position_unit,
            shift_meters: a.normalization.shift_meters.to_array(),
            rotated_z_up: u32::from(a.normalization.rotated_z_up),
        }
    });

    let mut result_flags = 0u32;
    if generated.optical_footprint.is_some() {
        result_flags |= REACHIN_RESULT_HAS_OPTICS_V1;
    }
    if alignment.is_some() {
        result_flags |= REACHIN_RESULT_HAS_ALIGNMENT;
    }
    if generated.reference.is_some() {
        result_flags |= REACHIN_RESULT_HAS_REFERENCE;
    }
    if generated.assets.contact.is_some() {
        result_flags |= REACHIN_RESULT_HAS_CONTACT;
    }
    if recipe.export.normal_convention == NormalConvention::DirectX {
        result_flags |= REACHIN_RESULT_NORMAL_DX;
    }

    let (optics_v1_width, optics_v1_height) = generated
        .optical_footprint
        .as_ref()
        .map_or((0, 0), |o| (o.width, o.height));

    let info = ReachinAssetsInfo {
        lod_count: lods.len() as u32,
        result_flags,
        topology_warning_count: generated.topology_warnings.len() as u32,
        tangent_warning_count: generated.tangent_warnings.len() as u32,
        texture_resolution: generated.textures.base_color.width,
        micro_detail_resolution: generated.textures.micro_detail_normal.width,
        optics_v1_width,
        optics_v1_height,
        displacement_width: generated.textures.displacement_width,
        displacement_height: generated.textures.displacement_height,
    };

    Ok(PreparedHandle {
        info,
        lods,
        alignment,
        material: ReachinOpenPbrSurface::from(&generated.pbr),
        render_budget_json,
    })
}

fn classify_generation_error(err: &str) -> i32 {
    // The shared core reports strings. Map only known validation diagnostics;
    // new/unknown errors remain GENERATION_FAILED rather than blaming the input.
    if err.starts_with("Unsupported schema_version")
        || err.starts_with("Unsupported garment_class")
        || err.starts_with("coat_weight_override must be ")
        || err.starts_with("specular_roughness_override must be ")
        || err.starts_with("specular_weight_override must be ")
        || err.starts_with("coat_roughness_override must be ")
        || err.starts_with("anisotropy_override must be ")
        || err.starts_with("axis_rotation_override must be ")
        || err.starts_with("micro_normal_override must be ")
        || err.starts_with("roughness_variation_override must be ")
        || err.starts_with("render_triangle_budget: ")
        || err.starts_with("Optics V1 (--optics-v1 or export.optics_v1) requires ")
    {
        REACHIN_STATUS_INVALID_RECIPE
    } else if err.starts_with("external mannequin recipe requires ")
        || err == "external mannequin path is empty"
        || err.starts_with("this recipe requires an external mannequin;")
        || err.starts_with("explicit body axes and units require an external mannequin;")
        || err.starts_with("imported body mesh ")
        || err.starts_with("Explicit body normalization produced ")
        || (err.starts_with("triangle index ") && err.contains(" out of bounds for vertex count "))
    {
        REACHIN_STATUS_INVALID_BODY
    } else {
        REACHIN_STATUS_GENERATION_FAILED
    }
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
                    .chunks_exact(3)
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

// ============================================================================
// Optional Multi-Item Contract v1 symbols (#221).
// Strictly additive: all ABI 1.0 structs, constants, and functions are unchanged.
// ============================================================================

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

unsafe fn parse_body_inputs(
    body_kind: u32,
    body_positions: *const f32,
    body_position_floats: usize,
    body_indices: *const u32,
    body_index_count: usize,
) -> Result<(Vec<[f32; 3]>, Vec<u32>, bool), (i32, String)> {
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
                pos.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::SCHEMA_VERSION;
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
