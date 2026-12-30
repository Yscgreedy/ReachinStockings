use std::ffi::c_char;
use std::mem::{offset_of, size_of};

use reachin_core::OpenPbrSurface;
use reachin_geometry::GarmentVertex;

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
pub(crate) type GenerateRequestPrefix = [u32; 3];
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
