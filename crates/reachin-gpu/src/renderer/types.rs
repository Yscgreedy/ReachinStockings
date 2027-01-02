use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use reachin_body::BodySource;
use reachin_core::{AccessoryGeometryKey, StockingSilhouette};
use reachin_geometry::GarmentVertex;

use super::kinematic_area::KinematicArea;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct GpuVertex {
    pub(super) position: [f32; 3],
    pub(super) normal: [f32; 3],
    pub(super) tangent: [f32; 4],
    pub(super) uv: [f32; 2],
    pub(super) stretch: f32,
    pub(super) s_param: f32,
    pub(super) joints: [u32; 4],
    pub(super) weights: [f32; 4],
    pub(super) metric: [f32; 4],
    pub(super) gap: f32,
    pub(super) posed_area: f32,
    pub(super) knit: [f32; 4],
}

impl From<&GarmentVertex> for GpuVertex {
    fn from(v: &GarmentVertex) -> Self {
        Self {
            position: v.position,
            normal: v.normal,
            tangent: v.tangent,
            uv: v.uv,
            stretch: v.stretch,
            s_param: v.s_param,
            joints: [
                v.joints[0] as u32,
                v.joints[1] as u32,
                v.joints[2] as u32,
                v.joints[3] as u32,
            ],
            weights: v.weights,
            metric: [0.; 4],
            gap: -1.,
            posed_area: 0.,
            knit: super::knit::DISABLED,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct SkinUniforms {
    pub(super) joints: [[[f32; 4]; 4]; 16],
    pub(super) feet_xz: [f32; 4],
    pub(super) joint_flex: [f32; 4],
    pub(super) mannequin_flags: [u32; 4],
    pub(super) ankle_flex: [f32; 4],
    pub(super) leg_joints: [[f32; 4]; 6],
    pub(super) knit_bands: [[f32; 4]; 6],
}

// extra_flags.w: bit 1 means a successfully built bundle table, even if zero.
pub(super) const BUNDLE_ACTIVE: u32 = 2;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct Uniforms {
    pub(super) view_proj: [[f32; 4]; 4],
    pub(super) camera_pos: [f32; 4],
    pub(super) base_color: [f32; 4],
    pub(super) skin_color: [f32; 4],
    pub(super) params_a: [f32; 4],
    pub(super) params_b: [f32; 4],
    pub(super) params_c: [f32; 4],
    pub(super) top_dye: [f32; 4],
    pub(super) motif_dye: [f32; 4],
    pub(super) pbr_spec: [f32; 4],
    pub(super) pbr_coat: [f32; 4],
    pub(super) pbr_fuzz: [f32; 4],
    pub(super) pbr_ext: [f32; 4],
    pub(super) flags: [u32; 4],
    pub(super) extra_flags: [u32; 4],
    pub(super) fabric: [f32; 4],
    pub(super) winding: [[f32;4];9],
    pub(super) loads: [[f32;4];65],
    pub(super) pbr_controls: [f32; 4],
    pub(super) groups: crate::bundle::Preview,
    pub(super) highlight: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct RenderExt {
    pub(super) light_view_proj: [[f32; 4]; 4],
    pub(super) viewport_size: [f32; 4],
    pub(super) fx_params: [f32; 4],
    pub(super) shadow_params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct PostUniforms {
    pub(super) params: [f32; 4],
    pub(super) flags: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct BloomUniforms {
    pub(super) params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct SssUniforms {
    pub(super) params: [f32; 4],
}

pub(super) const SHADOW_MAP_SIZE: u32 = 2048;
pub(super) const BLOOM_MIPS: usize = 5;
pub(super) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(super) const HAS_WELT_FLAG: u32 = 2;
pub(super) const HDR_LINEAR_FLAG: u32 = 512;
pub(super) const SSS_SKIN_MASK_FLAG: u32 = 1024;

pub(super) fn key_light_dir(lighting: reachin_core::LightingPreset) -> glam::Vec3 {
    use reachin_core::LightingPreset;
    match lighting {
        LightingPreset::WarmRim => glam::Vec3::new(0.48, 0.72, 0.64),
        LightingPreset::HighKey => glam::Vec3::new(0.44, 0.78, 0.74),
        LightingPreset::DramaticDark => glam::Vec3::new(0.74, 0.60, 0.48),
        LightingPreset::AnimeKey => glam::Vec3::new(0.45, 0.80, 0.72),
        LightingPreset::StudioCobalt => glam::Vec3::new(0.42, 0.72, 0.78),
        LightingPreset::FashionSoftbox => glam::Vec3::new(0.55, 0.80, 0.72),
    }
    .normalize()
}

pub(super) fn light_view_proj(lighting: reachin_core::LightingPreset) -> [[f32; 4]; 4] {
    let dir = key_light_dir(lighting);
    let target = glam::Vec3::new(0.0, 0.50, 0.0);
    let eye = target + dir * 2.0;
    let view = Mat4::look_at_rh(eye, target, glam::Vec3::Y);
    let proj = Mat4::orthographic_rh(-0.85, 0.85, -0.85, 0.85, 0.1, 3.5);
    (proj * view).to_cols_array_2d()
}

pub(super) struct MeshBuffers {
    pub(super) vertex: wgpu::Buffer,
    pub(super) index: wgpu::Buffer,
    pub(super) index_count: u32,
    pub(super) kinematic_area: Option<KinematicArea>,
}

pub(super) struct Pipelines {
    pub(super) format: wgpu::TextureFormat,
    pub(super) shadow: wgpu::RenderPipeline,
    pub(super) backdrop_hdr: wgpu::RenderPipeline,
    pub(super) floor_hdr: wgpu::RenderPipeline,
    pub(super) body_hdr: wgpu::RenderPipeline,
    pub(super) stocking_hdr: wgpu::RenderPipeline,
    pub(super) stocking_backface_hdr: wgpu::RenderPipeline,
    pub(super) flyaway_hdr: wgpu::RenderPipeline,
    pub(super) accessory_hdr: wgpu::RenderPipeline,
    pub(super) stocking: wgpu::RenderPipeline,
    pub(super) accessory: wgpu::RenderPipeline,
    pub(super) tonemap_blit: wgpu::RenderPipeline,
    pub(super) post_fx: wgpu::RenderPipeline,
    pub(super) bloom_prefilter: wgpu::RenderPipeline,
    pub(super) bloom_down: wgpu::RenderPipeline,
    pub(super) bloom_up: wgpu::RenderPipeline,
    pub(super) skin_sss: wgpu::RenderPipeline,
}

pub(super) struct AccessoryDrawBatch {
    pub(super) item_id: String,
    pub(super) is_hardware: bool,
    pub(super) mesh: MeshBuffers,
    pub(super) uniform: wgpu::Buffer,
    pub(super) bind_group: wgpu::BindGroup,
}

#[derive(PartialEq)]
pub(super) struct MeshKey {
    pub(super) body_source: Result<BodySource, String>,
    pub(super) body_revision: u64,
    pub(super) dynamic: bool,
    pub(super) knit: Option<(reachin_core::industrial::IndustrialSpec, bool)>,
    pub(super) silhouette: StockingSilhouette,
    pub(super) contact: crate::ContactMeshKey,
    pub(super) accessories_geo: Vec<AccessoryGeometryKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IblCacheKey {
    pub(super) lighting: reachin_core::LightingPreset,
    pub(super) local_revision: Option<u64>,
    pub(super) rotation_bits: u32,
    pub(super) exposure_bits: u32,
}
