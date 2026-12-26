use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use reachin_body::{
    BodySource, SharedBodyProfile, Skeleton,
    pose::{LocalPose, blend_local_poses, sample_local_pose, solve_local_pose},
};
use reachin_core::{AccessoryGeometryKey, GarmentCutTemplate, OpenPbrSurface, StockingSilhouette};
use reachin_geometry::{AccessoryPartMesh, GarmentVertex, generate_stocking_assets_for_body};
use wgpu::util::DeviceExt;

use crate::{MeshStats, SharedViewportState};

mod kinematic_area;
mod optical_diagnostic;
use kinematic_area::KinematicArea;
pub use optical_diagnostic::{OpticalDiagnosticPair, capture_optical_diagnostic_pair};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    position: [f32; 3],
    normal: [f32; 3],
    tangent: [f32; 4],
    uv: [f32; 2],
    stretch: f32,
    s_param: f32,
    joints: [u32; 4],
    weights: [f32; 4],
    metric: [f32; 4],
    gap: f32,
    posed_area: f32,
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
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SkinUniforms {
    joints: [[[f32; 4]; 4]; 16],
    feet_xz: [f32; 4],
    joint_flex: [f32; 4],
    mannequin_flags: [u32; 4],
    ankle_flex: [f32; 4],
    leg_joints: [[f32; 4]; 6],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    base_color: [f32; 4],
    skin_color: [f32; 4],
    params_a: [f32; 4],
    params_b: [f32; 4],
    params_c: [f32; 4],
    top_dye: [f32; 4],
    motif_dye: [f32; 4],
    pbr_spec: [f32; 4],
    pbr_coat: [f32; 4],
    pbr_fuzz: [f32; 4],
    pbr_ext: [f32; 4],
    flags: [u32; 4],
    extra_flags: [u32; 4],
    fabric: [f32; 4],
    winding: [[f32;4];9],
    loads: [[f32;4];65],
    pbr_controls: [f32; 4], // primary specular weight, explicit anisotropy flag, zw reserved
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct RenderExt {
    light_view_proj: [[f32; 4]; 4],
    viewport_size: [f32; 4],
    fx_params: [f32; 4],
    shadow_params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PostUniforms {
    params: [f32; 4],
    flags: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct BloomUniforms {
    params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SssUniforms {
    params: [f32; 4],
}

const SHADOW_MAP_SIZE: u32 = 2048;
const BLOOM_MIPS: usize = 5;
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const HAS_WELT_FLAG: u32 = 2;
const HDR_LINEAR_FLAG: u32 = 512;
const SSS_SKIN_MASK_FLAG: u32 = 1024;

fn key_light_dir(lighting: reachin_core::LightingPreset) -> glam::Vec3 {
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

fn light_view_proj(lighting: reachin_core::LightingPreset) -> [[f32; 4]; 4] {
    let dir = key_light_dir(lighting);
    let target = glam::Vec3::new(0.0, 0.50, 0.0);
    let eye = target + dir * 2.0;
    let view = Mat4::look_at_rh(eye, target, glam::Vec3::Y);
    let proj = Mat4::orthographic_rh(-0.85, 0.85, -0.85, 0.85, 0.1, 3.5);
    (proj * view).to_cols_array_2d()
}

struct MeshBuffers {
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
    index_count: u32,
    kinematic_area: Option<KinematicArea>,
}

struct Pipelines {
    format: wgpu::TextureFormat,
    shadow: wgpu::RenderPipeline,
    backdrop_hdr: wgpu::RenderPipeline,
    floor_hdr: wgpu::RenderPipeline,
    body_hdr: wgpu::RenderPipeline,
    stocking_hdr: wgpu::RenderPipeline,
    stocking_backface_hdr: wgpu::RenderPipeline,
    flyaway_hdr: wgpu::RenderPipeline,
    accessory_hdr: wgpu::RenderPipeline,
    stocking: wgpu::RenderPipeline,
    accessory: wgpu::RenderPipeline,
    tonemap_blit: wgpu::RenderPipeline,
    post_fx: wgpu::RenderPipeline,
    bloom_prefilter: wgpu::RenderPipeline,
    bloom_down: wgpu::RenderPipeline,
    bloom_up: wgpu::RenderPipeline,
    skin_sss: wgpu::RenderPipeline,
}

struct AccessoryDrawBatch {
    item_id: String,
    is_hardware: bool,
    mesh: MeshBuffers,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

#[derive(PartialEq)]
struct MeshKey {
    body_source: Result<BodySource, String>,
    body_revision: u64,
    silhouette: StockingSilhouette,
    contact: crate::ContactMeshKey,
    accessories_geo: Vec<AccessoryGeometryKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct IblCacheKey {
    lighting: reachin_core::LightingPreset,
    local_revision: Option<u64>,
    rotation_bits: u32,
    exposure_bits: u32,
}

/// Pure `wgpu 30` renderer for the ReachinStockings 3D viewport.
/// Decoupled from NSH so it can run inside `nsh-gpu`, Tauri, egui, or headless tests.
pub struct StockingRenderer {
    state: SharedViewportState,
    skeleton: Skeleton,
    shader: Option<wgpu::ShaderModule>,
    bind_group_layout: Option<wgpu::BindGroupLayout>,
    body_uniform: Option<wgpu::Buffer>,
    stocking_uniform: Option<wgpu::Buffer>,
    stocking_hdr_uniform: Option<wgpu::Buffer>,
    skin_uniform: Option<wgpu::Buffer>,
    body_bg: Option<wgpu::BindGroup>,
    stocking_bg: Option<wgpu::BindGroup>,
    stocking_hdr_bg: Option<wgpu::BindGroup>,
    ext_bgl: Option<wgpu::BindGroupLayout>,
    ext_uniform: Option<wgpu::Buffer>,
    ext_uniform_back: Option<wgpu::Buffer>,
    ext_bg: Option<wgpu::BindGroup>,
    ext_bg_back: Option<wgpu::BindGroup>,
    ext_bg_shadow: Option<wgpu::BindGroup>,
    shadow_dummy_view: Option<wgpu::TextureView>,
    shadow_texture: Option<wgpu::Texture>,
    shadow_view: Option<wgpu::TextureView>,
    shadow_sampler: Option<wgpu::Sampler>,
    scene_hdr_tex: Option<wgpu::Texture>,
    scene_hdr_view: Option<wgpu::TextureView>,
    scene_bg_tex: Option<wgpu::Texture>,
    scene_bg_view: Option<wgpu::TextureView>,
    scene_sampler: Option<wgpu::Sampler>,
    env_texture: Option<wgpu::Texture>,
    env_view: Option<wgpu::TextureView>,
    env_sampler: Option<wgpu::Sampler>,
    uploaded_ibl_key: Option<IblCacheKey>,
    post_shader: Option<wgpu::ShaderModule>,
    post_bgl: Option<wgpu::BindGroupLayout>,
    post_uniform: Option<wgpu::Buffer>,
    post_bg_hdr: Option<wgpu::BindGroup>,
    post_bg_hdr_nobloom: Option<wgpu::BindGroup>,
    post_bg_bg: Option<wgpu::BindGroup>,
    bloom_shader: Option<wgpu::ShaderModule>,
    bloom_bgl: Option<wgpu::BindGroupLayout>,
    bloom_dummy_view: Option<wgpu::TextureView>,
    bloom_textures: [Option<wgpu::Texture>; BLOOM_MIPS],
    bloom_views: [Option<wgpu::TextureView>; BLOOM_MIPS],
    bloom_down_bgs: Vec<wgpu::BindGroup>,
    bloom_up_bgs: Vec<wgpu::BindGroup>,
    sss_shader: Option<wgpu::ShaderModule>,
    sss_bgl: Option<wgpu::BindGroupLayout>,
    sss_uniform: Option<wgpu::Buffer>,
    sss_bg: Option<wgpu::BindGroup>,
    pipelines: Option<Pipelines>,
    depth_texture: Option<wgpu::Texture>,
    depth_view: Option<wgpu::TextureView>,
    depth_size: (u32, u32),
    body_mesh: Option<MeshBuffers>,
    stocking_mesh: Option<MeshBuffers>,
    accessory_batches: Vec<AccessoryDrawBatch>,
    knit_view: Option<wgpu::TextureView>,
    knit_sampler: Option<wgpu::Sampler>,
    cached_body_profile: Option<(BodySource, u64, SharedBodyProfile)>,
    uploaded_mesh_key: Option<MeshKey>,
    yarn_spec:Option<reachin_core::industrial::IndustrialSpec>,
    winding:reachin_core::covered::Table,
    loads: [[f32;4];65],
    uploaded_recipe_rev: u64,
    last_local_pose: Option<LocalPose>,
    transition_from_local: Option<LocalPose>,
    active_transition_id: u64,
    dynamic_assets: Option<reachin_geometry::StockingAssetSet>,
    dynamic_solver: Option<reachin_geometry::dynamics::LocalDynamicSolver>,
    dynamic_mesh_scratch: Option<reachin_geometry::GeneratedMesh>,
    dynamic_reset_rev: u64,
    dynamic_config: Option<reachin_core::dynamics::DynamicConfig>,
    dynamic_last_wall_sec: Option<f32>,
}

impl StockingRenderer {
    pub fn new(state: SharedViewportState) -> Self {
        Self {
            state,
            skeleton: Skeleton::ue5_lower_body_reference(),
            shader: None,
            bind_group_layout: None,
            body_uniform: None,
            stocking_uniform: None,
            stocking_hdr_uniform: None,
            skin_uniform: None,
            body_bg: None,
            stocking_bg: None,
            stocking_hdr_bg: None,
            ext_bgl: None,
            ext_uniform: None,
            ext_uniform_back: None,
            ext_bg: None,
            ext_bg_back: None,
            ext_bg_shadow: None,
            shadow_dummy_view: None,
            shadow_texture: None,
            shadow_view: None,
            shadow_sampler: None,
            scene_hdr_tex: None,
            scene_hdr_view: None,
            scene_bg_tex: None,
            scene_bg_view: None,
            scene_sampler: None,
            env_texture: None,
            env_view: None,
            env_sampler: None,
            uploaded_ibl_key: None,
            post_shader: None,
            post_bgl: None,
            post_uniform: None,
            post_bg_hdr: None,
            post_bg_hdr_nobloom: None,
            post_bg_bg: None,
            bloom_shader: None,
            bloom_bgl: None,
            bloom_dummy_view: None,
            bloom_textures: [const { None }; BLOOM_MIPS],
            bloom_views: [const { None }; BLOOM_MIPS],
            bloom_down_bgs: Vec::new(),
            bloom_up_bgs: Vec::new(),
            sss_shader: None,
            sss_bgl: None,
            sss_uniform: None,
            sss_bg: None,
            pipelines: None,
            depth_texture: None,
            depth_view: None,
            depth_size: (0, 0),
            body_mesh: None,
            stocking_mesh: None,
            accessory_batches: Vec::new(),
            knit_view: None,
            knit_sampler: None,
            cached_body_profile: None,
            uploaded_mesh_key: None,
            yarn_spec:None,
            winding:Default::default(),
            loads: [[0.;4];65],
            uploaded_recipe_rev: 0,
            last_local_pose: None,
            transition_from_local: None,
            active_transition_id: 0,
            dynamic_assets: None,
            dynamic_solver: None,
            dynamic_mesh_scratch: None,
            dynamic_reset_rev: 0,
            dynamic_config: None,
            dynamic_last_wall_sec: None,
        }
    }

    fn upload_knit_atlas(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        use reachin_core::knit::{LAYERS, MIPS, SIZE, atlas};

        let atlas = atlas();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_knit_atlas"),
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: LAYERS,
            },
            mip_level_count: MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for layer in 0..LAYERS {
            for mip in 0..MIPS {
                let size = SIZE >> mip;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    atlas.pixels(layer, mip),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reachin_stocking_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/stocking.wgsl").into()),
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reachin_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let init_u = Uniforms {
            fabric: [0.; 4],
            winding:[[0.;4];9],
            loads: [[0.;4];65],
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0, 0.5, 1.5, 1.0],
            base_color: [0.05, 0.05, 0.06, 20.0],
            skin_color: [0.89, 0.72, 0.62, 48.0],
            params_a: [0.45, 0.25, 1.35, 0.78],
            params_b: [0.065, 3.0, 0.22, 0.35],
            params_c: [1.0, 0.85, 0.0, 0.0],
            top_dye: [0.0; 4],
            motif_dye: [0.0; 4],
            pbr_spec: [0.45, 0.35, 0.65, 1.54],
            pbr_coat: [0.21, 0.24, 0.46, 1.50],
            pbr_fuzz: [0.51, 0.48, 0.50, 0.25],
            pbr_ext: [0.52, 0.030, 1.05, 1.0],
            pbr_controls: [1.0, 0.0, 0.0, 0.0],
            flags: [0, 0, 0, 0],
            extra_flags: [0, 0, 42, 0],
        };
        let init_skin = SkinUniforms {
            joints: [Mat4::IDENTITY.to_cols_array_2d(); 16],
            feet_xz: [0.098, 0.065, -0.098, 0.065],
            joint_flex: [0.0; 4],
            mannequin_flags: [0, 0, 0, 0],
            ankle_flex: [0.0; 4],
            leg_joints: reachin_body::SkinPalette::default().leg_joints,
        };

        let body_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_body_uniform"),
            contents: bytemuck::bytes_of(&init_u),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let stocking_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_stocking_uniform"),
            contents: bytemuck::bytes_of(&init_u),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let stocking_hdr_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_stocking_hdr_uniform"),
            contents: bytemuck::bytes_of(&init_u),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let skin_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_skin_uniform"),
            contents: bytemuck::bytes_of(&init_skin),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let knit_view = Self::upload_knit_atlas(device, queue);
        let knit_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("reachin_knit_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let make_group = |label, uniform: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: skin_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&knit_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&knit_sampler),
                    },
                ],
            })
        };
        let body_bg = make_group("reachin_body_bg", &body_uniform);
        let stocking_bg = make_group("reachin_stocking_bg", &stocking_uniform);
        let stocking_hdr_bg = make_group("reachin_stocking_hdr_bg", &stocking_hdr_uniform);

        let ext_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reachin_ext_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let init_ext = RenderExt {
            light_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            viewport_size: [1.0, 1.0, 1.0, 1.0],
            fx_params: [0.0, 0.0, 0.0, 1.0],
            shadow_params: [0.003, 0.55, 0.0, 0.0],
        };
        let ext_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_ext_uniform"),
            contents: bytemuck::bytes_of(&init_ext),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let ext_uniform_back = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_ext_uniform_back"),
            contents: bytemuck::bytes_of(&init_ext),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_shadow_map"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_shadow_dummy"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_dummy_view = shadow_dummy_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("reachin_shadow_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let scene_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("reachin_scene_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let env_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_env_ibl"),
            size: wgpu::Extent3d {
                width: crate::ibl::ENV_WIDTH,
                height: crate::ibl::ENV_HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: crate::ibl::ENV_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let env_view = env_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("reachin_env_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reachin_post_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reachin_post_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let init_post = PostUniforms {
            params: [0.0, 0.0, 1.5, 1.5],
            flags: [0, 1, 1, 0],
        };
        let post_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_post_uniform"),
            contents: bytemuck::bytes_of(&init_post),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bloom_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reachin_bloom_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/bloom.wgsl").into()),
        });
        let bloom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reachin_bloom_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let bloom_dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_bloom_dummy"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &bloom_dummy_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[0u8; 8],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let bloom_dummy_view = bloom_dummy_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let sss_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reachin_sss_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sss.wgsl").into()),
        });
        let sss_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reachin_sss_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let init_sss = SssUniforms {
            params: [1.0, 1.0, 0.0085, 0.52],
        };
        let sss_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_sss_uniform"),
            contents: bytemuck::bytes_of(&init_sss),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        self.shader = Some(shader);
        self.bind_group_layout = Some(bgl);
        self.body_uniform = Some(body_uniform);
        self.stocking_uniform = Some(stocking_uniform);
        self.stocking_hdr_uniform = Some(stocking_hdr_uniform);
        self.skin_uniform = Some(skin_uniform);
        self.body_bg = Some(body_bg);
        self.stocking_bg = Some(stocking_bg);
        self.stocking_hdr_bg = Some(stocking_hdr_bg);
        self.ext_bgl = Some(ext_bgl);
        self.ext_uniform = Some(ext_uniform);
        self.ext_uniform_back = Some(ext_uniform_back);
        self.shadow_texture = Some(shadow_texture);
        self.shadow_view = Some(shadow_view);
        self.shadow_dummy_view = Some(shadow_dummy_view);
        self.shadow_sampler = Some(shadow_sampler);
        self.scene_sampler = Some(scene_sampler);
        self.env_texture = Some(env_texture);
        self.env_view = Some(env_view);
        self.env_sampler = Some(env_sampler);
        self.uploaded_ibl_key = None;
        self.post_shader = Some(post_shader);
        self.post_bgl = Some(post_bgl);
        self.post_uniform = Some(post_uniform);
        self.bloom_shader = Some(bloom_shader);
        self.bloom_bgl = Some(bloom_bgl);
        self.bloom_dummy_view = Some(bloom_dummy_view);
        self.bloom_textures = [const { None }; BLOOM_MIPS];
        self.bloom_views = [const { None }; BLOOM_MIPS];
        self.bloom_down_bgs.clear();
        self.bloom_up_bgs.clear();
        self.sss_shader = Some(sss_shader);
        self.sss_bgl = Some(sss_bgl);
        self.sss_uniform = Some(sss_uniform);
        self.sss_bg = None;
        self.depth_size = (0, 0);
        self.scene_hdr_tex = None;
        self.scene_hdr_view = None;
        self.scene_bg_tex = None;
        self.scene_bg_view = None;
        self.ext_bg = None;
        self.ext_bg_back = None;
        self.ext_bg_shadow = None;
        self.post_bg_hdr = None;
        self.post_bg_hdr_nobloom = None;
        self.post_bg_bg = None;
        self.knit_view = Some(knit_view);
        self.knit_sampler = Some(knit_sampler);
        self.accessory_batches.clear();
        self.pipelines = None;
        self.uploaded_recipe_rev = 0;
        self.uploaded_mesh_key = None;

        self.upload_ibl(queue, reachin_core::LightingPreset::FashionSoftbox, None, 0, 0.0, 1.0);
    }

    fn upload_ibl(
        &mut self,
        queue: &wgpu::Queue,
        lighting: reachin_core::LightingPreset,
        local_hdri: Option<&crate::ibl::ExternalHdri>,
        hdri_revision: u64,
        rotation_deg: f32,
        exposure: f32,
    ) {
        let norm_rot = if rotation_deg.is_finite() {
            rotation_deg.rem_euclid(360.0)
        } else {
            0.0
        };
        let norm_exp = if exposure.is_finite() {
            exposure.clamp(0.1, 8.0)
        } else {
            1.0
        };
        let key = IblCacheKey {
            lighting,
            local_revision: local_hdri.map(|_| hdri_revision),
            rotation_bits: if local_hdri.is_some() { norm_rot.to_bits() } else { 0 },
            exposure_bits: if local_hdri.is_some() { norm_exp.to_bits() } else { 0 },
        };
        if self.uploaded_ibl_key.as_ref() == Some(&key) {
            return;
        }
        let Some(tex) = &self.env_texture else {
            return;
        };
        let mips = match local_hdri {
            Some(image) => crate::ibl::build_hdri_ibl_mips(image, norm_rot, norm_exp),
            None => crate::ibl::build_studio_ibl_mips(lighting),
        };
        for (mip, bytes) in mips.iter().enumerate() {
            let w = (crate::ibl::ENV_WIDTH >> mip).max(1);
            let h = (crate::ibl::ENV_HEIGHT >> mip).max(1);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: tex,
                    mip_level: mip as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 8),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.uploaded_ibl_key = Some(key);
    }

    fn ensure_pipelines(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self
            .pipelines
            .as_ref()
            .is_some_and(|p| p.format == format)
        {
            return;
        }
        let Some(shader) = &self.shader else { return };
        let Some(bgl) = &self.bind_group_layout else {
            return;
        };
        let Some(ext_bgl) = &self.ext_bgl else { return };
        let Some(post_shader) = &self.post_shader else {
            return;
        };
        let Some(post_bgl) = &self.post_bgl else { return };
        let Some(bloom_shader) = &self.bloom_shader else {
            return;
        };
        let Some(bloom_bgl) = &self.bloom_bgl else {
            return;
        };
        let Some(sss_shader) = &self.sss_shader else {
            return;
        };
        let Some(sss_bgl) = &self.sss_bgl else { return };

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("reachin_pipe_layout"),
            bind_group_layouts: &[Some(bgl), Some(ext_bgl)],
            immediate_size: 0,
        });
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("reachin_post_layout"),
            bind_group_layouts: &[Some(post_bgl)],
            immediate_size: 0,
        });
        let bloom_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("reachin_bloom_layout"),
            bind_group_layouts: &[Some(bloom_bgl)],
            immediate_size: 0,
        });
        let sss_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("reachin_sss_layout"),
            bind_group_layouts: &[Some(sss_bgl)],
            immediate_size: 0,
        });

        let vertex_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 40,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 52,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 56,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Uint32x4,
                },
                wgpu::VertexAttribute {
                    offset: 104,
                    shader_location: 9,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 108,
                    shader_location: 10,
                    format: wgpu::VertexFormat::Float32,
                },
                wgpu::VertexAttribute {
                    offset: 88,
                    shader_location: 8,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 72,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        })];

        let make_pipe_fmt = |label: &str,
                             target_fmt: wgpu::TextureFormat,
                             vs_entry: &str,
                             fs_entry: &str,
                             blend: Option<wgpu::BlendState>,
                             depth_write: bool,
                             cull_mode: Option<wgpu::Face>,
                             bias: wgpu::DepthBiasState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs_entry),
                    buffers: &vertex_buffers,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs_entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_fmt,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias,
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let make_studio_pipe_fmt = |label: &str,
                                    target_fmt: wgpu::TextureFormat,
                                    vs_entry: &str,
                                    fs_entry: &str,
                                    blend: Option<wgpu::BlendState>,
                                    depth_compare: wgpu::CompareFunction| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs_entry),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs_entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_fmt,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(depth_compare),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let make_post_pipe = |label: &str, fs_entry: &str, use_depth: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&post_layout),
                vertex: wgpu::VertexState {
                    module: post_shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: post_shader,
                    entry_point: Some(fs_entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: use_depth.then_some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("reachin_shadow_pipe"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_shadow"),
                buffers: &vertex_buffers,
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let stock_bias = wgpu::DepthBiasState {
            constant: -2,
            slope_scale: -1.5,
            clamp: 0.0,
        };
        let acc_bias = wgpu::DepthBiasState {
            constant: -4,
            slope_scale: -2.0,
            clamp: 0.0,
        };

        let backdrop_hdr = make_studio_pipe_fmt(
            "reachin_backdrop_hdr_pipe",
            HDR_FORMAT,
            "vs_backdrop",
            "fs_backdrop",
            Some(wgpu::BlendState::REPLACE),
            wgpu::CompareFunction::Always,
        );
        let floor_hdr = make_studio_pipe_fmt(
            "reachin_floor_hdr_pipe",
            HDR_FORMAT,
            "vs_floor",
            "fs_floor",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            wgpu::CompareFunction::LessEqual,
        );
        let body_hdr = make_pipe_fmt(
            "reachin_body_hdr_pipe",
            HDR_FORMAT,
            "vs_main",
            "fs_main",
            Some(wgpu::BlendState::REPLACE),
            true,
            None,
            wgpu::DepthBiasState::default(),
        );
        let stocking_hdr = make_pipe_fmt(
            "reachin_stocking_hdr_pipe",
            HDR_FORMAT,
            "vs_main",
            "fs_main",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            true,
            Some(wgpu::Face::Back),
            stock_bias,
        );
        let stocking_backface_hdr = make_pipe_fmt(
            "reachin_stocking_backface_hdr_pipe",
            HDR_FORMAT,
            "vs_main",
            "fs_main",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            false,
            Some(wgpu::Face::Front),
            stock_bias,
        );
        let flyaway_hdr = make_pipe_fmt(
            "reachin_flyaway_hdr_pipe",
            HDR_FORMAT,
            "vs_flyaway",
            "fs_flyaway",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            false,
            None,
            wgpu::DepthBiasState::default(),
        );
        let accessory_hdr = make_pipe_fmt(
            "reachin_accessory_hdr_pipe",
            HDR_FORMAT,
            "vs_main",
            "fs_accessory",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            true,
            None,
            acc_bias,
        );
        let stocking = make_pipe_fmt(
            "reachin_stocking_pipe",
            format,
            "vs_main",
            "fs_main",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            true,
            None,
            stock_bias,
        );
        let accessory = make_pipe_fmt(
            "reachin_accessory_pipe",
            format,
            "vs_main",
            "fs_accessory",
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            true,
            None,
            acc_bias,
        );
        let tonemap_blit = make_post_pipe("reachin_tonemap_blit_pipe", "fs_tonemap_blit", true);
        let post_fx = make_post_pipe("reachin_post_fx_pipe", "fs_post", false);

        let make_bloom_pipe = |label: &str, fs_entry: &str, blend: wgpu::BlendState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&bloom_layout),
                vertex: wgpu::VertexState {
                    module: bloom_shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: bloom_shader,
                    entry_point: Some(fs_entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let bloom_prefilter = make_bloom_pipe(
            "reachin_bloom_prefilter_pipe",
            "fs_bloom_prefilter_down",
            wgpu::BlendState::REPLACE,
        );
        let bloom_down = make_bloom_pipe(
            "reachin_bloom_down_pipe",
            "fs_bloom_down",
            wgpu::BlendState::REPLACE,
        );
        let bloom_up = make_bloom_pipe("reachin_bloom_up_pipe", "fs_bloom_up", additive);

        let skin_sss = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("reachin_skin_sss_pipe"),
            layout: Some(&sss_layout),
            vertex: wgpu::VertexState {
                module: sss_shader,
                entry_point: Some("vs_fullscreen"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: sss_shader,
                entry_point: Some("fs_skin_sss"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        self.pipelines = Some(Pipelines {
            format,
            shadow,
            backdrop_hdr,
            floor_hdr,
            body_hdr,
            stocking_hdr,
            stocking_backface_hdr,
            flyaway_hdr,
            accessory_hdr,
            stocking,
            accessory,
            tonemap_blit,
            post_fx,
            bloom_prefilter,
            bloom_down,
            bloom_up,
            skin_sss,
        });
    }

    fn ensure_depth(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.depth_size == (w, h)
            && self.depth_view.is_some()
            && self.scene_hdr_view.is_some()
            && self.scene_bg_view.is_some()
            && self.ext_bg.is_some()
            && self.post_bg_hdr.is_some()
        {
            return;
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_depth"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

        let scene_hdr_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_scene_hdr"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let scene_hdr_view = scene_hdr_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let scene_bg_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reachin_scene_bg"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let scene_bg_view = scene_bg_tex.create_view(&wgpu::TextureViewDescriptor::default());

        if let (
            Some(ext_bgl),
            Some(shadow_view),
            Some(shadow_dummy_view),
            Some(shadow_sampler),
            Some(env_view),
            Some(env_sampler),
            Some(ext_uniform),
            Some(ext_uniform_back),
        ) = (
            &self.ext_bgl,
            &self.shadow_view,
            &self.shadow_dummy_view,
            &self.shadow_sampler,
            &self.env_view,
            &self.env_sampler,
            &self.ext_uniform,
            &self.ext_uniform_back,
        ) {
            let make_ext_bg = |label, sh_view: &wgpu::TextureView, buf: &wgpu::Buffer| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: ext_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(sh_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(shadow_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&scene_bg_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(env_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(env_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: buf.as_entire_binding(),
                        },
                    ],
                })
            };
            self.ext_bg = Some(make_ext_bg("reachin_ext_bg", shadow_view, ext_uniform));
            self.ext_bg_back = Some(make_ext_bg("reachin_ext_bg_back", shadow_view, ext_uniform_back));
            self.ext_bg_shadow = Some(make_ext_bg("reachin_ext_bg_shadow", shadow_dummy_view, ext_uniform));
        }

        if let (
            Some(bloom_bgl),
            Some(scene_sampler),
        ) = (&self.bloom_bgl, &self.scene_sampler) {
            let mut textures: [Option<wgpu::Texture>; BLOOM_MIPS] = [const { None }; BLOOM_MIPS];
            let mut views: [Option<wgpu::TextureView>; BLOOM_MIPS] = [const { None }; BLOOM_MIPS];
            let mut sizes = [(1u32, 1u32); BLOOM_MIPS];
            for mip in 0..BLOOM_MIPS {
                let bw = (w >> (mip + 1)).max(1);
                let bh = (h >> (mip + 1)).max(1);
                sizes[mip] = (bw, bh);
                let btex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("reachin_bloom_mip"),
                    size: wgpu::Extent3d {
                        width: bw,
                        height: bh,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let bview = btex.create_view(&wgpu::TextureViewDescriptor::default());
                textures[mip] = Some(btex);
                views[mip] = Some(bview);
            }

            let make_bloom_bg = |label, src_view: &wgpu::TextureView, params: [f32; 4]| {
                let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("reachin_bloom_uniform"),
                    contents: bytemuck::bytes_of(&BloomUniforms { params }),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: bloom_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(src_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(scene_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: ubuf.as_entire_binding(),
                        },
                    ],
                })
            };

            let mut down_bgs = Vec::with_capacity(BLOOM_MIPS);
            // mip 0 reads from scene_hdr with soft-knee threshold + Karis filter.
            down_bgs.push(make_bloom_bg(
                "reachin_bloom_down_0",
                &scene_hdr_view,
                [1.0 / w as f32, 1.0 / h as f32, 0.78, 0.38],
            ));
            for mip in 1..BLOOM_MIPS {
                let (sw, sh) = sizes[mip - 1];
                down_bgs.push(make_bloom_bg(
                    "reachin_bloom_down_n",
                    views[mip - 1].as_ref().unwrap(),
                    [1.0 / sw as f32, 1.0 / sh as f32, 0.0, 0.0],
                ));
            }
            let mut up_bgs = Vec::with_capacity(BLOOM_MIPS - 1);
            // Upsample order: (4->3), (3->2), (2->1), (1->0)
            for mip in (1..BLOOM_MIPS).rev() {
                let (sw, sh) = sizes[mip];
                up_bgs.push(make_bloom_bg(
                    "reachin_bloom_up_n",
                    views[mip].as_ref().unwrap(),
                    [1.0 / sw as f32, 1.0 / sh as f32, 1.0, 0.85],
                ));
            }
            self.bloom_textures = textures;
            self.bloom_views = views;
            self.bloom_down_bgs = down_bgs;
            self.bloom_up_bgs = up_bgs;
        }

        if let (
            Some(post_bgl),
            Some(scene_sampler),
            Some(post_uniform),
            Some(dummy_depth),
            Some(bloom_dummy_view),
        ) = (
            &self.post_bgl,
            &self.scene_sampler,
            &self.post_uniform,
            &self.shadow_dummy_view,
            &self.bloom_dummy_view,
        ) {
            let make_post_bg =
                |label,
                 color_view: &wgpu::TextureView,
                 d_view: &wgpu::TextureView,
                 b_view: &wgpu::TextureView| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some(label),
                        layout: post_bgl,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(color_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(scene_sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::TextureView(d_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: post_uniform.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::TextureView(b_view),
                            },
                        ],
                    })
                };
            let bloom_top = self.bloom_views[0].as_ref().unwrap_or(bloom_dummy_view);
            self.post_bg_hdr = Some(make_post_bg(
                "reachin_post_bg_hdr",
                &scene_hdr_view,
                &view,
                bloom_top,
            ));
            self.post_bg_hdr_nobloom = Some(make_post_bg(
                "reachin_post_bg_hdr_nobloom",
                &scene_hdr_view,
                &view,
                bloom_dummy_view,
            ));
            self.post_bg_bg = Some(make_post_bg(
                "reachin_post_bg_bg",
                &scene_bg_view,
                dummy_depth,
                bloom_dummy_view,
            ));
        }

        if let (Some(sss_bgl), Some(scene_sampler), Some(sss_uniform)) =
            (&self.sss_bgl, &self.scene_sampler, &self.sss_uniform)
        {
            self.sss_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("reachin_sss_bg"),
                layout: sss_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&scene_bg_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(scene_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: sss_uniform.as_entire_binding(),
                    },
                ],
            }));
        }

        self.depth_texture = Some(tex);
        self.depth_view = Some(view);
        self.scene_hdr_tex = Some(scene_hdr_tex);
        self.scene_hdr_view = Some(scene_hdr_view);
        self.scene_bg_tex = Some(scene_bg_tex);
        self.scene_bg_view = Some(scene_bg_view);
        self.depth_size = (w, h);
    }

    fn upload_mesh(
        device: &wgpu::Device,
        verts: &[GarmentVertex],
        indices: &[u32],
        garment: bool,
        contact: Option<&reachin_geometry::contact::Contact>,
    ) -> MeshBuffers {
        let mut gpu_verts: Vec<GpuVertex> = verts.iter().map(GpuVertex::from).collect();
        if garment {
            let metrics = reachin_geometry::strain::vertex_metrics(verts, indices);
            for (v, metric) in gpu_verts.iter_mut().zip(metrics) {
                v.metric = metric;
                v.posed_area = metric[3];
            }
        }
        if let Some(c) = contact {
            for (v, &h) in gpu_verts.iter_mut().zip(&c.gap) { v.gap = h; }
        }
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_vb"),
            contents: bytemuck::cast_slice(&gpu_verts),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_ib"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        MeshBuffers {
            vertex,
            index,
            index_count: indices.len() as u32,
            kinematic_area: garment.then(|| KinematicArea::new(gpu_verts)),
        }
    }

    fn discard_draw_meshes(&mut self) {
        self.body_mesh = None;
        self.stocking_mesh = None;
        self.accessory_batches.clear();
        self.dynamic_assets = None;
        self.dynamic_solver = None;
        self.dynamic_mesh_scratch = None;
        self.dynamic_last_wall_sec = None;
    }

    fn upload_accessory_batches(
        &mut self,
        device: &wgpu::Device,
        parts: &[AccessoryPartMesh],
    ) {
        self.accessory_batches.clear();
        let (Some(bgl), Some(skin_buf), Some(knit_view), Some(knit_sampler)) = (
            &self.bind_group_layout,
            &self.skin_uniform,
            &self.knit_view,
            &self.knit_sampler,
        ) else {
            return;
        };
        let zero_u = Uniforms {
            fabric: [0.0; 4],
            winding: [[0.0; 4]; 9],
            loads: [[0.0; 4]; 65],
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0; 4],
            base_color: [0.5, 0.5, 0.5, 0.0],
            skin_color: [0.0; 4],
            params_a: [0.0; 4],
            params_b: [0.0; 4],
            params_c: [0.0; 4],
            top_dye: [0.0; 4],
            motif_dye: [0.0; 4],
            pbr_spec: [0.5, 0.35, 0.2, 1.54],
            pbr_coat: [0.0, 0.2, 0.2, 1.50],
            pbr_fuzz: [0.9, 0.9, 0.9, 0.0],
            pbr_ext: [0.5, 1.0, 0.0, 0.0],
            pbr_controls: [1.0, 0.0, 0.0, 0.0],
            flags: [0; 4],
            extra_flags: [0; 4],
        };
        for part in parts {
            if part.mesh.indices.is_empty() {
                continue;
            }
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("reachin_acc_uniform"),
                contents: bytemuck::bytes_of(&zero_u),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("reachin_acc_bg"),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: skin_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(knit_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(knit_sampler),
                    },
                ],
            });
            let mesh = Self::upload_mesh(device, &part.mesh.vertices, &part.mesh.indices, false, None);
            self.accessory_batches.push(AccessoryDrawBatch {
                item_id: part.item_id.clone(),
                is_hardware: part.is_hardware,
                mesh,
                uniform,
                bind_group,
            });
        }
    }

    fn build_assets(
        &mut self,
        recipe: &reachin_core::Recipe,
        source: &BodySource,
        body_revision: u64,
    ) -> Result<reachin_geometry::StockingAssetSet, String> {
        let body = match &self.cached_body_profile {
            Some((cached, revision, profile)) if cached == source && *revision == body_revision => {
                profile.clone()
            }
            _ => {
                let profile = source.load()?;
                self.cached_body_profile = Some((source.clone(), body_revision, profile.clone()));
                profile
            }
        };
        self.skeleton = body.skeleton().clone();
        let assets = generate_stocking_assets_for_body(recipe, body.as_ref());
        if assets.lod0.indices.is_empty() {
            return Err("No garment triangles at this cut range on the selected body".to_owned());
        }
        Ok(assets)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let time_sec = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .anim_time_sec;
        self.render_with_time(device, queue, target, format, width, height, encoder, time_sec);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_with_time(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        encoder: &mut wgpu::CommandEncoder,
        time_sec: f32,
    ) {
        if self.shader.is_none() {
            self.prepare(device, queue);
        }
        self.ensure_pipelines(device, format);
        self.ensure_depth(device, width, height);

        let (
            recipe,
            camera,
            rev,
            body_revision,
            mesh_pending,
            from_pose,
            blend_t,
            transition_id,
            selected_acc_id,
            dyn_playing,
            dyn_paused,
            dyn_reset_rev,
            local_hdri,
            hdri_revision,
        ) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let blend_t = guard.advance_transition(time_sec);
            (
                guard.recipe.clone(),
                guard.camera,
                guard.recipe_revision,
                guard.body_revision,
                guard.body_mesh_pending,
                guard.prev_pose.clone(),
                blend_t,
                guard.transition_id,
                guard.selected_accessory_id.clone(),
                guard.dynamic_playing,
                guard.dynamic_paused,
                guard.dynamic_reset_rev,
                guard.local_hdri.clone(),
                guard.hdri_revision,
            )
        };

        let mesh_key = MeshKey {
            body_source: BodySource::from_recipe(&recipe),
            body_revision,
            silhouette: recipe.silhouette.clone(),
            contact: crate::contact_mesh_key(&recipe),
            accessories_geo: recipe.accessories_geometry_key(),
        };
        let mesh_changed = self.uploaded_mesh_key.as_ref() != Some(&mesh_key);
        let retry_failed = self.body_mesh.is_none() && rev != self.uploaded_recipe_rev;

        // A rapid cut A→B→A can leave the old key cached while the UI is
        // awaiting a result; pending must get a matching completion too.
        if mesh_changed || retry_failed || mesh_pending {
            let assets = mesh_key
                .body_source
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|source| self.build_assets(&recipe, source, body_revision));
            let (stats, body_mesh_error) = match assets {
                Ok(assets) => {
                    self.body_mesh = Some(Self::upload_mesh(
                        device,
                        &assets.body_preview.vertices,
                        &assets.body_preview.indices,
                        false,
                        None,
                    ));
                    self.stocking_mesh = Some(Self::upload_mesh(
                        device,
                        &assets.lod0.vertices,
                        &assets.lod0.indices,
                        true,
                        assets.contact.as_ref(),
                    ));
                    let accessory_tris: usize = assets
                        .accessories_lod0
                        .iter()
                        .map(|p| p.mesh.tri_count())
                        .sum();
                    self.upload_accessory_batches(device, &assets.accessories_lod0);
                    let stats = MeshStats {
                        lod0_tris: assets.lod0.tri_count(),
                        lod0_quads: assets.lod0.quad_count(),
                        lod1_tris: assets.lod1.tri_count(),
                        lod2_tris: assets.lod2.tri_count(),
                        accessory_tris,
                    };
                    self.dynamic_solver = None;
                    self.dynamic_mesh_scratch = None;
                    self.dynamic_last_wall_sec = None;
                    self.dynamic_assets = Some(assets);
                    (stats, None)
                }
                Err(err) => {
                    self.discard_draw_meshes();
                    self.cached_body_profile = None;
                    (MeshStats::default(), Some(err))
                }
            };
            let accepted = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.publish_mesh_result(
                    mesh_key.body_revision,
                    &mesh_key.body_source,
                    &mesh_key.silhouette,
                    &mesh_key.accessories_geo,
                    &mesh_key.contact,
                    stats,
                    body_mesh_error,
                )
            };
            if !accepted {
                // A newer recipe arrived during the mesh build. Discard the
                // draw meshes; the profile remains guarded by source + revision.
                self.discard_draw_meshes();
            }
            self.uploaded_mesh_key = Some(mesh_key);
        }
        self.uploaded_recipe_rev = rev;

        // Opt-in local knee/ankle VBD dynamic solver (#24).
        let active_dyn_cfg = crate::dynamic_config(&recipe);
        let mut dynamic_palette = None;
        let mut dynamic_override_pose: Option<reachin_core::PoseParams> = None;
        if let Some(cfg) = active_dyn_cfg {
            let need_init = self.dynamic_solver.is_none()
                || self.dynamic_config != Some(cfg)
                || self.dynamic_reset_rev != dyn_reset_rev;
            if need_init
                && let Some(assets) = &self.dynamic_assets
            {
                let solver = reachin_geometry::dynamics::LocalDynamicSolver::new(
                    assets,
                    &self.skeleton,
                    &recipe,
                    cfg,
                );
                self.dynamic_mesh_scratch = Some(assets.lod0.clone());
                self.dynamic_solver = Some(solver);
                self.dynamic_config = Some(cfg);
                self.dynamic_reset_rev = dyn_reset_rev;
                self.dynamic_last_wall_sec = None;
            }
            if let (Some(solver), Some(scratch)) =
                (&mut self.dynamic_solver, &mut self.dynamic_mesh_scratch)
            {
                // Fixed simulation ticks keep replay independent of render jitter.
                // Limit work to one tick per draw on slow hardware.
                const DT: f32 = 1. / 60.;
                let mut advanced = false;
                if dyn_playing && !dyn_paused {
                    let last = self.dynamic_last_wall_sec.unwrap_or(time_sec - DT);
                    if time_sec - last >= DT - 1e-6 || time_sec < last {
                        solver.step(DT);
                        self.dynamic_last_wall_sec =
                            Some((last + DT).clamp(time_sec - DT, time_sec));
                        advanced = true;
                    }
                } else {
                    self.dynamic_last_wall_sec = None;
                }
                let finished =
                    solver.time_sec() >= reachin_geometry::dynamics::SEQUENCE_DURATION_SEC;
                let (_, phase) = reachin_geometry::dynamics::sequence_pose(
                    &recipe.pose,
                    cfg.region,
                    solver.time_sec(),
                );
                if (advanced || need_init)
                    && let Some(mesh) = &self.stocking_mesh
                {
                    let gaps = solver.write_posed_mesh(scratch);
                    let mut gpu_verts: Vec<GpuVertex> =
                        scratch.vertices.iter().map(GpuVertex::from).collect();
                    let metrics = reachin_geometry::strain::vertex_metrics(
                        &scratch.vertices,
                        &scratch.indices,
                    );
                    for ((v, metric), gap) in gpu_verts.iter_mut().zip(metrics).zip(gaps) {
                        v.metric = metric;
                        v.gap = gap;
                    }
                    queue.write_buffer(&mesh.vertex, 0, bytemuck::cast_slice(&gpu_verts));
                }
                let summary = solver.summarize("live", phase);
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.dynamic_time_sec = solver.time_sec();
                if finished {
                    guard.dynamic_paused = true;
                }
                guard.dynamic_status = format!(
                    "{} · {:.2}s · 滑移 {:.2}mm · 穿透 {:.3}mm · 褶皱 {:.2}mm",
                    phase.label(),
                    solver.time_sec(),
                    summary.max_slip_mm,
                    summary.max_penetration_mm,
                    summary.compression_wrinkle_max_mm,
                );
                dynamic_override_pose = Some(solver.current_pose().clone());
                dynamic_palette = Some(solver.current_palette());
            }
        } else if self.dynamic_solver.is_some() {
            self.dynamic_solver = None;
            self.dynamic_mesh_scratch = None;
            self.dynamic_config = None;
            self.dynamic_last_wall_sec = None;
            if let Some(assets) = &self.dynamic_assets {
                self.stocking_mesh = Some(Self::upload_mesh(
                    device,
                    &assets.lod0.vertices,
                    &assets.lod0.indices,
                    true,
                    assets.contact.as_ref(),
                ));
            }
        }

        if transition_id != self.active_transition_id {
            self.active_transition_id = transition_id;
            if blend_t < 1.0 {
                let skel_joints = self.skeleton.joint_count();
                let snapshot = self
                    .last_local_pose
                    .clone()
                    .filter(|lp| lp.rotations.len() == skel_joints)
                    .unwrap_or_else(|| sample_local_pose(&self.skeleton, &from_pose, time_sec));
                self.transition_from_local = Some(snapshot);
            } else {
                self.transition_from_local = None;
            }
        }

        let to_local = if let Some(ref dyn_pose) = dynamic_override_pose {
            sample_local_pose(&self.skeleton, dyn_pose, 0.0)
        } else {
            sample_local_pose(&self.skeleton, &recipe.pose, time_sec)
        };
        let dynamic_pre_posed = dynamic_palette.is_some();
        let current_local = if !dynamic_pre_posed && blend_t < 1.0 {
            let from_local = self
                .transition_from_local
                .as_ref()
                .filter(|lp| lp.rotations.len() == to_local.rotations.len())
                .cloned()
                .unwrap_or_else(|| sample_local_pose(&self.skeleton, &from_pose, time_sec));
            blend_local_poses(&from_local, &to_local, blend_t)
        } else {
            self.transition_from_local = None;
            to_local
        };
        let palette = dynamic_palette.unwrap_or_else(|| solve_local_pose(&self.skeleton, &current_local));
        self.last_local_pose = Some(current_local);
        let fabric_reference = reachin_core::strain::Reference::from_recipe(&recipe);
        // Far-area smoothing is only consumed by measured plain sheer optics.
        if !dynamic_pre_posed
            && fabric_reference.is_some()
            && recipe.textile.weave_type == reachin_core::WeaveType::PlainSheerNylon
            && let Some(assets) = &self.dynamic_assets
            && let Some(mesh) = &mut self.stocking_mesh
            && let Some(area) = &mut mesh.kinematic_area
            && area.update(&assets.lod0, &palette)
        {
            queue.write_buffer(&mesh.vertex, 0, bytemuck::cast_slice(area.vertices()));
        }
        let skin_u = SkinUniforms {
            joints: palette.matrices,
            feet_xz: [
                palette.foot_l_xz[0],
                palette.foot_l_xz[1],
                palette.foot_r_xz[0],
                palette.foot_r_xz[1],
            ],
            joint_flex: palette.joint_flex,
            mannequin_flags: [recipe.pose.mannequin_finish.as_u32(), 0, 0, 0],
            ankle_flex: palette.ankle_flex,
            leg_joints: palette.leg_joints,
        };
        if let Some(buf) = &self.skin_uniform {
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&skin_u));
        }

        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let view_proj = camera.view_proj(aspect).to_cols_array_2d();
        let eye = camera.eye_position();
        let encode_srgb = !format.is_srgb();

        let mut base_flags = 0u32;
        if recipe.silhouette.has_welt() {
            base_flags |= HAS_WELT_FLAG;
        }
        if recipe.silhouette.lace_welt {
            base_flags |= 4;
        }
        if recipe.silhouette.back_seam {
            base_flags |= 8;
        }
        if recipe.textile.reinforced_toe {
            base_flags |= 16;
        }
        if recipe.textile.reinforced_heel {
            base_flags |= 32;
        }
        if recipe.textile.reinforced_gusset {
            base_flags |= 64;
        }
        if encode_srgb {
            base_flags |= 128;
        }

        let pbr = OpenPbrSurface::from_recipe(&recipe);

        let tex = &recipe.textile;
        let [tr, tg, tb] = tex.top_color.unwrap_or(pbr.base_color);
        let [pr, pg, pb] = tex.motif_dye();
        let [s_start, s_end] = recipe.silhouette.coverage_bounds();
        let fabric = fabric_reference.map_or([0.; 4], |r| {
            [r.metres[0], r.metres[1], r.frequency[0], r.frequency[1]]
        });
        if self.yarn_spec.as_ref() != Some(&recipe.industrial) {
            self.winding = reachin_core::covered::Table::from_spec(&recipe.industrial);
            self.loads = recipe
                .industrial
                .effective_tension_profile()
                .and_then(|t| t.table())
                .map_or([[0.; 4]; 65], |t| t.0);
            self.yarn_spec = Some(recipe.industrial.clone());
        }
        let winding_data = self.winding.0;
        let loads_data = self.loads;
        let make_uniform = |is_stocking: bool| Uniforms {
            winding: winding_data,
            loads: loads_data,
            fabric,
            view_proj,
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            base_color: [
                pbr.base_color[0],
                pbr.base_color[1],
                pbr.base_color[2],
                pbr.stocking_ext.denier,
            ],
            skin_color: [
                recipe.textile.skin_color[0],
                recipe.textile.skin_color[1],
                recipe.textile.skin_color[2],
                recipe.industrial.dpf_softness(),
            ],
            params_a: [
                recipe.textile.sheen,
                recipe.textile.oiliness,
                pbr.stocking_ext.stretch_power,
                s_end,
            ],
            params_b: [
                recipe.silhouette.welt_height,
                recipe.style.npr_steps,
                recipe.style.stylized_highlight_width,
                recipe.style.rim_strength,
            ],
            params_c: [
                recipe.textile.pattern_scale,
                recipe.textile.pattern_opacity,
                recipe.textile.damage_runs,
                s_start,
            ],
            top_dye: [tr, tg, tb, tex.fiber_relief],
            motif_dye: [pr, pg, pb, tex.yarn_variation],
            pbr_spec: [
                pbr.base_diffuse_roughness,
                pbr.specular_roughness,
                pbr.specular_roughness_anisotropy,
                pbr.specular_ior,
            ],
            pbr_coat: [
                pbr.coat_weight,
                pbr.coat_roughness,
                pbr.coat_darkening,
                pbr.coat_ior,
            ],
            pbr_fuzz: [
                pbr.fuzz_color[0],
                pbr.fuzz_color[1],
                pbr.fuzz_color[2],
                pbr.fuzz_weight,
            ],
            pbr_ext: [
                pbr.fuzz_roughness,
                pbr.stocking_ext.absorption_k,
                pbr.stocking_ext.fresnel_beta,
                1.0,
            ],
            pbr_controls: [
                pbr.specular_weight,
                if recipe.textile.specular_anisotropy_override
                    .is_some_and(|value| (0.0..=1.0).contains(&value)) { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
            flags: [
                recipe.textile.weave_type.as_u32(),
                recipe.style.profile.as_u32(),
                recipe.style.debug_view.as_u32(),
                base_flags
                    | if is_stocking { 1 } else { 0 }
                    | if is_stocking && dynamic_pre_posed { 256 } else { 0 },
            ],
            extra_flags: [
                recipe.textile.pattern.as_u32(),
                recipe.style.lighting.as_u32(),
                recipe.textile.damage_seed,
                1u32,
            ],
        };

        self.upload_ibl(
            queue,
            recipe.style.lighting,
            local_hdri.as_deref(),
            hdri_revision,
            recipe.style.env_hdri_rotation_deg,
            recipe.style.env_hdri_exposure,
        );

        let is_shaded = recipe.style.debug_view == reachin_core::DebugViewMode::Shaded;
        let is_hdr_probe = format == HDR_FORMAT;
        let is_hdr_beauty = is_shaded && !is_hdr_probe;
        let use_skin_sss = is_hdr_beauty
            && recipe.pose.mannequin_finish == reachin_core::MannequinFinish::NaturalSkin
            && recipe.style.profile == reachin_core::StyleProfile::PhotorealPbr
            && self.body_mesh.is_some()
            && self.sss_bg.is_some();
        let lvp = light_view_proj(recipe.style.lighting);
        let w_f = width.max(1) as f32;
        let h_f = height.max(1) as f32;
        let ext_front = RenderExt {
            light_view_proj: lvp,
            viewport_size: [w_f, h_f, 1.0 / w_f, 1.0 / h_f],
            fx_params: [
                recipe.style.macro_dof,
                recipe.style.bloom_strength,
                recipe.style.flyaway_fuzz,
                1.0,
            ],
            shadow_params: [0.003, if is_shaded { 0.55 } else { 0.0 }, if is_shaded { 1.0 } else { 0.0 }, 0.0],
        };
        let ext_back = RenderExt {
            shadow_params: [0.003, 0.55, 1.0, 1.0],
            ..ext_front
        };
        if let Some(buf) = &self.ext_uniform {
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&ext_front));
        }
        if let Some(buf) = &self.ext_uniform_back {
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&ext_back));
        }
        let post_u = PostUniforms {
            params: [
                recipe.style.macro_dof,
                recipe.style.bloom_strength,
                camera.distance,
                camera.distance,
            ],
            flags: [u32::from(encode_srgb), width.max(1), height.max(1), 0],
        };
        if let Some(buf) = &self.post_uniform {
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&post_u));
        }
        if let Some(buf) = &self.sss_uniform {
            let sss_u = SssUniforms {
                params: [1.0 / w_f, 1.0 / h_f, 0.0085, 0.52],
            };
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&sss_u));
        }

        if let Some(buf) = &self.body_uniform {
            let mut bu = make_uniform(false);
            if self.stocking_mesh.is_none() {
                bu.flags[3] &= !HAS_WELT_FLAG;
            }
            bu.flags[3] |= HDR_LINEAR_FLAG;
            if use_skin_sss {
                bu.flags[3] |= SSS_SKIN_MASK_FLAG;
            }
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&bu));
        }
        if let Some(buf) = &self.stocking_uniform {
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&make_uniform(true)));
        }
        if let Some(buf) = &self.stocking_hdr_uniform {
            let mut su = make_uniform(true);
            su.flags[3] |= HDR_LINEAR_FLAG;
            queue.write_buffer(buf, 0, bytemuck::bytes_of(&su));
        }

        // Refresh accessory OpenPBR uniforms every frame (zero mesh rebuild for material tweaks!).
        for batch in &self.accessory_batches {
            if let Some(item) = recipe.accessories.iter().find(|a| a.id == batch.item_id) {
                let mat = if batch.is_hardware {
                    item.effective_hardware_material()
                } else {
                    item.material.clone()
                };
                let acc_pbr = OpenPbrSurface::from_accessory_material(&mat, recipe.style.profile);
                let is_sel = selected_acc_id.as_deref() == Some(batch.item_id.as_str());
                let acc_u = Uniforms {
                    fabric: [0.0; 4],
                    winding: [[0.0; 4]; 9],
                    loads: [[0.0; 4]; 65],
                    view_proj,
                    camera_pos: [eye.x, eye.y, eye.z, 1.0],
                    base_color: [
                        acc_pbr.base_color[0],
                        acc_pbr.base_color[1],
                        acc_pbr.base_color[2],
                        acc_pbr.base_metalness,
                    ],
                    skin_color: [0.0; 4],
                    params_a: [0.0; 4],
                    params_b: [0.0; 4],
                    params_c: [0.0; 4],
                    top_dye: [0.0; 4],
                    motif_dye: [0.0; 4],
                    pbr_spec: [
                        acc_pbr.base_diffuse_roughness,
                        acc_pbr.specular_roughness,
                        acc_pbr.specular_roughness_anisotropy,
                        acc_pbr.specular_ior,
                    ],
                    pbr_coat: [
                        acc_pbr.coat_weight,
                        acc_pbr.coat_roughness,
                        acc_pbr.coat_darkening,
                        acc_pbr.coat_ior,
                    ],
                    pbr_fuzz: [
                        acc_pbr.fuzz_color[0],
                        acc_pbr.fuzz_color[1],
                        acc_pbr.fuzz_color[2],
                        acc_pbr.fuzz_weight,
                    ],
                    pbr_ext: [
                        acc_pbr.fuzz_roughness,
                        acc_pbr.geometry_opacity,
                        if mat.is_lace() { 1.0 } else { 0.0 },
                        if is_sel { 1.0 } else { 0.0 },
                    ],
                    pbr_controls: [acc_pbr.specular_weight, 0.0, 0.0, 0.0],
                    flags: [
                        0,
                        recipe.style.profile.as_u32(),
                        recipe.style.debug_view.as_u32(),
                        base_flags | if is_hdr_beauty { HDR_LINEAR_FLAG } else { 0 },
                    ],
                    extra_flags: [0, recipe.style.lighting.as_u32(), 0, 0],
                };
                queue.write_buffer(&batch.uniform, 0, bytemuck::bytes_of(&acc_u));
            }
        }

        let (
            Some(pipes),
            Some(depth_view),
            Some(shadow_view),
            Some(scene_hdr_tex),
            Some(scene_hdr_view),
            Some(scene_bg_tex),
            Some(body_bg),
            Some(stock_bg),
            Some(stock_hdr_bg),
            Some(ext_bg),
            Some(ext_bg_back),
            Some(ext_bg_shadow),
            Some(post_bg_hdr),
            Some(post_bg_hdr_nobloom),
            Some(post_bg_bg),
        ) = (
            &self.pipelines,
            &self.depth_view,
            &self.shadow_view,
            &self.scene_hdr_tex,
            &self.scene_hdr_view,
            &self.scene_bg_tex,
            &self.body_bg,
            &self.stocking_bg,
            &self.stocking_hdr_bg,
            &self.ext_bg,
            &self.ext_bg_back,
            &self.ext_bg_shadow,
            &self.post_bg_hdr,
            &self.post_bg_hdr_nobloom,
            &self.post_bg_bg,
        ) else {
            return;
        };

        let clear_color = wgpu::Color {
            r: 0.04,
            g: 0.045,
            b: 0.055,
            a: 1.0,
        };

        // Pass 1: Key-light shadow map (1024x1024 Depth32Float).
        {
            let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("reachin_shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            spass.set_pipeline(&pipes.shadow);
            spass.set_bind_group(1, ext_bg_shadow, &[]);
            if let Some(body) = &self.body_mesh {
                spass.set_bind_group(0, body_bg, &[]);
                spass.set_vertex_buffer(0, body.vertex.slice(..));
                spass.set_index_buffer(body.index.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..body.index_count, 0, 0..1);
            }
            for batch in &self.accessory_batches {
                spass.set_bind_group(0, &batch.bind_group, &[]);
                spass.set_vertex_buffer(0, batch.mesh.vertex.slice(..));
                spass.set_index_buffer(batch.mesh.index.slice(..), wgpu::IndexFormat::Uint32);
                spass.draw_indexed(0..batch.mesh.index_count, 0, 0..1);
            }
        }

        // Pass 2: Opaque linear-HDR scene (backdrop + floor + body) into scene_hdr.
        {
            let mut opass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("reachin_opaque_hdr_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            opass.set_pipeline(&pipes.backdrop_hdr);
            opass.set_bind_group(0, body_bg, &[]);
            opass.set_bind_group(1, ext_bg, &[]);
            opass.draw(0..3, 0..1);

            opass.set_pipeline(&pipes.floor_hdr);
            opass.set_bind_group(0, body_bg, &[]);
            opass.set_bind_group(1, ext_bg, &[]);
            opass.draw(0..6, 0..1);

            if let Some(body) = &self.body_mesh {
                opass.set_pipeline(&pipes.body_hdr);
                opass.set_bind_group(0, body_bg, &[]);
                opass.set_bind_group(1, ext_bg, &[]);
                opass.set_vertex_buffer(0, body.vertex.slice(..));
                opass.set_index_buffer(body.index.slice(..), wgpu::IndexFormat::Uint32);
                opass.draw_indexed(0..body.index_count, 0, 0..1);
            }
        }

        let copy_size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(
            scene_hdr_tex.as_image_copy(),
            scene_bg_tex.as_image_copy(),
            copy_size,
        );

        // Pass 2.5: Screen-space RGB subsurface scattering diffusion on NaturalSkin opaque body.
        if use_skin_sss && let Some(sss_bg) = &self.sss_bg {
            {
                let mut sss_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("reachin_skin_sss_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_hdr_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                sss_pass.set_pipeline(&pipes.skin_sss);
                sss_pass.set_bind_group(0, sss_bg, &[]);
                sss_pass.draw(0..3, 0..1);
            }
            encoder.copy_texture_to_texture(
                scene_hdr_tex.as_image_copy(),
                scene_bg_tex.as_image_copy(),
                copy_size,
            );
        }

        // Back-facing cloth samples the opaque snapshot; front-facing cloth samples this result.
        if is_hdr_beauty
            && let Some(stocking) = &self.stocking_mesh
        {
            {
                let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("reachin_backface_hdr_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_hdr_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                bpass.set_pipeline(&pipes.stocking_backface_hdr);
                bpass.set_bind_group(0, stock_hdr_bg, &[]);
                bpass.set_bind_group(1, ext_bg_back, &[]);
                bpass.set_vertex_buffer(0, stocking.vertex.slice(..));
                bpass.set_index_buffer(stocking.index.slice(..), wgpu::IndexFormat::Uint32);
                bpass.draw_indexed(0..stocking.index_count, 0, 0..1);
            }
            encoder.copy_texture_to_texture(
                scene_hdr_tex.as_image_copy(),
                scene_bg_tex.as_image_copy(),
                copy_size,
            );
        }

        if is_hdr_beauty {
            // Compose all beauty layers in linear HDR before the single output tonemap.
            {
                let mut hpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("reachin_front_hdr_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_hdr_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if let Some(stocking) = &self.stocking_mesh {
                    hpass.set_pipeline(&pipes.stocking_hdr);
                    hpass.set_bind_group(0, stock_hdr_bg, &[]);
                    hpass.set_bind_group(1, ext_bg, &[]);
                    hpass.set_vertex_buffer(0, stocking.vertex.slice(..));
                    hpass.set_index_buffer(stocking.index.slice(..), wgpu::IndexFormat::Uint32);
                    hpass.draw_indexed(0..stocking.index_count, 0, 0..1);

                    if recipe.style.flyaway_fuzz > 0.001 {
                        hpass.set_pipeline(&pipes.flyaway_hdr);
                        hpass.set_bind_group(0, stock_hdr_bg, &[]);
                        hpass.set_bind_group(1, ext_bg, &[]);
                        hpass.draw_indexed(0..stocking.index_count, 0, 0..4);
                    }
                }
                if !self.accessory_batches.is_empty() {
                    hpass.set_pipeline(&pipes.accessory_hdr);
                    hpass.set_bind_group(1, ext_bg, &[]);
                    for batch in &self.accessory_batches {
                        hpass.set_bind_group(0, &batch.bind_group, &[]);
                        hpass.set_vertex_buffer(0, batch.mesh.vertex.slice(..));
                        hpass.set_index_buffer(batch.mesh.index.slice(..), wgpu::IndexFormat::Uint32);
                        hpass.draw_indexed(0..batch.mesh.index_count, 0, 0..1);
                    }
                }
            }

            let use_bloom = recipe.style.bloom_strength > 0.001
                && self.bloom_down_bgs.len() == BLOOM_MIPS
                && self.bloom_up_bgs.len() == BLOOM_MIPS - 1
                && self.bloom_views.iter().all(Option::is_some);
            if use_bloom {
                for mip in 0..BLOOM_MIPS {
                    let mut bpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("reachin_bloom_down_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: self.bloom_views[mip].as_ref().unwrap(),
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    bpass.set_pipeline(if mip == 0 {
                        &pipes.bloom_prefilter
                    } else {
                        &pipes.bloom_down
                    });
                    bpass.set_bind_group(0, &self.bloom_down_bgs[mip], &[]);
                    bpass.draw(0..3, 0..1);
                }
                for (step, dst_mip) in (0..BLOOM_MIPS - 1).rev().enumerate() {
                    let mut upass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("reachin_bloom_up_pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: self.bloom_views[dst_mip].as_ref().unwrap(),
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    upass.set_pipeline(&pipes.bloom_up);
                    upass.set_bind_group(0, &self.bloom_up_bgs[step], &[]);
                    upass.draw(0..3, 0..1);
                }
            }

            let mut ppass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("reachin_post_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            ppass.set_pipeline(&pipes.post_fx);
            ppass.set_bind_group(
                0,
                if use_bloom {
                    post_bg_hdr
                } else {
                    post_bg_hdr_nobloom
                },
                &[],
            );
            ppass.draw(0..3, 0..1);
        } else {
            // Debug overlays and raw diagnostic probes keep their direct path.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("reachin_viewport_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if !is_hdr_probe {
                pass.set_pipeline(&pipes.tonemap_blit);
                pass.set_bind_group(0, post_bg_bg, &[]);
                pass.draw(0..3, 0..1);
            }

            if let Some(stocking) = &self.stocking_mesh {
                pass.set_pipeline(&pipes.stocking);
                pass.set_bind_group(0, stock_bg, &[]);
                pass.set_bind_group(1, ext_bg, &[]);
                pass.set_vertex_buffer(0, stocking.vertex.slice(..));
                pass.set_index_buffer(stocking.index.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..stocking.index_count, 0, 0..1);

            }

            if !self.accessory_batches.is_empty() && !is_hdr_probe {
                pass.set_pipeline(&pipes.accessory);
                pass.set_bind_group(1, ext_bg, &[]);
                for batch in &self.accessory_batches {
                    pass.set_bind_group(0, &batch.bind_group, &[]);
                    pass.set_vertex_buffer(0, batch.mesh.vertex.slice(..));
                    pass.set_index_buffer(batch.mesh.index.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..batch.mesh.index_count, 0, 0..1);
                }
            }
        }
    }
}

#[cfg(test)]
mod anisotropy_attribution;
#[cfg(test)]
mod filament_tests;
#[cfg(test)]
mod strain_tests;
#[cfg(test)]
mod static_chart_tests;
#[cfg(test)]
mod transmission_tests;

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::BufWriter,
        path::{Path, PathBuf},
        sync::{Arc, Mutex},
    };

    use glam::Vec3;
    use reachin_core::{LightingPreset, MannequinFinish, PosePreset, find_preset};

    use super::*;
    use crate::ViewportState;

    #[test]
    fn headless_preview_uses_the_selected_rest_mesh_and_skeleton() {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        let mut renderer = StockingRenderer::new(Arc::new(Mutex::new(ViewportState::new(
            recipe.clone(),
        ))));

        let mut triangle_counts = Vec::new();
        for mannequin in reachin_core::BuiltinMannequin::ALL {
            recipe.pose.mannequin = mannequin;
            let source = BodySource::from_recipe(&recipe).unwrap();
            let actual = renderer.build_assets(&recipe, &source, 0).unwrap().lod0;
            let profile = source.load().unwrap();
            let expected = generate_stocking_assets_for_body(&recipe, profile.as_ref()).lod0;
            assert_eq!(actual.indices, expected.indices);
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&actual.vertices),
                bytemuck::cast_slice::<_, u8>(&expected.vertices)
            );
            for (a, b) in renderer.skeleton.joints.iter().zip(&profile.skeleton().joints) {
                assert_eq!(a.inverse_bind_matrix, b.inverse_bind_matrix);
            }
            triangle_counts.push(actual.tri_count());
        }
        assert!(triangle_counts[0] > 0 && triangle_counts[1] > 0 && triangle_counts[2] > 0);
        assert_ne!(triangle_counts[0], triangle_counts[1]);
        assert_ne!(triangle_counts[0], triangle_counts[1]);
    }

    #[test]
    fn selecting_same_external_path_reloads_the_preview_profile() {
        let dir = std::env::temp_dir().join(format!("reachin_body_reload_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("body.obj");
        let obj = include_str!("../../reachin-body/assets/mannequins/cc0_female_lower.obj");
        fs::write(&path, obj).unwrap();

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.body_mesh_path = Some(path.to_string_lossy().into_owned());
        let source = BodySource::from_recipe(&recipe).unwrap();
        let state = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(state.clone());
        let reload = || {
            let mut state = state.lock().unwrap();
            state.set_recipe(recipe.clone());
            state.body_revision
        };

        let first_revision = reload();
        let first = renderer.build_assets(&recipe, &source, first_revision).unwrap();
        let loaded = renderer.cached_body_profile.as_ref().unwrap().2.clone();
        fs::write(&path, "no body vertices").unwrap();

        // A superseded cut drops draw meshes, not the selected file snapshot.
        renderer.discard_draw_meshes();
        let cached = renderer.build_assets(&recipe, &source, first_revision).unwrap();
        assert!(Arc::ptr_eq(&renderer.cached_body_profile.as_ref().unwrap().2, &loaded));
        assert_eq!(first.lod0.indices, cached.lod0.indices);

        // Deliberate same-file reload observes the new file and reports failure.
        assert!(renderer.build_assets(&recipe, &source, reload()).is_err());
        fs::write(&path, obj).unwrap();
        let recovered = renderer.build_assets(&recipe, &source, reload()).unwrap();
        assert!(!first.lod0.indices.is_empty());
        assert_eq!(first.lod0.indices, recovered.lod0.indices);

        let _ = fs::remove_dir_all(&dir);
    }

    pub(super) fn request_test_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .ok()?;

        eprintln!("Test GPU: {:?}", adapter.get_info());
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("verify_device"),
            ..Default::default()
        }))
        .ok()
    }

    pub(super) fn render_offscreen(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut StockingRenderer,
        size: u32,
    ) -> Vec<u8> {
        render_offscreen_with_format(
            device,
            queue,
            renderer,
            size,
            wgpu::TextureFormat::Rgba8Unorm,
        )
    }

    fn render_offscreen_with_format(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut StockingRenderer,
        size: u32,
        format: wgpu::TextureFormat,
    ) -> Vec<u8> {
        render_offscreen_rect(device, queue, renderer, size, size, format)
    }

    fn render_offscreen_rect(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &mut StockingRenderer,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Vec<u8> {
        let pixel_bytes = format.block_copy_size(None).unwrap();
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("verify_target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

        let bytes_per_row = (width * pixel_bytes).div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("verify_readback"),
            size: (bytes_per_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("verify_encoder"),
        });
        renderer.render(device, queue, &view, format, width, height, &mut encoder);
        encoder.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().unwrap().unwrap();

        let mapped = slice.get_mapped_range().expect("map range");
        let mut pixels = Vec::with_capacity((width * height * pixel_bytes) as usize);
        for row in 0..height {
            let start = (row * bytes_per_row) as usize;
            let end = start + (width * pixel_bytes) as usize;
            pixels.extend_from_slice(&mapped[start..end]);
        }
        drop(mapped);
        readback.unmap();
        pixels
    }

    /// Apple Silicon Metal fragment derivatives can differ by 1 LSB on a handful
    /// of 2x2 boundary quads between identical renders. Enforce both tight channel
    /// delta and tiny differing pixel count so real regressions still fail loudly.
    pub(super) fn assert_frames_match(
        a: &[u8],
        b: &[u8],
        max_channel_delta: u8,
        max_diff_pixels: usize,
        label: &str,
    ) {
        assert_eq!(a.len(), b.len(), "{label}: frame byte length mismatch");
        let mut diff_pixels = 0usize;
        let mut worst_delta = 0u8;
        for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
            let d = (0..4).map(|k| pa[k].abs_diff(pb[k])).max().unwrap_or(0);
            if d > 0 {
                diff_pixels += 1;
                worst_delta = worst_delta.max(d);
            }
        }
        assert!(
            worst_delta <= max_channel_delta && diff_pixels <= max_diff_pixels,
            "{label}: frames diverged ({diff_pixels} pixels, max channel delta {worst_delta}; allowed <= {max_diff_pixels} pixels, delta <= {max_channel_delta})"
        );
    }

    pub(super) fn save_rgba_png(path: &Path, width: u32, height: u32, pixels: &[u8]) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(file) = fs::File::create(path) {
            let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            if let Ok(mut writer) = enc.write_header() {
                let _ = writer.write_image_data(pixels);
            }
        }
    }

    #[test]
    fn uniforms_struct_is_16_byte_aligned() {
        assert_eq!(std::mem::size_of::<Uniforms>() % 16, 0);
        assert_eq!(std::mem::size_of::<Uniforms>(), 1504);
        assert_eq!(std::mem::offset_of!(Uniforms, pbr_controls), 1488);
        assert_eq!(std::mem::align_of::<Uniforms>(), 4);
        assert_eq!(std::mem::size_of::<SkinUniforms>() % 16, 0);
        assert_eq!(std::mem::size_of::<SkinUniforms>(), 1184);
        assert_eq!(std::mem::size_of::<BloomUniforms>() % 16, 0);
        assert_eq!(std::mem::size_of::<BloomUniforms>(), 16);
        assert_eq!(std::mem::size_of::<SssUniforms>() % 16, 0);
        assert_eq!(std::mem::size_of::<SssUniforms>(), 16);
    }

    #[test]
    fn specular_weight_changes_only_primary_lobes() {
        let Some((device, queue)) = request_test_device() else {
            assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
            eprintln!("No adapter available for specular weight regression");
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.textile.specular_roughness_override = Some(0.45);
        recipe.textile.coat_weight_override = Some(0.35);
        recipe.textile.sheen = 0.4;
        recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
        recipe.silhouette.lace_welt = false;
        recipe.silhouette.back_seam = false;
        recipe.pose.preset = PosePreset::APose;
        recipe.pose.animate_walk = false;
        recipe.pose.transition_duration = 0.0;
        recipe.pose.knee_bend = 0.0;
        recipe.pose.hip_shift = 0.0;
        if let Some(tension) = recipe.industrial.tension.as_mut() {
            tension.contact = false;
        }

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut diagnostic = StockingRenderer::new(shared.clone());
        diagnostic.prepare(&device, &queue);
        // Read the actual Photoreal shading locals before composite. Positive
        // channels describe the separated lobe coefficients; negative B tags
        // the garment and encodes its unmodified transmittance.
        let source = include_str!("shaders/stocking.wgsl");
        let marker = "// A shading-only fold must not absorb the separately composited background.";
        assert_eq!(source.matches(marker).count(), 1);
        let instrumented = source.replace(marker, &format!(
            "if (!in_solid_region) {{
             let main = spec_k + spec_f + dot(main_ibl, vec3<f32>(0.33333333)) +
                        glint_k * 1.25 * specular_weight + strip_gain - coat_strip_gain;
             let retained = coat_k + dot(coat_ibl + fuzz_energy, vec3<f32>(0.33333333)) + coat_strip_gain;
             return vec4<f32>(main, retained, -1.0 - transmittance, 1.0);
             }}
    {marker}"
        ));
        diagnostic.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production_specular_weight_probe"),
            source: wgpu::ShaderSource::Wgsl(instrumented.into()),
        }));
        let mut capture = |renderer: &mut StockingRenderer, weight, coat_roughness, format| {
            recipe.textile.specular_weight_override = weight;
            recipe.textile.coat_roughness_override = coat_roughness;
            shared.lock().unwrap().set_recipe(recipe.clone());
            render_offscreen_with_format(&device, &queue, renderer, 256, format)
        };
        let auto = capture(&mut diagnostic, None, None, wgpu::TextureFormat::Rgba16Float);
        let one = capture(&mut diagnostic, Some(1.0), None, wgpu::TextureFormat::Rgba16Float);
        let half_weight = capture(&mut diagnostic, Some(0.5), None, wgpu::TextureFormat::Rgba16Float);
        let zero = capture(&mut diagnostic, Some(0.0), None, wgpu::TextureFormat::Rgba16Float);

        let half = |lo, hi| {
            let bits = u16::from_le_bytes([lo, hi]);
            let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
            let mantissa = f32::from(bits & 1023);
            let exp = i32::from((bits >> 10) & 31);
            sign * if exp == 0 {
                mantissa * 2.0_f32.powi(-24)
            } else {
                assert!(exp < 31, "nonfinite shader probe");
                (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exp - 15)
            }
        };
        let read = |p: &[u8]| [half(p[0], p[1]), half(p[2], p[3]), half(p[4], p[5])];
        let near = |a: f32, b: f32| (a-b).abs() <= 0.003 + 0.004 * a.abs().max(b.abs());
        let mut samples = 0;
        let mut energetic = 0;
        let mut retained = 0;
        let mut unmatched = 0;
        for (((a, b), c), d) in auto.chunks_exact(8).zip(one.chunks_exact(8))
            .zip(half_weight.chunks_exact(8)).zip(zero.chunks_exact(8))
        {
            let [a, b, c, d] = [a, b, c, d].map(read);
            let marked = [a, b, c, d].map(|x| x[2] < -0.5);
            if !marked.into_iter().any(|x| x) {
                continue;
            }
            if !marked.into_iter().all(|x| x) {
                unmatched += 1;
                continue;
            }
            samples += 1;
            energetic += usize::from(b[0] > 0.04);
            retained += usize::from(b[1] > 0.01);
            assert!(b[0] >= 0.0 && b[1] >= 0.0);
            for k in 0..3 {
                assert!(near(a[k], b[k]), "explicit unit weight differs from auto");
            }
            assert!(near(c[0], 0.5*b[0]) && d[0].abs() < 0.003,
                "principal lobe energy was not scaled: full={b:?}, half={c:?}, zero={d:?}");
            for k in [1, 2] {
                assert!(near(b[k], c[k]) && near(b[k], d[k]),
                    "coat/fuzz or transmittance changed: {b:?}, {c:?}, {d:?}");
            }
        }
        assert!(samples > 500 && energetic > 100 && retained > 100,
                "inadequate optical samples: {samples}/{energetic}/{retained}");
        assert!(unmatched < samples / 100 + 8, "changed geometry/coverage mask");
        // With the main lobe disabled, changing only coat roughness must
        // produce a coating response without changing optical coverage.
        let smooth_coat = capture(&mut diagnostic, Some(0.0), Some(0.2), wgpu::TextureFormat::Rgba16Float);
        let rough_coat = capture(&mut diagnostic, Some(0.0), Some(0.8), wgpu::TextureFormat::Rgba16Float);
        let mut coat_changes = 0;
        for (a, b) in smooth_coat.chunks_exact(8).zip(rough_coat.chunks_exact(8)) {
            let (a, b) = (read(a), read(b));
            if a[2] < -0.5 && b[2] < -0.5 {
                assert!(a[0].abs() < 0.003 && b[0].abs() < 0.003);
                assert!(near(a[2], b[2]), "coat roughness changed optical transmittance");
                coat_changes += usize::from((a[1] - b[1]).abs() > 0.003);
            }
        }
        assert!(coat_changes > 25, "no coat-only response in the shading probe: {coat_changes}");
        eprintln!("COAT_ROUGHNESS_PROBE: {coat_changes} sampled pixels changed independently");

        let mut beauty = StockingRenderer::new(shared.clone());
        beauty.prepare(&device, &queue);
        let matte = capture(&mut beauty, Some(0.0), None, wgpu::TextureFormat::Rgba8Unorm);
        let glossy = capture(&mut beauty, Some(1.0), None, wgpu::TextureFormat::Rgba8Unorm);
        let deltas = matte.chunks_exact(4).zip(glossy.chunks_exact(4))
            .filter(|(lo, hi)| (0..3).any(|i| hi[i].saturating_sub(lo[i]) > 2))
            .count();
        assert!(deltas > 100, "real viewport principal reflection was unchanged ({deltas})");
        eprintln!("SPECULAR_WEIGHT_PROBE: {samples} garment pixels, {energetic} main response, {retained} retained coating/fuzz, {deltas} beauty pixels");
    }

    #[test]
    fn independent_primary_anisotropy_is_zero_and_rotationally_isotropic() {
        let Some((device, queue)) = request_test_device() else {
            assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
            eprintln!("No adapter available for independent anisotropy regression");
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.textile.specular_roughness_override = Some(0.45);
        recipe.textile.specular_weight_override = Some(1.0);
        recipe.textile.coat_weight_override = Some(0.35);
        recipe.textile.sheen = 0.4;
        recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
        recipe.silhouette.lace_welt = false;
        recipe.silhouette.back_seam = false;
        recipe.pose.preset = PosePreset::APose;
        recipe.pose.animate_walk = false;
        recipe.pose.transition_duration = 0.0;
        recipe.pose.knee_bend = 0.0;
        recipe.pose.hip_shift = 0.0;
        if let Some(tension) = recipe.industrial.tension.as_mut() {
            tension.contact = false;
        }
        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut diagnostic = StockingRenderer::new(shared.clone());
        diagnostic.prepare(&device, &queue);
        let source = include_str!("shaders/stocking.wgsl");
        let marker = "// A shading-only fold must not absorb the separately composited background.";
        assert_eq!(source.matches(marker).count(), 1);
        let instrumented = source.replace(marker, &format!(
            "if (!in_solid_region) {{
             var directional = spec_aniso + spec_filament_weight;
             if (explicit_anisotropy && u.pbr_spec.z == 0.0) {{
                 let reference_k = eval_ggx_aniso(n, fiber_b, -fiber_t, v_dir, rig.l_key, spec_rough, 0.0, spec_f0) * tension_luster * specular_weight;
                 let reference_f = eval_ggx_aniso(n, fiber_b, -fiber_t, v_dir, rig.l_fill, spec_rough, 0.0, spec_f0) * tension_luster * specular_weight;
                 directional += abs(spec_k-reference_k) + abs(spec_f-reference_f) + abs(glint_k);
             }}
             let retained = coat_k + dot(coat_ibl + fuzz_energy, vec3<f32>(0.33333333)) + coat_strip_gain;
             return vec4<f32>(directional, retained, -1.0-transmittance, 1.0);
             }}
    {marker}"
        ));
        diagnostic.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production_anisotropy_probe"),
            source: wgpu::ShaderSource::Wgsl(instrumented.into()),
        }));
        let mut capture = |renderer: &mut StockingRenderer, strength, format| {
            recipe.textile.specular_anisotropy_override = strength;
            shared.lock().unwrap().set_recipe(recipe.clone());
            render_offscreen_with_format(&device, &queue, renderer, 256, format)
        };
        let auto = capture(&mut diagnostic, None, wgpu::TextureFormat::Rgba16Float);
        let zero = capture(&mut diagnostic, Some(0.0), wgpu::TextureFormat::Rgba16Float);
        let half_strength = capture(&mut diagnostic, Some(0.5), wgpu::TextureFormat::Rgba16Float);
        let full = capture(&mut diagnostic, Some(1.0), wgpu::TextureFormat::Rgba16Float);
        let half = |lo, hi| {
            let bits = u16::from_le_bytes([lo, hi]);
            let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
            let exp = i32::from((bits >> 10) & 31);
            let mantissa = f32::from(bits & 1023);
            sign * if exp == 0 {
                mantissa * 2.0_f32.powi(-24)
            } else {
                assert!(exp < 31, "nonfinite anisotropy probe");
                (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exp - 15)
            }
        };
        let read = |p: &[u8]| [half(p[0], p[1]), half(p[2], p[3]), half(p[4], p[5])];
        let near = |a: f32, b: f32| (a-b).abs() <= 0.003 + 0.004 * a.abs().max(b.abs());
        let mut samples = 0;
        let mut retained_samples = 0;
        let mut directional_samples = 0;
        let mut unmatched = 0;
        for (((a, z), h), f) in auto.chunks_exact(8).zip(zero.chunks_exact(8))
            .zip(half_strength.chunks_exact(8)).zip(full.chunks_exact(8))
        {
            let [a, z, h, f] = [a, z, h, f].map(read);
            let marked = [a, z, h, f].map(|x| x[2] < -0.5);
            if !marked.into_iter().any(|x| x) { continue; }
            if !marked.into_iter().all(|x| x) { unmatched += 1; continue; }
            samples += 1;
            retained_samples += usize::from(f[1] > 0.01);
            directional_samples += usize::from(f[0] > 0.2 && a[0] > 0.1);
            assert!(z[0].abs() < 0.003,
                "zero retained a directional lobe or differed from rotated isotropic GGX: {z:?}");
            assert!(near(h[0], 0.5*f[0]), "explicit lobe control is not proportional: {h:?}/{f:?}");
            for k in [1, 2] {
                assert!(near(z[k], a[k]) && near(z[k], h[k]) && near(z[k], f[k]),
                    "coat/fuzz or transmittance changed: {a:?}/{z:?}/{h:?}/{f:?}");
            }
        }
        assert!(samples > 500 && retained_samples > 100 && directional_samples > 100,
            "insufficient anisotropy samples: {samples}/{retained_samples}/{directional_samples}");
        assert!(unmatched < samples/100 + 8, "geometry or coverage changed");
        eprintln!("SPECULAR_ANISOTROPY_PROBE: {samples} sampled, {directional_samples} directional, {retained_samples} retained");

        const SIZE: u32 = 256;
        // Read the composed linear HDR scene from the real Rgba8 beauty draw,
        // not the Rgba16 direct diagnostic path (which bypasses the compositor).
        let composed_luma = |renderer: &StockingRenderer| {
            let scene_hdr = renderer.scene_hdr_tex.as_ref().expect("composed HDR scene");
            let bytes_per_row = SIZE * 8;
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("anisotropy_composed_hdr_readback"),
                size: u64::from(bytes_per_row * SIZE),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("anisotropy_composed_hdr_readback"),
            });
            encoder.copy_texture_to_buffer(
                scene_hdr.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bytes_per_row),
                        rows_per_image: Some(SIZE),
                    },
                },
                wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            );
            queue.submit(Some(encoder.finish()));
            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |result| { let _ = tx.send(result); });
            let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
            rx.recv().unwrap().unwrap();
            let mapped = slice.get_mapped_range().expect("anisotropy HDR map range");
            let luma: Vec<f32> = mapped.chunks_exact(8).map(|p| {
                let [r, g, b] = read(p);
                assert!(r >= 0.0 && g >= 0.0 && b >= 0.0, "invalid composed HDR radiance");
                0.2126*r + 0.7152*g + 0.0722*b
            }).collect();
            drop(mapped);
            readback.unmap();
            luma
        };
        let mut beauty = StockingRenderer::new(shared.clone());
        beauty.prepare(&device, &queue);
        let isotropic = capture(&mut beauty, Some(0.0), wgpu::TextureFormat::Rgba8Unorm);
        let isotropic_hdr = composed_luma(&beauty);
        let directional = capture(&mut beauty, Some(1.0), wgpu::TextureFormat::Rgba8Unorm);
        let directional_hdr = composed_luma(&beauty);
        let _ = capture(&mut beauty, Some(0.0), wgpu::TextureFormat::Rgba8Unorm);
        let restored_hdr = composed_luma(&beauty);
        let standard_visible = isotropic.chunks_exact(4).zip(directional.chunks_exact(4))
            .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > 2)).count();
        let mut standard_garment_samples = 0;
        let mut standard_hdr_changed = 0;
        let mut standard_reversal_mismatches = 0;
        let mut standard_linear_delta = 0.0_f64;
        let mut standard_repeat_delta = 0.0_f64;
        for (i, (z, f)) in zero.chunks_exact(8).zip(full.chunks_exact(8)).enumerate() {
            if read(z)[2] < -0.5 && read(f)[2] < -0.5 {
                let a = isotropic_hdr[i];
                let b = directional_hdr[i];
                let restore = restored_hdr[i];
                let delta = (a-b).abs();
                let repeat = (a-restore).abs();
                let quantization: f32 = 0.002*a.max(b).max(restore).max(0.001) + 0.00001;
                standard_garment_samples += 1;
                standard_reversal_mismatches += usize::from(repeat > quantization);
                standard_hdr_changed += usize::from(delta > quantization.max(4.0*repeat));
                standard_linear_delta += f64::from(delta);
                standard_repeat_delta += f64::from(repeat);
            }
        }
        assert!(standard_garment_samples > 500);
        eprintln!("SPECULAR_ANISOTROPY_STANDARD_VIEW: {standard_visible} pixels >2 display levels; {standard_hdr_changed}/{standard_garment_samples} HDR pixels beyond relative FP16 floor and repeat noise; mean HDR change={:.6}, repeat={:.6}, restored mismatches={standard_reversal_mismatches}",
            standard_linear_delta/standard_garment_samples as f64, standard_repeat_delta/standard_garment_samples as f64);
        assert!(standard_reversal_mismatches < standard_garment_samples/100 + 8, "standard view did not restore");
        assert!(standard_hdr_changed > 25 && standard_linear_delta > 6.0*standard_repeat_delta,
            "standard view lacks coherent composed HDR anisotropy response");
        drop(capture);

        // A fixed close-up of a high-luster, dark nylon calf is a positive
        // visibility control. In a low-luster full-body view, quantization
        // after tone mapping can hide small but genuine directional changes.
        // Remove independent coat/fuzz and post effects, not the fabric optics.
        let mut coupon = recipe.clone();
        coupon.textile.denier = 45.0;
        coupon.textile.base_color = [0.015; 3];
        coupon.textile.oiliness = 0.75;
        coupon.textile.sheen = 0.0;
        coupon.textile.coat_weight_override = Some(0.0);
        coupon.textile.specular_roughness_override = Some(0.35);
        coupon.textile.specular_weight_override = Some(1.0);
        coupon.textile.specular_anisotropy_override = Some(1.0);
        coupon.style.lighting = LightingPreset::DramaticDark;
        coupon.style.rim_strength = 0.0;
        coupon.style.macro_dof = 0.0;
        coupon.style.bloom_strength = 0.0;
        coupon.style.flyaway_fuzz = 0.0;
        {
            let mut state = shared.lock().unwrap();
            let [start, end] = coupon.silhouette.coverage_bounds();
            state.camera.set_yarn_closeup(start, end);
            state.camera.distance = 0.30;
            state.camera.yaw = 0.35;
            state.camera_revision = state.camera_revision.wrapping_add(1);
            state.set_recipe(coupon.clone());
        }
        let mask = render_offscreen_with_format(&device, &queue, &mut diagnostic, SIZE, wgpu::TextureFormat::Rgba16Float);
        let garment: Vec<bool> = mask.chunks_exact(8).map(|p| read(p)[2] < -0.5).collect();
        let garment_samples = garment.iter().filter(|x| **x).count();
        assert!(garment_samples > 1000, "insufficient close-up garment mask: {garment_samples}");

        let mut capture_beauty = |strength, weight| {
            coupon.textile.specular_anisotropy_override = Some(strength);
            coupon.textile.specular_weight_override = Some(weight);
            shared.lock().unwrap().set_recipe(coupon.clone());
            let display = render_offscreen(&device, &queue, &mut beauty, SIZE);
            let luma = composed_luma(&beauty);
            (display, luma)
        };
        let (display_zero, hdr_zero) = capture_beauty(0.0, 1.0);
        let (display_full, hdr_full) = capture_beauty(1.0, 1.0);
        let (_, hdr_restored) = capture_beauty(0.0, 1.0);
        let (_, hdr_off_zero) = capture_beauty(0.0, 0.0);
        let (display_off_full, hdr_off_full) = capture_beauty(1.0, 0.0);
        assert_eq!(garment.len(), hdr_zero.len());
        for frame in [&hdr_full, &hdr_restored, &hdr_off_zero, &hdr_off_full] {
            assert_eq!(garment.len(), frame.len());
        }
        let mut significant = 0;
        let mut reversal_mismatches = 0;
        let mut null_mismatches = 0;
        let mut visible = 0;
        let mut positive_visible = 0;
        let mut changed_energy = 0.0_f64;
        let mut primary_energy = 0.0_f64;
        let mut repeat_energy = 0.0_f64;
        for (i, is_garment) in garment.into_iter().enumerate() {
            if !is_garment { continue; }
            let z = hdr_zero[i];
            let f = hdr_full[i];
            let restore = hdr_restored[i];
            let off_z = hdr_off_zero[i];
            let off_f = hdr_off_full[i];
            // Two FP16 relative ULPs plus a small absolute floor; compare
            // direction response to actual A/B/A restoration noise as well.
            let quantization: f32 = 0.002*z.max(f).max(restore).max(off_z).max(off_f).max(0.001) + 0.00001;
            let repeat = (z-restore).abs();
            let delta = (f-z).abs();
            let null = (off_z-off_f).abs();
            reversal_mismatches += usize::from(repeat > quantization);
            null_mismatches += usize::from(null > quantization);
            significant += usize::from(delta > quantization.max(4.0*repeat));
            changed_energy += f64::from(delta);
            primary_energy += f64::from((f-off_f).abs());
            repeat_energy += f64::from(repeat);
            visible += usize::from((0..3).any(|k| display_zero[i*4+k].abs_diff(display_full[i*4+k]) > 2));
            positive_visible += usize::from((0..3).any(|k| display_off_full[i*4+k].abs_diff(display_full[i*4+k]) > 2));
        }
        let n = garment_samples as f64;
        let mean_changed = changed_energy/n;
        let mean_primary = primary_energy/n;
        let mean_repeat = repeat_energy/n;
        eprintln!("SPECULAR_ANISOTROPY_BEAUTY: {garment_samples} garment pixels; {significant} significant HDR, {visible} visible anisotropy, {positive_visible} visible primary; mean changed={mean_changed:.6}, primary={mean_primary:.6}, repeat={mean_repeat:.6}; restored mismatches={reversal_mismatches}, main-off mismatches={null_mismatches}");
        assert!(reversal_mismatches < garment_samples/100 + 8, "isotropic render did not restore");
        assert!(null_mismatches < garment_samples/100 + 8, "anisotropy altered actual beauty with primary disabled");
        assert!(positive_visible > 25 && mean_primary > 0.003, "fixture does not expose primary reflection");
        assert!(significant > (garment_samples/50).max(100), "insufficient spatial HDR anisotropy response");
        assert!(mean_changed > 0.0005_f64.max(mean_primary*0.02).max(mean_repeat*6.0), "anisotropy signal too small relative to primary/noise");
        assert!(visible > 25, "controlled beauty fixture did not visibly respond to anisotropy ({visible})");
    }

    #[test]
    fn headless_metal_render_produces_valid_shaded_pixels() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping headless render test");
            return;
        };

        let recipe = find_preset("sheer_20d_black").expect("preset exists");
        let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        let size = 512u32;
        let pixels = render_offscreen(&device, &queue, &mut renderer, size);
        assert_eq!(pixels.len(), (size * size * 4) as usize);

        let mut min_luma = u8::MAX;
        let mut max_luma = 0u8;
        for px in pixels.as_chunks::<4>().0 {
            assert_eq!(px[3], 255, "rendered pixels must be opaque");
            let luma = ((px[0] as u32 * 3 + px[1] as u32 * 6 + px[2] as u32) / 10) as u8;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
        }
        assert!(
            max_luma.saturating_sub(min_luma) > 60,
            "viewport frame looks flat/blank: min_luma={min_luma}, max_luma={max_luma}"
        );

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/viewport_verify.png");
        save_rgba_png(&out_path, size, size, &pixels);

        for id in ["fishnet_thigh_high", "anime_jk_overknee"] {
            let r = find_preset(id).unwrap();
            shared.lock().unwrap().set_recipe(r);
            let p = render_offscreen(&device, &queue, &mut renderer, 128);
            assert!(p.iter().any(|&b| b > 20));
        }
    }

    #[test]
    fn far_distance_reflects_plain_fishnet_and_dpf_changes() {
        let Some((device, queue)) = request_test_device() else {
            assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
            return;
        };
        let size = 384;
        let diff_count = |a: &[u8], b: &[u8]| {
            a.iter()
                .zip(b)
                .filter(|(x, y)| x.abs_diff(**y) > 3)
                .count()
        };

        // 1. Plain yarn linear density + denier linkage changes far-distance view.
        let mut plain = find_preset("anime_jk_overknee").unwrap();
        plain.style.profile = reachin_core::StyleProfile::PhotorealPbr;
        plain.sync_denier_from_industrial();
        let mut state = ViewportState::new(plain.clone());
        state.camera.distance = 1.52;
        let shared = Arc::new(Mutex::new(state));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let p_light = render_offscreen(&device, &queue, &mut renderer, size);
        plain.industrial.components[0].linear_density = 110.0;
        plain.sync_denier_from_industrial();
        shared.lock().unwrap().set_recipe(plain);
        let p_heavy = render_offscreen(&device, &queue, &mut renderer, size);
        let plain_diff = diff_count(&p_light, &p_heavy);
        assert!(plain_diff > 500, "Plain density change invisible at 1.52 m (diff={plain_diff})");

        // 2. Fishnet cover yarn density changes far-distance coverage/roughness.
        let mut fish = find_preset("fishnet_thigh_high").unwrap();
        fish.style.profile = reachin_core::StyleProfile::PhotorealPbr;
        shared.lock().unwrap().set_recipe(fish.clone());
        let f_heavy = render_offscreen(&device, &queue, &mut renderer, size);
        fish.industrial.components[1].linear_density = 15.0;
        fish.sync_denier_from_industrial();
        shared.lock().unwrap().set_recipe(fish);
        let f_light = render_offscreen(&device, &queue, &mut renderer, size);
        let fish_diff = diff_count(&f_heavy, &f_light);
        assert!(fish_diff > 500, "Fishnet cover change invisible at 1.52 m (diff={fish_diff})");

        // 3. SCY filament count (DPF) changes far-distance specular softness.
        let mut scy = find_preset("sheer_20d_black").unwrap();
        scy.textile.oiliness = 0.55;
        scy.textile.sheen = 0.7;
        scy.industrial.components[1].filaments = 1;
        shared.lock().unwrap().set_recipe(scy.clone());
        let s_mono = render_offscreen(&device, &queue, &mut renderer, size);
        scy.industrial.components[1].filaments = 72;
        shared.lock().unwrap().set_recipe(scy);
        let s_micro = render_offscreen(&device, &queue, &mut renderer, size);
        let dpf_diff = diff_count(&s_mono, &s_micro);
        assert!(dpf_diff > 200, "SCY DPF change invisible at 1.52 m (diff={dpf_diff})");
    }

    #[test]
    fn sheer_detail_is_reserved_for_macro_views() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping distance comparison");
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        // Use Plain covering to isolate loop-frequency aliasing from SCY projected-mass density changes.
        recipe.industrial.covering = reachin_core::industrial::Covering::Plain;
        recipe.industrial.scy = None;
        recipe.industrial.components.truncate(1);
        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let size = 512;
        let row = size as usize * 4;
        let mut strip = vec![0; row * size as usize * 3];
        for (i, distance) in [1.52, 0.68, 0.18].into_iter().enumerate() {
            {
                let mut state = shared.lock().unwrap();
                if i != 0 {
                    state.camera.set_yarn_closeup(0.0, 0.78);
                    state.camera.distance = distance;
                }
                recipe.industrial.wales_per_cm = 11.0;
                recipe.industrial.courses_per_cm = 10.5;
                recipe.industrial.loop_length_mm = 1.8;
                state.set_recipe(recipe.clone());
            }
            let pixels = render_offscreen(&device, &queue, &mut renderer, size);
            for (src, dst) in pixels
                .chunks_exact(row)
                .zip(strip.chunks_exact_mut(3 * row))
            {
                dst[i * row..(i + 1) * row].copy_from_slice(src);
            }

            // A coarse gauge makes unresolved yarn aliasing especially visible.
            // Scale loop_length_mm to keep total yarn length/cm² constant at far distance.
            recipe.industrial.wales_per_cm = 3.5;
            recipe.industrial.courses_per_cm = 3.4;
            recipe.industrial.loop_length_mm = 1.8 * (11.0 * 10.5) / (3.5 * 3.4);
            shared.lock().unwrap().set_recipe(recipe.clone());
            let coarse = render_offscreen(&device, &queue, &mut renderer, size);
            let delta = pixels
                .iter()
                .zip(coarse)
                .filter(|(a, b)| a.abs_diff(*b) > 3)
                .count();
            if i < 2 {
                assert_eq!(delta, 0, "individual loops visible at {distance} m");
            } else {
                assert!(delta > 10_000, "lost knit structure in macro view");
            }
            if i == 1 {
                let mut matte = recipe.clone();
                matte.industrial.wales_per_cm = 11.0;
                matte.industrial.courses_per_cm = 10.5;
                matte.industrial.loop_length_mm = 1.8;
                matte.textile.sheen = 0.0;
                shared.lock().unwrap().set_recipe(matte);
                let dull = render_offscreen(&device, &queue, &mut renderer, size);
                let highlights = pixels
                    .iter()
                    .zip(dull)
                    .filter(|(a, b)| **a > b.saturating_add(3))
                    .count();
                assert!(highlights > 1000, "fine nylon lost its soft reflection");
            }
        }
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/sheer_distance.png");
        save_rgba_png(&path, size * 3, size, &strip);
    }

    #[test]
    fn scy_filament_edits_refresh_cached_table() {
        let Some((device,queue))=request_test_device() else {
            assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
            return;
        };
        let mut recipe=find_preset("sheer_20d_black").unwrap();
        let mut spec=reachin_core::industrial::IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        recipe.industrial=spec.clone();
        let shared=Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer=StockingRenderer::new(shared.clone());
        renderer.prepare(&device,&queue);
        let mut render=|s:reachin_core::industrial::IndustrialSpec|{
            recipe.industrial=s;
            shared.lock().unwrap().set_recipe(recipe.clone());
            render_offscreen(&device,&queue,&mut renderer,384)
        };
        let original=render(spec.clone());
        spec.components[1].filaments=7;
        let seven=render(spec.clone());
        assert!(original.iter().zip(&seven).filter(|(a,b)|a!=b).count()>1000);
        spec.scy.as_mut().unwrap().turns_per_m=900.;
        let loose=render(spec.clone());
        assert!(loose.iter().zip(&seven).filter(|(a,b)|a!=b).count()>1000);
        let process=spec.scy.take();
        assert!(render(spec.clone())!=loose);
        spec.scy=process;
        assert_frames_match(&render(spec), &loose, 1, 64, "scy cache restore");
    }

    #[derive(Debug)]
    struct ContactDebugPixels {
        calibrated_mask_pixels: usize,
        actual_contact_pixels: usize,
        actual_lift_pixels: usize,
    }

    impl ContactDebugPixels {
        fn verified(&self) -> bool {
            self.calibrated_mask_pixels >= 256
                && self.actual_contact_pixels >= 64
                && self.actual_lift_pixels >= 8
        }
    }

    /// Count matching actual and deliberately injected diagnostic values at the
    /// same pixel coordinates. The controls have an identical solved mesh;
    /// only the diagnostic scalar changes, not position, UV or lighting.
    fn contact_debug_pixels(
        actual_contact: &[u8],
        actual_gap: &[u8],
        below_threshold: &[u8],
        above_threshold: &[u8],
        missing_contact: &[u8],
        zero_gap: &[u8],
        raised_gap: &[u8],
        missing_gap: &[u8],
    ) -> ContactDebugPixels {
        let len = actual_contact.len();
        assert_eq!(len % 4, 0);
        assert!([
            actual_gap, below_threshold, above_threshold, missing_contact,
            zero_gap, raised_gap, missing_gap,
        ].iter().all(|frame| frame.len() == len));
        let close_rgb = |a: &[u8], b: &[u8], tolerance: u8| {
            (0..3).all(|c| a[c].abs_diff(b[c]) <= tolerance)
        };
        let gray_between = |pixel: &[u8], low, high| {
            pixel[0].abs_diff(pixel[1]) <= 2
                && pixel[1].abs_diff(pixel[2]) <= 2
                && pixel[..3].iter().all(|&c| (low..=high).contains(&c))
        };
        let mut counts = ContactDebugPixels {
            calibrated_mask_pixels: 0,
            actual_contact_pixels: 0,
            actual_lift_pixels: 0,
        };
        for offset in (0..len).step_by(4) {
            let region = offset..offset + 4;
            let below = &below_threshold[region.clone()];
            let above = &above_threshold[region.clone()];
            let missing = &missing_contact[region.clone()];
            let zero = &zero_gap[region.clone()];
            let raised = &raised_gap[region.clone()];
            // White/black/gray distinguish known contact, separation, and
            // unavailable data. Require the corresponding blue/green heat-ramp
            // endpoints on the same visible garment pixels. Loose display-code
            // ranges tolerate adapter rounding without mistaking body pixels
            // (which do not react to the injected attribute) for cloth.
            if !gray_between(below, 220, 255)
                || !gray_between(above, 0, 8)
                || !gray_between(missing, 60, 160)
                || !close_rgb(missing, &missing_gap[region.clone()], 2)
                || zero[2] <= zero[1].saturating_add(20)
                || zero[1] <= zero[0].saturating_add(20)
                || raised[1] <= raised[0].saturating_add(20)
                || raised[1] <= raised[2].saturating_add(20)
            {
                continue;
            }
            counts.calibrated_mask_pixels += 1;
            let mask = &actual_contact[region.clone()];
            let heat = &actual_gap[region];
            if close_rgb(mask, below, 2) && close_rgb(heat, zero, 12) {
                counts.actual_contact_pixels += 1;
            }
            if close_rgb(mask, above, 2) && !close_rgb(heat, zero, 12) {
                counts.actual_lift_pixels += 1;
            }
        }
        counts
    }

    #[test]
    fn contact_debug_and_fallback() {
        use reachin_core::{DebugViewMode, industrial::IndustrialSpec};
        use reachin_geometry::contact::{CONTACT_M, Contact};
        let Some((device, queue)) = request_test_device() else {
            assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.industrial =
            IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let mut state = ViewportState::new(recipe.clone());
        state.camera.distance = 0.78;
        state.camera.target = glam::Vec3::new(0., 0.125, 0.09);
        state.camera.yaw = 0.68;
        let shared = Arc::new(Mutex::new(state));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let size = 448;
        let mut render = |renderer: &mut StockingRenderer, mode, enabled| {
            recipe.style.debug_view = mode;
            recipe.industrial.tension.as_mut().unwrap().contact = enabled;
            shared.lock().unwrap().set_recipe(recipe.clone());
            render_offscreen(&device, &queue, renderer, size)
        };
        let original = render(&mut renderer, DebugViewMode::Shaded, false);
        let solved = render(&mut renderer, DebugViewMode::Shaded, true);
        assert!(original.iter().zip(&solved).filter(|(a, b)| a != b).count() > 100);
        let gap = render(&mut renderer, DebugViewMode::Gap, true);
        let contact = render(&mut renderer, DebugViewMode::Contact, true);

        // Keep the actual solved geometry and all uniforms, replace just the
        // uploaded scalar with synthetic negative/positive controls. No alternate
        // shader, solver or material is used; the result is not measured clearance.
        let solved_mesh = renderer.dynamic_assets.as_ref().unwrap().lod0.clone();
        let mut control = |mode, value: Option<f32>| {
            let field = value.map(|gap| Contact {
                gap: vec![gap; solved_mesh.vertices.len()],
                iterations: 0,
                residual_m: 0.,
            });
            renderer.stocking_mesh = Some(StockingRenderer::upload_mesh(
                &device, &solved_mesh.vertices, &solved_mesh.indices, true, field.as_ref(),
            ));
            render(&mut renderer, mode, true)
        };
        let below = control(DebugViewMode::Contact, Some(CONTACT_M * 0.5));
        let above = control(DebugViewMode::Contact, Some(CONTACT_M * 2.));
        let missing = control(DebugViewMode::Contact, None);
        let zero_gap = control(DebugViewMode::Gap, Some(0.));
        let raised_gap = control(DebugViewMode::Gap, Some(0.002));
        let missing_gap = control(DebugViewMode::Gap, None);
        let counts = |actual_mask, below, above| {
            contact_debug_pixels(actual_mask, &gap, below, above, &missing,
                &zero_gap, &raised_gap, &missing_gap)
        };
        let result = counts(&contact, &below, &above);
        eprintln!("CONTACT_DEBUG_PASS {result:?}");
        assert!(result.verified(), "contact/gap views lost real or controlled coverage");
        // Explicit false-pass controls for uniform (all-contact) and inverted masks.
        assert!(!counts(&contact, &below, &below).verified());
        assert!(!counts(&contact, &above, &below).verified());
        assert!(!counts(&below, &below, &above).verified());

        assert!(render(&mut renderer, DebugViewMode::Gap, false) != gap);
        assert_frames_match(
            &render(&mut renderer, DebugViewMode::Shaded, false),
            &original, 1, 64, "contact fallback",
        );
        if let Some(path) = std::env::var_os("REACHIN_CONTACT_PREVIEW") {
            let row = size as usize * 4;
            let mut strip = Vec::new();
            for y in 0..size as usize {
                for image in [&original, &solved, &gap, &contact] {
                    strip.extend_from_slice(&image[y * row..(y + 1) * row]);
                }
            }
            save_rgba_png(Path::new(&path), 4 * size, size, &strip);
        }
    }

    #[test]
    fn tension_macro_and_cache_invalidation() {
        use reachin_core::industrial::IndustrialSpec;
        let Some((device, queue)) = request_test_device() else {
            assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        let mut spec = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let profile = spec.tension.take();
        let mut state = ViewportState::new(recipe.clone());
        state.camera.set_yarn_closeup(0., 0.78);
        state.camera.distance = 0.11;
        let shared = Arc::new(Mutex::new(state));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let size = 640;
        let mut render = |s: &IndustrialSpec| {
            recipe.industrial = s.clone();
            shared.lock().unwrap().set_recipe(recipe.clone());
            render_offscreen(&device, &queue, &mut renderer, size)
        };
        let original = render(&spec);
        spec.tension = profile;
        let loaded = render(&spec);
        spec.tension.as_mut().unwrap().previous_peak = [2.5; 2];
        let returned = render(&spec);
        for other in [&original, &returned] {
            assert!(loaded.iter().zip(other).filter(|(a,b)| a != b).count() > 1000);
        }
        if let Some(path) = std::env::var_os("REACHIN_TENSION_PREVIEW") {
            let mut strip = Vec::new();
            let row = size as usize * 4;
            for y in 0..size as usize {
                for image in [&original, &loaded, &returned] {
                    strip.extend_from_slice(&image[y * row..(y + 1) * row]);
                }
            }
            save_rgba_png(Path::new(&path), 3 * size, size, &strip);
        }
        spec.tension = None;
        assert!(render(&spec) == original);
    }

    #[test]
    fn strain_debug_views_and_rest_parity() {
        use reachin_core::{DebugViewMode, industrial::IndustrialSpec, strain::Reference};
        let Some((device, queue)) = request_test_device() else {
            assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.industrial =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let size = 384;
        let row = size as usize * 4;
        let mut strip = vec![0; row * size as usize * 5];
        let mut previous = Vec::new();
        for (i, mode) in [
            DebugViewMode::Shaded,
            DebugViewMode::HoopStretch,
            DebugViewMode::AxialStretch,
            DebugViewMode::Shear,
            DebugViewMode::AreaRatio,
        ]
        .into_iter()
        .enumerate()
        {
            recipe.style.debug_view = mode;
            shared.lock().unwrap().set_recipe(recipe.clone());
            let pixels = render_offscreen(&device, &queue, &mut renderer, size);
            if i > 0 {
                assert!(pixels.iter().zip(&previous).filter(|(a, b)| a != b).count() > 1000);
            }
            for (src, dst) in pixels
                .chunks_exact(row)
                .zip(strip.chunks_exact_mut(row * 5))
            {
                dst[i * row..(i + 1) * row].copy_from_slice(src);
            }
            previous = pixels;
        }
        save_rgba_png(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/strain_views.png"),
            size * 5,
            size,
            &strip,
        );

        // Inject a known rest patch into the fragment varying, leaving the
        // actual derivative, reference, and area/legacy selection intact.
        let reference = Reference::from_recipe(&recipe).unwrap();
        let patch = [
            Vec3::ZERO,
            Vec3::new(0.24, 0., 0.),
            Vec3::new(0.06, 0.48, 0.),
        ];
        let uv = [glam::Vec2::ZERO, glam::Vec2::X, glam::Vec2::Y * 0.5];
        let expected = reachin_geometry::strain::triangle(patch, uv, reference).unwrap();
        let source = include_str!("shaders/stocking.wgsl")
            .replace(
                "out.world_pos = posed_pos;",
                "out.world_pos = vec3<f32>(0.24 * in.uv.x + 0.12 * in.uv.y, 0.96 * in.uv.y, 0.0);",
            )
            .replace(
                "out.metric = in.metric;",
                "out.metric = vec4<f32>(0.24, length(vec2<f32>(0.12,0.96)), 0.12403473, 0.2304);",
            )
            .replace(
                "out.rest_pos = in.position;",
                "out.rest_pos = out.world_pos; if (u.flags.z == 6u) { out.world_pos.y *= 1.25; }",
            )
            .replace(
                "// --- Stocking Debug Modes ---",
                "if (debug_view == 7u) { return vec4<f32>(strain.xy / 3.0, stretch / 3.0, 1.0); }
                 if (debug_view == 6u) { return vec4<f32>(strain.z / 3.0, strain.y / 3.0, stretch / 3.0, 1.0); }",
            );
        let mut probe = StockingRenderer::new(shared.clone());
        probe.prepare(&device, &queue);
        probe.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("strain_probe"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        }));
        let posed = reachin_geometry::strain::triangle(
            patch.map(|p| p * Vec3::new(1., 1.25, 1.)), uv, reference,
        ).unwrap();
        for (mode, values) in [
            (DebugViewMode::AreaRatio, [expected.hoop, expected.axial, expected.area]),
            (DebugViewMode::Shear, [posed.shear, posed.axial, posed.area]),
        ] {
            recipe.style.debug_view = mode;
            shared.lock().unwrap().set_recipe(recipe.clone());
            let pixels = render_offscreen(&device, &queue, &mut probe, size);
            let target = values.map(|v| (v * 85.).round() as u8);
            let matches = pixels
                .as_chunks::<4>().0.iter()
                .filter(|p| p.iter().zip(target).all(|(a, b)| a.abs_diff(b) <= 2))
                .count();
            assert!(
                matches > 1000,
                "expected {target:?}, got {matches} matching pixels"
            );
        }
    }

    #[test]
    fn knit_stretch_comparison() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping stretch comparison");
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.textile.denier = 45.0;
        recipe.industrial.wales_per_cm = 20.0;
        recipe.textile.oiliness = 0.52;
        recipe.textile.base_color = [0.015, 0.012, 0.022];
        let mut state = ViewportState::new(recipe.clone());
        state
            .camera
            .set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
        let shared = Arc::new(Mutex::new(state));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let size = 512;
        let row = size as usize * 4;
        let mut strip = vec![0; row * size as usize * 3];
        let mut last = 0;
        for (i, ratio) in [0.7, 1.0, 1.6].into_iter().enumerate() {
            recipe.industrial.relaxed_circumference_mm = 240.0 / ratio;
            shared.lock().unwrap().set_recipe(recipe.clone());
            let pixels = render_offscreen(&device, &queue, &mut renderer, size);
            let brightness: u64 = pixels.as_chunks::<4>().0.iter().map(|p| p[0] as u64).sum();
            assert!(
                brightness > last,
                "dark nylon should reveal more skin at {ratio}"
            );
            last = brightness;
            for (src, dst) in pixels
                .chunks_exact(row)
                .zip(strip.chunks_exact_mut(3 * row))
            {
                dst[i * row..(i + 1) * row].copy_from_slice(src);
            }
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/knit_stretch.png");
        save_rgba_png(&path, size * 3, size, &strip);

        recipe.silhouette.cut_type = reachin_core::CutType::Ankle;
        recipe.silhouette.s_end = recipe.silhouette.cut_type.default_s_end();
        {
            let mut state = shared.lock().unwrap();
            state
                .camera
                .set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
            state.set_recipe(recipe.clone());
        }
        let light = render_offscreen(&device, &queue, &mut renderer, 128);
        recipe.industrial.relaxed_circumference_mm = 340.0;
        shared.lock().unwrap().set_recipe(recipe);
        let dark = render_offscreen(&device, &queue, &mut renderer, 128);
        assert!(light.iter().zip(dark).filter(|(a, b)| **a != *b).count() > 1000);
    }

    #[test]
    fn fiber_relief_preserves_optical_coverage_and_transmittance() {
        let Some((device, queue)) = request_test_device() else {
            assert!(
                std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none(),
                "No GPU adapter available for the requested optical regression"
            );
            eprintln!("No GPU adapter available; skipping optical regression");
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.silhouette.cut_type = reachin_core::CutType::ThighHigh;
        recipe.silhouette.s_end = 0.62;
        recipe.silhouette.lace_welt = false;
        recipe.silhouette.back_seam = false;
        recipe.silhouette.thigh_squish = 0.0;
        recipe.textile.pattern = reachin_core::PatternType::None;
        recipe.textile.pattern_opacity = 0.0;
        recipe.textile.top_color = None;
        recipe.textile.pattern_color = None;
        recipe.textile.yarn_variation = 0.0;
        recipe.textile.damage_runs = 0.0;
        recipe.textile.reinforced_toe = false;
        recipe.textile.reinforced_heel = false;
        recipe.textile.reinforced_gusset = false;
        recipe.pose.preset = PosePreset::APose;
        recipe.pose.use_cc0_mannequin = true;
        recipe.pose.knee_bend = 0.0;
        recipe.pose.hip_shift = 0.0;
        recipe.pose.heel_arch = 0.0;
        recipe.pose.animate_walk = false;
        recipe.pose.transition_duration = 0.0;
        // Disable static contact so varying relaxed_circumference_mm isolates optical invariance on identical normals.
        if let Some(t) = recipe.industrial.tension.as_mut() {
            t.contact = false;
        }

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut beauty = StockingRenderer::new(shared.clone());
        let mut optics = StockingRenderer::new(shared.clone());
        optics.prepare(&device, &queue);
        // Read pre-composite optics from the actual fragment, excluding solid cuffs.
        // A negative channel tags garment pixels; normal color outputs are nonnegative.
        let source = include_str!("shaders/stocking.wgsl");
        let output = "return finish_output(lit_composite, final_alpha, encode_srgb);";
        assert_eq!(source.matches(output).count(), 1);
        let instrumented = source.replace(output, &format!(
            "if (!in_solid_region) {{ return vec4<f32>(weave_alpha, transmittance, -ndotv_geo, 1.0); }}\n    {output}"
        ));
        optics.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stocking_optics_readback"),
            source: wgpu::ShaderSource::Wgsl(instrumented.into()),
        }));

        let read_optics = |renderer: &mut StockingRenderer, recipe: &reachin_core::Recipe| {
            shared.lock().unwrap().set_recipe(recipe.clone());
            render_offscreen_with_format(
                &device,
                &queue,
                renderer,
                768,
                wgpu::TextureFormat::Rgba16Float,
            )
        };
        let read_beauty = |renderer: &mut StockingRenderer, recipe: &reachin_core::Recipe| {
            shared.lock().unwrap().set_recipe(recipe.clone());
            render_offscreen(&device, &queue, renderer, 768)
        };
        let half = |lo, hi| {
            let bits = u16::from_le_bytes([lo, hi]);
            let mantissa = f32::from(bits & 1023);
            let exponent = i32::from((bits >> 10) & 31);
            if exponent == 0 {
                mantissa * 2.0_f32.powi(-24)
            } else {
                (1.0 + mantissa / 1024.0) * 2.0_f32.powi(exponent - 15)
            }
        };

        for distance in [0.18, 1.52] {
            {
                let mut state = shared.lock().unwrap();
                if distance < 1.0 {
                    state.camera.set_yarn_closeup(0.0, 0.62);
                } else {
                    state.camera.set_front();
                }
                state.camera.distance = distance;
            }
            recipe.textile.fiber_relief = 0.0;
            let light = read_optics(&mut optics, &recipe);
            let base_beauty = read_beauty(&mut beauty, &recipe);
            let mut dense = recipe.clone();
            dense.textile.denier = 45.0;
            let heavy = read_optics(&mut optics, &dense);
            let mut stretched = recipe.clone();
            stretched.industrial.relaxed_circumference_mm = 150.0;
            let taut = read_optics(&mut optics, &stretched);
            for relief in [1.0, 2.0] {
                recipe.textile.fiber_relief = relief;
                let changed = read_optics(&mut optics, &recipe);
                let shade = read_beauty(&mut beauty, &recipe);
                let mut n = [0; 3];
                let mut outside_band_mismatch = 0;
                let mut coverage_changed = [0; 3];
                let mut trans_changed = [0; 3];
                let mut beauty_changed = [0; 3];
                let mut transmission = [[0.0; 3]; 3];
                let mut changed_transmission = [0.0_f64; 3];
                for (i, p) in light.as_chunks::<8>().0.iter().enumerate() {
                    let px = i * 8;
                    let is_garment = p[5] & 128 != 0;
                    assert_eq!(is_garment, changed[px + 5] & 128 != 0);
                    if !is_garment {
                        continue;
                    }
                    let color = i * 4;
                    assert_eq!(p[4..6], changed[px + 4..px + 6]);
                    let cov_diff = (half(p[0], p[1]) - half(changed[px], changed[px + 1])).abs() > 2e-3;
                    let tr_diff = (half(p[2], p[3]) - half(changed[px + 2], changed[px + 3])).abs() > 2e-3;
                    let deg = half(p[4], p[5] & 127).acos().to_degrees();
                    let bin = match deg {
                        0.0..=10.0 => 0,
                        40.0..=50.0 => 1,
                        70.0..=80.0 => 2,
                        _ => {
                            outside_band_mismatch += u32::from(cov_diff || tr_diff);
                            continue;
                        }
                    };
                    let ndotv = half(p[4], p[5] & 127);
                    assert!((ndotv - half(heavy[px + 4], heavy[px + 5] & 127)).abs() <= 2e-3);
                    assert!((ndotv - half(taut[px + 4], taut[px + 5] & 127)).abs() <= 2e-3);
                    n[bin] += 1;
                    coverage_changed[bin] += u32::from(cov_diff);
                    trans_changed[bin] += u32::from(tr_diff);
                    beauty_changed[bin] +=
                        u32::from(base_beauty[color..color + 3] != shade[color..color + 3]);
                    transmission[bin][0] += f64::from(half(p[2], p[3]));
                    changed_transmission[bin] += f64::from(half(changed[px + 2], changed[px + 3]));
                    transmission[bin][1] += f64::from(half(heavy[px + 2], heavy[px + 3]));
                    transmission[bin][2] += f64::from(half(taut[px + 2], taut[px + 3]));
                }
                let means = std::array::from_fn::<_, 3, _>(|i| {
                    transmission[i].map(|x| x / f64::from(n[i]))
                });
                eprintln!(
                    "distance={distance} relief={relief} samples={n:?} coverage_delta={coverage_changed:?} transmission_delta={trans_changed:?} beauty_delta={beauty_changed:?} outside_bin_delta={outside_band_mismatch} transmission[20D,45D,1.6x]={means:?}"
                );
                assert!(
                    n.iter().all(|&n| n >= 32),
                    "missing an incidence-angle band"
                );
                assert!(
                    coverage_changed.iter().all(|&c| c <= 32),
                    "coverage_changed={coverage_changed:?}"
                );
                assert!(
                    trans_changed.iter().all(|&c| c <= 32),
                    "trans_changed={trans_changed:?}"
                );
                assert!(
                    outside_band_mismatch <= 64,
                    "outside_band_mismatch={outside_band_mismatch}"
                );
                for (i, mean) in means.iter().enumerate() {
                    let changed_mean = changed_transmission[i] / f64::from(n[i]);
                    assert!(
                        (mean[0] - changed_mean).abs() < 1e-4,
                        "bin {i} mean transmission drifted: {} vs {changed_mean}",
                        mean[0]
                    );
                }
                assert!(
                    beauty_changed.iter().sum::<u32>() > 100,
                    "fiber relief no longer affects shading"
                );
                for [base, heavier, tauter] in means {
                    assert!(heavier < base && base < tauter);
                }
            }
        }
    }

    #[test]
    fn material_edits_update_the_shaded_view() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping dye preview");
            return;
        };
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.textile.denier = 75.0;
        recipe.textile.base_color = [0.012, 0.018, 0.060];
        let mut state = ViewportState::new(recipe.clone());
        state.camera.distance = 0.88;
        state.camera.target = Vec3::new(0.0, 0.40, 0.02);
        state.camera.yaw = 0.25;
        let shared = Arc::new(Mutex::new(state));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let size = 512;
        let mut previous = render_offscreen(&device, &queue, &mut renderer, size);
        for step in 0..4 {
            match step {
                0 => recipe.textile.top_color = Some([0.36, 0.028, 0.11]),
                1 => recipe.textile.fiber_relief = 1.65,
                2 => recipe.textile.yarn_variation = 0.65,
                _ => {
                    recipe.textile.pattern = reachin_core::PatternType::PolkaDot;
                    recipe.textile.pattern_scale = 1.35;
                    recipe.textile.pattern_color = Some([0.95, 0.61, 0.27]);
                }
            }
            shared.lock().unwrap().set_recipe(recipe.clone());
            let pixels = render_offscreen(&device, &queue, &mut renderer, size);
            let changes = pixels.iter().zip(&previous).filter(|(a, b)| a != b).count();
            assert!(
                changes > 500,
                "material edit {step} did not affect the frame"
            );
            previous = pixels;
        }
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../exports/material_preview.png");
        save_rgba_png(&path, size, size, &previous);
    }

    #[test]
    fn renders_showcase_contact_sheet_2x2() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping showcase contact sheet test");
            return;
        };

        let tile = 512u32;
        let grid_size = tile * 2;
        let mut grid = vec![0u8; (grid_size * grid_size * 4) as usize];

        let initial = find_preset("sheer_20d_black").expect("preset exists");
        let shared = Arc::new(Mutex::new(ViewportState::new(initial)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        struct Shot {
            tx: usize,
            ty: usize,
            preset_id: &'static str,
            lighting: LightingPreset,
            yaw: f32,
            pitch: f32,
            dist: f32,
            target_y: f32,
        }

        let shots = [
            // TL: sheer_20d_black (FashionSoftbox, 3/4 view)
            Shot {
                tx: 0,
                ty: 0,
                preset_id: "sheer_20d_black",
                lighting: LightingPreset::FashionSoftbox,
                yaw: 0.36,
                pitch: 0.14,
                dist: 1.50,
                target_y: 0.50,
            },
            // TR: glossy_oil_15d (WarmRim, closer 3/4 view)
            Shot {
                tx: 1,
                ty: 0,
                preset_id: "glossy_oil_15d",
                lighting: LightingPreset::WarmRim,
                yaw: -0.34,
                pitch: 0.12,
                dist: 1.18,
                target_y: 0.56,
            },
            // BL: 95D fishnet (DramaticDark, 3/4 view)
            Shot {
                tx: 0,
                ty: 1,
                preset_id: "ripped_fishnet_punk",
                lighting: LightingPreset::DramaticDark,
                yaw: 0.38,
                pitch: 0.12,
                dist: 1.38,
                target_y: 0.52,
            },
            // BR: 65D ribbed over-knee (AnimeKey, 3/4 view)
            Shot {
                tx: 1,
                ty: 1,
                preset_id: "jk_striped_overknee",
                lighting: LightingPreset::AnimeKey,
                yaw: -0.30,
                pitch: 0.13,
                dist: 1.44,
                target_y: 0.50,
            },
        ];

        for shot in shots {
            let mut r = find_preset(shot.preset_id).expect("preset must exist");
            r.style.lighting = shot.lighting;
            {
                let mut guard = shared.lock().unwrap();
                guard.set_recipe(r);
                guard.camera.yaw = shot.yaw;
                guard.camera.pitch = shot.pitch;
                guard.camera.distance = shot.dist;
                guard.camera.target = Vec3::new(0.0, shot.target_y, 0.02);
                guard.camera_revision = guard.camera_revision.wrapping_add(1);
            }
            let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
            assert_eq!(pixels.len(), (tile * tile * 4) as usize);

            // Copy tile into 2×2 grid.
            for row in 0..tile {
                let src_start = (row * tile * 4) as usize;
                let dst_row = shot.ty as u32 * tile + row;
                let dst_start = ((dst_row * grid_size + shot.tx as u32 * tile) * 4) as usize;
                grid[dst_start..dst_start + (tile * 4) as usize]
                    .copy_from_slice(&pixels[src_start..src_start + (tile * 4) as usize]);
            }
        }

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/showcase_grid.png");
        save_rgba_png(&out_path, grid_size, grid_size, &grid);
        assert!(out_path.exists(), "showcase_grid.png must be written");
    }

    #[test]
    fn renders_pose_showcase_2x2() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping pose showcase test");
            return;
        };

        let tile = 512u32;
        let grid_size = tile * 2;
        let mut grid = vec![0u8; (grid_size * grid_size * 4) as usize];

        let initial = find_preset("sheer_20d_black").expect("preset exists");
        let shared = Arc::new(Mutex::new(ViewportState::new(initial)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        struct PoseShot {
            tx: usize,
            ty: usize,
            preset_id: &'static str,
            pose: PosePreset,
            lighting: LightingPreset,
            finish: MannequinFinish,
            yaw: f32,
            pitch: f32,
            dist: f32,
            target_y: f32,
        }

        let shots = [
            PoseShot {
                tx: 0,
                ty: 0,
                preset_id: "sheer_20d_black",
                pose: PosePreset::Contrapposto,
                lighting: LightingPreset::FashionSoftbox,
                finish: MannequinFinish::NaturalSkin,
                yaw: 0.36,
                pitch: 0.14,
                dist: 1.55,
                target_y: 0.50,
            },
            PoseShot {
                tx: 1,
                ty: 0,
                preset_id: "glossy_oil_15d",
                pose: PosePreset::HighHeel,
                lighting: LightingPreset::WarmRim,
                finish: MannequinFinish::StudioClay,
                yaw: -0.38,
                pitch: 0.12,
                dist: 1.48,
                target_y: 0.50,
            },
            PoseShot {
                tx: 0,
                ty: 1,
                preset_id: "ripped_fishnet_punk",
                pose: PosePreset::WalkStride,
                lighting: LightingPreset::DramaticDark,
                finish: MannequinFinish::NaturalSkin,
                yaw: 0.56,
                pitch: 0.14,
                dist: 1.78,
                target_y: 0.46,
            },
            PoseShot {
                tx: 1,
                ty: 1,
                preset_id: "sheer_20d_black",
                pose: PosePreset::Squat,
                lighting: LightingPreset::FashionSoftbox,
                finish: MannequinFinish::NaturalSkin,
                yaw: 0.68,
                pitch: 0.16,
                dist: 1.62,
                target_y: 0.36,
            },
        ];

        for shot in shots {
            let mut r = find_preset(shot.preset_id).expect("preset must exist");
            r.pose.preset = shot.pose;
            r.pose.mannequin_finish = shot.finish;
            r.pose.animate_walk = false;
            r.pose.use_cc0_mannequin = true;
            r.style.lighting = shot.lighting;
            {
                let mut guard = shared.lock().unwrap();
                guard.set_recipe(r);
                guard.snap_pose();
                guard.anim_time_sec = 0.0;
                guard.camera.yaw = shot.yaw;
                guard.camera.pitch = shot.pitch;
                guard.camera.distance = shot.dist;
                guard.camera.target = Vec3::new(0.0, shot.target_y, 0.06);
                guard.camera_revision = guard.camera_revision.wrapping_add(1);
            }
            let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
            assert_eq!(pixels.len(), (tile * tile * 4) as usize);

            for row in 0..tile {
                let src_start = (row * tile * 4) as usize;
                let dst_row = shot.ty as u32 * tile + row;
                let dst_start = ((dst_row * grid_size + shot.tx as u32 * tile) * 4) as usize;
                grid[dst_start..dst_start + (tile * 4) as usize]
                    .copy_from_slice(&pixels[src_start..src_start + (tile * 4) as usize]);
            }
        }

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/showcase_poses.png");
        save_rgba_png(&out_path, grid_size, grid_size, &grid);
        assert!(out_path.exists(), "showcase_poses.png must be written");
    }

    #[test]
    fn renders_verify_seated_side_and_3q() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping seated verify test");
            return;
        };

        let tile = 512u32;
        let width = tile * 2;
        let mut strip = vec![0u8; (width * tile * 4) as usize];

        let mut r = find_preset("sheer_20d_black").expect("preset exists");
        r.silhouette.cut_type = reachin_core::CutType::Pantyhose;
        r.silhouette.s_end = 1.0;
        r.silhouette.back_seam = true;
        r.pose.preset = PosePreset::Seated;
        r.pose.animate_walk = false;
        r.pose.use_cc0_mannequin = true;
        r.pose.mannequin_finish = MannequinFinish::NaturalSkin;
        r.style.lighting = LightingPreset::FashionSoftbox;

        let shared = Arc::new(Mutex::new(ViewportState::new(r)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        let views = [
            // Left: pure side view matching user screenshot angle.
            (0usize, std::f32::consts::FRAC_PI_2, 0.04f32, 1.58f32, 0.44f32, 0.14f32),
            // Right: 3/4 view to inspect front hip crease, knees & back seam.
            (1usize, 0.72f32, 0.12f32, 1.58f32, 0.44f32, 0.14f32),
        ];

        for (tx, yaw, pitch, dist, target_y, target_z) in views {
            {
                let mut guard = shared.lock().unwrap();
                guard.snap_pose();
                guard.anim_time_sec = 0.0;
                guard.camera.yaw = yaw;
                guard.camera.pitch = pitch;
                guard.camera.distance = dist;
                guard.camera.target = Vec3::new(0.0, target_y, target_z);
                guard.camera_revision = guard.camera_revision.wrapping_add(1);
            }
            let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
            for row in 0..tile {
                let src = (row * tile * 4) as usize;
                let dst = ((row * width + tx as u32 * tile) * 4) as usize;
                strip[dst..dst + (tile * 4) as usize]
                    .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
            }
        }

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/verify_seated_side.png");
        save_rgba_png(&out_path, width, tile, &strip);
        assert!(out_path.exists(), "verify_seated_side.png must be written");
    }

    #[test]
    fn renders_verify_transition_strip() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping transition verify test");
            return;
        };

        let tile = 384u32;
        let width = tile * 4;
        let mut strip = vec![0u8; (width * tile * 4) as usize];

        let mut r = find_preset("sheer_20d_black").expect("preset exists");
        r.silhouette.cut_type = reachin_core::CutType::Pantyhose;
        r.silhouette.s_end = 1.0;
        r.silhouette.back_seam = true;
        r.pose.preset = PosePreset::Relaxed;
        r.pose.animate_walk = false;
        r.pose.transition_duration = 0.55;
        r.pose.use_cc0_mannequin = true;
        r.style.lighting = LightingPreset::FashionSoftbox;

        let shared = Arc::new(Mutex::new(ViewportState::new(r)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        {
            let mut guard = shared.lock().unwrap();
            guard.camera.yaw = std::f32::consts::FRAC_PI_2;
            guard.camera.pitch = 0.04;
            guard.camera.distance = 1.68;
            guard.camera.target = Vec3::new(0.0, 0.46, 0.14);
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
            // Settle initial Relaxed pose at t = 1.0s.
            guard.anim_time_sec = 1.0;
        }
        let _ = render_offscreen(&device, &queue, &mut renderer, tile);

        // Simulate 10s idle gap, then switch Relaxed -> Seated.
        {
            let mut guard = shared.lock().unwrap();
            guard.update_recipe(|rc| rc.pose.preset = PosePreset::Seated);
            assert!(guard.needs_animation());
        }

        let timestamps = [11.00f32, 11.18, 11.36, 11.55];
        let mut frames: Vec<Vec<u8>> = Vec::with_capacity(timestamps.len());
        for (idx, &t) in timestamps.iter().enumerate() {
            {
                let mut guard = shared.lock().unwrap();
                guard.anim_time_sec = t;
            }
            let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
            for row in 0..tile {
                let src = (row * tile * 4) as usize;
                let dst = ((row * width + idx as u32 * tile) * 4) as usize;
                strip[dst..dst + (tile * 4) as usize]
                    .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
            }
            frames.push(pixels);
        }

        // Verify consecutive frames are visually distinct (smooth animation, no snap).
        let mean_abs_diff = |a: &[u8], b: &[u8]| -> f32 {
            let sum: u64 = a
                .iter()
                .zip(b.iter())
                .map(|(&x, &y)| x.abs_diff(y) as u64)
                .sum();
            sum as f32 / a.len() as f32
        };
        for pair in frames.windows(2) {
            let diff = mean_abs_diff(&pair[0], &pair[1]);
            assert!(
                diff > 0.5,
                "transition frames must differ visibly (got mean abs diff {diff:.3})"
            );
        }

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/verify_transition_strip.png");
        save_rgba_png(&out_path, width, tile, &strip);
        assert!(
            out_path.exists(),
            "verify_transition_strip.png must be written"
        );
    }

    #[test]
    fn verify_accessories_showcase_render() {
        use reachin_core::find_accessory_kit;

        let Some((device, queue)) = request_test_device() else {
            eprintln!("skipping GPU test: no adapter available");
            return;
        };

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.pose.use_cc0_mannequin = true;
        recipe.pose.mannequin_finish = MannequinFinish::NaturalSkin;
        recipe.pose.transition_duration = 0.0;
        recipe.style.lighting = LightingPreset::FashionSoftbox;

        // Combine multiple kits to verify garter belt, leg straps, heart ring,
        // draped chain, lace frill, bow, and pearl/cross charms together.
        let mut acc = find_accessory_kit("french_garter").unwrap().accessories;
        acc.extend(find_accessory_kit("tech_harness_chain").unwrap().accessories);
        acc.extend(find_accessory_kit("lolita_frill_bow").unwrap().accessories);
        recipe.accessories = acc;

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
        let mut renderer = StockingRenderer::new(shared.clone());

        let tile = 512u32;
        let width = tile * 2;
        let mut strip = vec![0u8; (width * tile * 4) as usize];

        let views = [
            (PosePreset::Relaxed, 0.35f32, 0.08f32, 1.48f32, Vec3::new(0.0, 0.56, 0.02)),
            (PosePreset::Seated, 0.92f32, 0.14f32, 1.56f32, Vec3::new(0.0, 0.48, 0.14)),
        ];

        for (idx, (pose, yaw, pitch, dist, target)) in views.into_iter().enumerate() {
            {
                let mut guard = shared.lock().unwrap();
                guard.update_recipe(|rc| rc.pose.preset = pose);
                guard.snap_pose();
                guard.camera.yaw = yaw;
                guard.camera.pitch = pitch;
                guard.camera.distance = dist;
                guard.camera.target = target;
                guard.camera_revision = guard.camera_revision.wrapping_add(1);
            }
            let pixels = render_offscreen(&device, &queue, &mut renderer, tile);
            for row in 0..tile {
                let src = (row * tile * 4) as usize;
                let dst = ((row * width + idx as u32 * tile) * 4) as usize;
                strip[dst..dst + (tile * 4) as usize]
                    .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
            }
        }

        let stats = shared.lock().unwrap().stats;
        assert!(stats.accessory_tris > 0, "expected rendered accessory triangles");

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/verify_accessories_showcase.png");
        save_rgba_png(&out_path, width, tile, &strip);
        assert!(out_path.exists());
    }

    #[test]
    fn dynamic_preview_and_disabled_fallback() {
        use reachin_core::{dynamics::DynamicConfig, industrial::IndustrialSpec};

        let Some((device, queue)) = request_test_device() else {
            eprintln!("skipping GPU test: no adapter available");
            return;
        };

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        let mut spec =
            IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        spec.dynamics = Some(DynamicConfig {
            enabled: false,
            ..Default::default()
        });
        recipe.industrial = spec;
        recipe.pose.transition_duration = 0.0;
        // Disable static contact so varying relaxed_circumference_mm isolates optical invariance on identical normals.
        if let Some(t) = recipe.industrial.tension.as_mut() {
            t.contact = false;
        }

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        let static_frame = render_offscreen(&device, &queue, &mut renderer, 256);
        let static_index_count = renderer.stocking_mesh.as_ref().unwrap().index_count;

        recipe.industrial.dynamics.as_mut().unwrap().enabled = true;
        {
            let mut guard = shared.lock().unwrap();
            guard.set_recipe(recipe.clone());
            guard.play_dynamic_sequence();
        }
        let dyn_frame = render_offscreen(&device, &queue, &mut renderer, 256);
        assert!(dyn_frame.iter().any(|&b| b > 20));
        assert!(!shared.lock().unwrap().dynamic_status.is_empty());

        let mesh = renderer.stocking_mesh.as_ref().unwrap();
        let buffers = (mesh.vertex.clone(), mesh.index.clone());
        let first_tick = shared.lock().unwrap().dynamic_time_sec;
        shared.lock().unwrap().anim_time_sec += 0.05;
        render_offscreen(&device, &queue, &mut renderer, 256);
        let mesh = renderer.stocking_mesh.as_ref().unwrap();
        assert_eq!(mesh.vertex, buffers.0);
        assert_eq!(mesh.index, buffers.1);
        assert_eq!(shared.lock().unwrap().dynamic_time_sec, first_tick + 1. / 60.);

        // Disabling dynamics restores the original static preview path cleanly.
        recipe.industrial.dynamics.as_mut().unwrap().enabled = false;
        {
            let mut guard = shared.lock().unwrap();
            guard.anim_time_sec = 0.0;
            guard.set_recipe(recipe);
        }
        let restored = render_offscreen(&device, &queue, &mut renderer, 256);
        assert_eq!(renderer.stocking_mesh.as_ref().unwrap().index_count, static_index_count);
        for (pa, pb) in restored.as_chunks::<4>().0.iter().zip(static_frame.as_chunks::<4>().0) {
            assert!(pa[3].abs_diff(pb[3]) <= 1, "alpha mask mismatch: {} vs {}", pa[3], pb[3]);
        }
        assert_frames_match(&restored, &static_frame, 4, 64, "dynamics disabled fallback");
    }

    #[test]
    fn renders_silk_reference_triptych() {
        use reachin_core::{
            CutType, PatternType, StyleProfile, WeaveType,
            covered::Hand,
            covered::Process,
            industrial::{Covering, IndustrialSpec, Source, Unit, Yarn},
        };

        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping silk reference triptych test");
            return;
        };

        let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
            material: material.to_owned(),
            linear_density,
            unit,
            filaments,
        };
        let make_scy = |length: f64, core_d: f64, cover_d: f64, filaments: u32, wales: f64, courses: f64, l_mm: f64| IndustrialSpec {
            version: 1,
            tension: Some(reachin_core::tension::default_nominal_profile()),
            dynamics: None,
            fabric_source: Source::Nominal,
            covering: Covering::SCY,
            scy: Some(Process {
                draft: 3.0,
                turns_per_m: 1850.0,
                hand: Hand::Z,
                reference_mm: 5.0,
                core_kg_m3: 1200.0,
                cover_kg_m3: 1140.0,
            }),
            dcy: None,
            acy: None,
            components: vec![
                yarn("PU", core_d, Unit::D, 1),
                yarn("PA66", cover_d, Unit::D, filaments),
            ],
            relaxed_circumference_mm: 240.0,
            relaxed_length_mm: length,
            wales_per_cm: wales,
            courses_per_cm: courses,
            loop_length_mm: l_mm,
            needle_count: Some(400),
            cylinder_diameter_in: Some(4.0),
        };

        let tile = 512u32;
        let width = tile * 3;
        let mut strip = vec![0u8; (width * tile * 4) as usize];
        let copy_tile = |strip: &mut [u8], tile_idx: u32, pixels: &[u8]| {
            for row in 0..tile {
                let src = (row * tile * 4) as usize;
                let dst = ((row * width + tile_idx * tile) * 4) as usize;
                strip[dst..dst + (tile * 4) as usize]
                    .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
            }
        };

        // Ref 1: Dark espresso-brown 34D sheer diamond jacquard + macro micro-glints.
        let mut ref1 = find_preset("sheer_20d_black").unwrap();
        ref1.textile.weave_type = WeaveType::PlainSheerNylon;
        ref1.textile.base_color = [0.062, 0.036, 0.032];
        ref1.textile.denier = 34.0;
        ref1.textile.sheen = 0.78;
        ref1.textile.oiliness = 0.62;
        ref1.textile.stretch_power = 1.40;
        ref1.textile.fiber_relief = 1.35;
        ref1.textile.yarn_variation = 0.30;
        ref1.textile.pattern = PatternType::DiamondJacquard;
        ref1.textile.pattern_scale = 1.6;
        ref1.textile.pattern_opacity = 0.88;
        ref1.style.profile = StyleProfile::PhotorealPbr;
        ref1.style.lighting = LightingPreset::FashionSoftbox;
        ref1.style.macro_dof = 0.35;
        ref1.style.bloom_strength = 0.20;
        ref1.style.flyaway_fuzz = 0.42;
        ref1.pose.transition_duration = 0.0;
        ref1.industrial = make_scy(620.0, 18.0, 15.0, 7, 22.0, 36.0, 1.8);

        let shared = Arc::new(Mutex::new(ViewportState::new(ref1.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        {
            let mut state = shared.lock().unwrap();
            state.camera.set_yarn_closeup(ref1.silhouette.s_start, ref1.silhouette.s_end);
            state.camera.distance = 0.14;
            state.snap_pose();
        }
        let img1 = render_offscreen(&device, &queue, &mut renderer, tile);
        copy_tile(&mut strip, 0, &img1);

        // Verify DiamondJacquard visibly differs from PatternType::None.
        let mut ref1_plain = ref1.clone();
        ref1_plain.textile.pattern = PatternType::None;
        shared.lock().unwrap().set_recipe(ref1_plain);
        let img1_plain = render_offscreen(&device, &queue, &mut renderer, tile);
        let jac_diff = img1
            .iter()
            .zip(&img1_plain)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert!(jac_diff > 2000, "DiamondJacquard should visibly alter macro render (diff={jac_diff})");

        // Ref 2: Luminous ivory-white 28D fine openwork EyeletLace macro against DramaticDark backdrop.
        let mut ref2 = ref1.clone();
        ref2.textile.base_color = [0.98, 0.93, 0.93];
        ref2.textile.skin_color = [0.95, 0.76, 0.70];
        ref2.textile.denier = 28.0;
        ref2.textile.sheen = 0.82;
        ref2.textile.oiliness = 0.12;
        ref2.textile.stretch_power = 1.30;
        ref2.textile.fiber_relief = 1.28;
        ref2.textile.yarn_variation = 0.52;
        ref2.textile.pattern = PatternType::EyeletLace;
        ref2.textile.pattern_scale = 1.35;
        ref2.textile.pattern_opacity = 0.92;
        ref2.style.lighting = LightingPreset::DramaticDark;
        ref2.style.macro_dof = 0.40;
        ref2.style.bloom_strength = 0.24;
        ref2.style.flyaway_fuzz = 0.48;
        ref2.industrial = make_scy(640.0, 20.0, 20.0, 24, 20.0, 34.0, 1.9);
        {
            let mut state = shared.lock().unwrap();
            state.set_recipe(ref2.clone());
            state.camera.set_yarn_closeup(ref2.silhouette.s_start, ref2.silhouette.s_end);
            state.camera.distance = 0.15;
            state.snap_pose();
        }
        let img2 = render_offscreen(&device, &queue, &mut renderer, tile);
        copy_tile(&mut strip, 1, &img2);

        // Verify EyeletLace creates strong local luminance variation (strands vs open pores).
        let center_luma: Vec<f32> = (180..332)
            .flat_map(|y| (180..332).map(move |x| (y, x)))
            .map(|(y, x)| {
                let i = ((y * tile + x) * 4) as usize;
                0.2126 * img2[i] as f32 + 0.7152 * img2[i + 1] as f32 + 0.0722 * img2[i + 2] as f32
            })
            .collect();
        let min_l = center_luma.iter().copied().fold(f32::INFINITY, f32::min);
        let max_l = center_luma.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_l - min_l > 45.0,
            "EyeletLace macro should exhibit clear pore/strand contrast (range={:.1})",
            max_l - min_l
        );

        // Ref 3: StudioCobalt high-cover multifilament DCY pantyhose.
        let mut ref3 = find_preset("sheer_20d_black").unwrap();
        ref3.silhouette.cut_type = CutType::Pantyhose;
        ref3.silhouette.s_end = ref3.default_s_end_for_cut(CutType::Pantyhose);
        ref3.silhouette.thigh_squish = 0.0;
        ref3.textile.base_color = [0.028, 0.026, 0.031];
        ref3.textile.skin_color = [0.93, 0.76, 0.69];
        ref3.textile.denier = 38.0;
        ref3.textile.sheen = 0.30;
        ref3.textile.oiliness = 0.02;
        ref3.textile.stretch_power = 1.65;
        ref3.textile.yarn_variation = 0.16;
        ref3.textile.pattern = PatternType::None;
        ref3.style.profile = StyleProfile::PhotorealPbr;
        ref3.style.lighting = LightingPreset::StudioCobalt;
        ref3.style.rim_strength = 0.10;
        ref3.style.macro_dof = 0.08;
        ref3.style.bloom_strength = 0.08;
        ref3.style.flyaway_fuzz = 0.18;
        ref3.pose.preset = PosePreset::Relaxed;
        ref3.pose.heel_arch = 0.45;
        ref3.pose.knee_bend = 0.10;
        ref3.pose.hip_shift = 0.16;
        ref3.pose.transition_duration = 0.0;
        ref3.industrial = IndustrialSpec {
            version: 1,
            tension: Some(reachin_core::tension::default_nominal_profile()),
            dynamics: None,
            fabric_source: Source::Nominal,
            covering: Covering::DCY,
            scy: None,
            dcy: Some(reachin_core::covered::DcyProcess {
                draft: 2.8,
                inner_turns_per_m: 1400.0,
                inner_hand: Hand::S,
                outer_turns_per_m: 1400.0,
                outer_hand: Hand::Z,
                reference_mm: 5.0,
                core_kg_m3: 1200.0,
                inner_kg_m3: 1140.0,
                outer_kg_m3: 1140.0,
            }),
            acy: None,
            components: vec![
                yarn("PU", 20.0, Unit::D, 1),
                yarn("PA66", 20.0, Unit::D, 24),
                yarn("PA66", 20.0, Unit::D, 24),
            ],
            relaxed_circumference_mm: 245.0,
            relaxed_length_mm: 800.0,
            wales_per_cm: 30.0,
            courses_per_cm: 48.0,
            loop_length_mm: 1.9,
            needle_count: Some(600),
            cylinder_diameter_in: Some(4.0),
        };
        {
            let mut state = shared.lock().unwrap();
            state.set_recipe(ref3);
            state.camera.target = Vec3::new(0.0, 0.43, 0.02);
            state.camera.distance = 1.28;
            state.camera.yaw = -0.18;
            state.camera.pitch = 0.04;
            state.snap_pose();
        }
        let img3 = render_offscreen(&device, &queue, &mut renderer, tile);
        copy_tile(&mut strip, 2, &img3);

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/verify_silk_triptych.png");
        save_rgba_png(&out_path, width, tile, &strip);
        assert!(out_path.exists(), "verify_silk_triptych.png must be written");
    }

    #[test]
    fn hdr_transmission_shadows_ibl_and_postfx_work() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping HDR/IBL/shadow/postfx test");
            return;
        };

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.pose.transition_duration = 0.0;
        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);

        // 1. All 6 LightingPresets generate valid HDR IBLs and render cleanly.
        for preset in LightingPreset::ALL {
            recipe.style.lighting = preset;
            shared.lock().unwrap().set_recipe(recipe.clone());
            let frame = render_offscreen(&device, &queue, &mut renderer, 256);
            assert!(
                frame.as_chunks::<4>().0.iter().any(|pixel| {
                    pixel[..3].iter().zip(&frame[..3]).any(|(&a, &b)| a.abs_diff(b) > 16)
                }),
                "LightingPreset::{preset:?} rendered blank frame"
            );
        }

        // 2. Post-FX (macro DoF + bloom + flyaway fuzz) visibly alters the macro render cleanly.
        recipe.style.lighting = LightingPreset::FashionSoftbox;
        recipe.style.macro_dof = 0.0;
        recipe.style.bloom_strength = 0.0;
        recipe.style.flyaway_fuzz = 0.0;
        {
            let mut state = shared.lock().unwrap();
            state.set_recipe(recipe.clone());
            state.camera.set_yarn_closeup(recipe.silhouette.s_start, recipe.silhouette.s_end);
            state.camera.distance = 0.22;
            state.snap_pose();
        }
        let base = render_offscreen(&device, &queue, &mut renderer, 256);

        recipe.style.macro_dof = 0.55;
        recipe.style.bloom_strength = 0.35;
        recipe.style.flyaway_fuzz = 0.65;
        shared.lock().unwrap().set_recipe(recipe);
        let fx = render_offscreen(&device, &queue, &mut renderer, 256);

        let diff = base
            .iter()
            .zip(&fx)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert!(
            diff > 500,
            "HDR post-FX + flyaway shell should visibly alter macro render (diff={diff})"
        );
    }

    #[test]
    fn renders_photo3_editorial_replica() {
        use reachin_core::{
            CutType, PatternType, StyleProfile, WeaveType,
            covered::{DcyProcess, Hand},
            industrial::{Covering, IndustrialSpec, Source, Unit, Yarn},
        };

        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping photo3 replica test");
            return;
        };

        let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
            material: material.to_owned(),
            linear_density,
            unit,
            filaments,
        };

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::Pantyhose);
        recipe.silhouette.thigh_squish = 0.0;
        recipe.textile.weave_type = WeaveType::PlainSheerNylon;
        recipe.textile.base_color = [0.028, 0.026, 0.031];
        recipe.textile.skin_color = [0.93, 0.76, 0.69];
        recipe.textile.denier = 38.0;
        recipe.textile.sheen = 0.30;
        recipe.textile.oiliness = 0.02;
        recipe.textile.stretch_power = 1.65;
        recipe.textile.yarn_variation = 0.16;
        recipe.textile.pattern = PatternType::None;
        recipe.style.profile = StyleProfile::PhotorealPbr;
        recipe.style.lighting = LightingPreset::StudioCobalt;
        recipe.style.rim_strength = 0.10;
        recipe.style.macro_dof = 0.08;
        recipe.style.bloom_strength = 0.08;
        recipe.style.flyaway_fuzz = 0.18;
        recipe.pose.preset = PosePreset::Relaxed;
        recipe.pose.heel_arch = 0.45;
        recipe.pose.knee_bend = 0.10;
        recipe.pose.hip_shift = 0.16;
        recipe.pose.transition_duration = 0.0;
        recipe.industrial = IndustrialSpec {
            version: 1,
            tension: Some(reachin_core::tension::default_nominal_profile()),
            dynamics: None,
            fabric_source: Source::Nominal,
            covering: Covering::DCY,
            scy: None,
            dcy: Some(DcyProcess {
                draft: 2.8,
                inner_turns_per_m: 1400.0,
                inner_hand: Hand::S,
                outer_turns_per_m: 1400.0,
                outer_hand: Hand::Z,
                reference_mm: 5.0,
                core_kg_m3: 1200.0,
                inner_kg_m3: 1140.0,
                outer_kg_m3: 1140.0,
            }),
            acy: None,
            components: vec![
                yarn("PU", 20.0, Unit::D, 1),
                yarn("PA66", 20.0, Unit::D, 24),
                yarn("PA66", 20.0, Unit::D, 24),
            ],
            relaxed_circumference_mm: 245.0,
            relaxed_length_mm: 800.0,
            wales_per_cm: 30.0,
            courses_per_cm: 48.0,
            loop_length_mm: 1.9,
            needle_count: Some(600),
            cylinder_diameter_in: Some(4.0),
        };

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        {
            let mut state = shared.lock().unwrap();
            state.camera.target = Vec3::new(0.0, 0.43, 0.02);
            state.camera.distance = 1.28;
            state.camera.yaw = -0.18;
            state.camera.pitch = 0.04;
            state.snap_pose();
        }

        let (w, h) = (640u32, 800u32);
        let pixels = render_offscreen_rect(
            &device,
            &queue,
            &mut renderer,
            w,
            h,
            wgpu::TextureFormat::Rgba8Unorm,
        );

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/replica_photo3.png");
        save_rgba_png(&out_path, w, h, &pixels);
        assert!(out_path.exists(), "replica_photo3.png must be written");

        // Compare stretched front thigh center luminance vs denser lower ankle band.
        let band_luma = |y0: u32, y1: u32, x0: u32, x1: u32| -> f32 {
            let mut sum = 0.0f64;
            let mut count = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * w + x) * 4) as usize;
                    let r = pixels[i] as f64;
                    let g = pixels[i + 1] as f64;
                    let b = pixels[i + 2] as f64;
                    // Skip blue cyclorama backdrop pixels (strongly blue-dominant).
                    if b > r + 28.0 && b > g + 22.0 {
                        continue;
                    }
                    sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    count += 1;
                }
            }
            if count == 0 {
                0.0
            } else {
                (sum / count as f64) as f32
            }
        };
        let thigh = band_luma(112, 208, 180, 460);
        let calf = band_luma(360, 460, 180, 460);
        let ankle = band_luma(544, 624, 180, 460);
        eprintln!("Photo 3 replica luminance: thigh={thigh:.1}, calf={calf:.1}, ankle={ankle:.1}");
        assert!(
            thigh > calf && calf > ankle,
            "Expected monotonic top-to-bottom darkening: thigh={thigh:.1} > calf={calf:.1} > ankle={ankle:.1}"
        );
    }

    #[test]
    fn renders_photo2_grey_velvet_replica() {
        use reachin_core::{
            CutType, PatternType, StyleProfile, WeaveType,
            covered::AcyProcess,
            industrial::{Covering, IndustrialSpec, Source, Unit, Yarn},
        };

        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping photo2 replica test");
            return;
        };

        let yarn = |material: &str, linear_density: f64, unit: Unit, filaments: u32| Yarn {
            material: material.to_owned(),
            linear_density,
            unit,
            filaments,
        };

        let mut recipe = find_preset("velvet_120d_matte").unwrap();
        recipe.silhouette.cut_type = CutType::Pantyhose;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::Pantyhose);
        recipe.silhouette.thigh_squish = 0.0;
        recipe.textile.weave_type = WeaveType::OpaqueVelvet;
        recipe.textile.base_color = [0.36, 0.34, 0.35];
        recipe.textile.skin_color = [0.92, 0.77, 0.70];
        recipe.textile.denier = 52.0;
        recipe.textile.sheen = 0.28;
        recipe.textile.oiliness = 0.01;
        recipe.textile.stretch_power = 1.45;
        recipe.textile.yarn_variation = 0.14;
        recipe.textile.pattern = PatternType::None;
        recipe.style.profile = StyleProfile::PhotorealPbr;
        recipe.style.lighting = LightingPreset::HighKey;
        recipe.style.rim_strength = 0.12;
        recipe.style.macro_dof = 0.0;
        recipe.style.bloom_strength = 0.04;
        recipe.style.flyaway_fuzz = 0.16;
        recipe.pose.preset = PosePreset::SeatedCrossed;
        recipe.pose.transition_duration = 0.0;
        recipe.industrial = IndustrialSpec {
            version: 1,
            tension: Some(reachin_core::tension::default_nominal_profile()),
            dynamics: None,
            fabric_source: Source::Nominal,
            covering: Covering::ACY,
            scy: None,
            dcy: None,
            acy: Some(AcyProcess {
                draft: 2.8,
                nips_per_m: 140.0,
                entangle_factor: 0.65,
                reference_mm: 20.0,
                core_kg_m3: 1200.0,
                cover_kg_m3: 1140.0,
            }),
            components: vec![
                yarn("PU", 30.0, Unit::D, 1),
                yarn("PA66", 50.0, Unit::D, 72),
            ],
            relaxed_circumference_mm: 245.0,
            relaxed_length_mm: 800.0,
            wales_per_cm: 28.0,
            courses_per_cm: 48.0,
            loop_length_mm: 1.65,
            needle_count: Some(560),
            cylinder_diameter_in: Some(4.0),
        };

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe)));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        {
            let mut state = shared.lock().unwrap();
            state.camera.target = Vec3::new(0.0, 0.36, 0.22);
            state.camera.distance = 1.48;
            state.camera.yaw = 0.88;
            state.camera.pitch = 0.08;
            state.snap_pose();
        }

        let (w, h) = (640u32, 800u32);
        let pixels = render_offscreen_rect(
            &device,
            &queue,
            &mut renderer,
            w,
            h,
            wgpu::TextureFormat::Rgba8Unorm,
        );

        let out_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../exports/replica_photo2.png");
        save_rgba_png(&out_path, w, h, &pixels);
        assert!(out_path.exists(), "replica_photo2.png must be written");

        // Top-right corner is clean HighKey studio backdrop.
        let bg_rgb = {
            let mut sum = [0.0f64; 3];
            let mut n = 0u64;
            for y in 20..80 {
                for x in 560..620 {
                    let i = ((y * w + x) * 4) as usize;
                    for c in 0..3 {
                        sum[c] += pixels[i + c] as f64;
                    }
                    n += 1;
                }
            }
            sum.map(|v| (v / n as f64) as f32)
        };
        let bg_luma = 0.2126 * bg_rgb[0] + 0.7152 * bg_rgb[1] + 0.0722 * bg_rgb[2];

        let stats = |y0: u32, y1: u32| -> (f32, f32) {
            let mut luma_sum = 0.0f64;
            let mut warm_sum = 0.0f64;
            let mut count = 0u64;
            for y in y0..y1 {
                for x in 120..520 {
                    let i = ((y * w + x) * 4) as usize;
                    let r = pixels[i] as f64;
                    let g = pixels[i + 1] as f64;
                    let b = pixels[i + 2] as f64;
                    let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    if l > bg_luma as f64 - 14.0 {
                        continue;
                    }
                    luma_sum += l;
                    warm_sum += r - b;
                    count += 1;
                }
            }
            if count == 0 {
                (0.0, 0.0)
            } else {
                ((luma_sum / count as f64) as f32, (warm_sum / count as f64) as f32)
            }
        };
        let (thigh_l, thigh_w) = stats(180, 360);
        let (ankle_l, ankle_w) = stats(520, 680);
        eprintln!(
            "Photo 2 replica: bg={bg_luma:.1}, thigh=(luma={thigh_l:.1}, r-b={thigh_w:.1}), ankle=(luma={ankle_l:.1}, r-b={ankle_w:.1})"
        );
        assert!(bg_luma > 215.0, "HighKey backdrop should be bright white (got {bg_luma:.1})");
        assert!(
            bg_luma > thigh_l + 20.0 && bg_luma > ankle_l + 20.0,
            "HighKey backdrop should stay clearly brighter than grey velvet stocking"
        );
        assert!(
            thigh_w > ankle_w + 4.0,
            "Stretched thigh/knee should transmit warmer skin tint than ankle: thigh r-b={thigh_w:.1}, ankle r-b={ankle_w:.1}"
        );
    }

    #[test]
    fn bloom_pyramid_and_pcss_render_cleanly_without_zero_fx_drift() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping bloom pyramid test");
            return;
        };

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.pose.preset = PosePreset::SeatedCrossed;
        recipe.pose.transition_duration = 0.0;
        recipe.style.macro_dof = 0.0;
        recipe.style.bloom_strength = 0.0;
        recipe.style.flyaway_fuzz = 0.0;

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        {
            let mut state = shared.lock().unwrap();
            state.camera.target = Vec3::new(0.0, 0.36, 0.22);
            state.camera.distance = 1.48;
            state.camera.yaw = 0.88;
            state.camera.pitch = 0.08;
            state.snap_pose();
        }

        let zero_fx_a = render_offscreen(&device, &queue, &mut renderer, 256);
        let zero_fx_b = render_offscreen(&device, &queue, &mut renderer, 256);
        assert_frames_match(&zero_fx_a, &zero_fx_b, 0, 0, "zero-FX bloom pyramid determinism");

        recipe.style.bloom_strength = 0.35;
        shared.lock().unwrap().set_recipe(recipe.clone());
        let with_bloom = render_offscreen(&device, &queue, &mut renderer, 256);
        let changed = zero_fx_a
            .iter()
            .zip(&with_bloom)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert!(
            changed > 100,
            "5-level bloom pyramid + finishing should visibly affect frame (changed={changed})"
        );

        // Reallocate targets with bloom active, then switch back without reading stale mips.
        let odd_size = render_offscreen_rect(
            &device, &queue, &mut renderer, 255, 129, wgpu::TextureFormat::Rgba8Unorm,
        );
        assert_eq!(odd_size.len(), 255 * 129 * 4);
        recipe.style.bloom_strength = 0.0;
        shared.lock().unwrap().set_recipe(recipe);
        let zero_fx_after = render_offscreen(&device, &queue, &mut renderer, 256);
        assert_frames_match(&zero_fx_a, &zero_fx_after, 0, 0, "zero FX after bloom and resize");
    }

    #[test]
    fn skin_sss_diffuses_the_same_warm_scene_without_filtering_background() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter available; skipping skin SSS test");
            return;
        };

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.pose.preset = PosePreset::SeatedCrossed;
        recipe.pose.mannequin_finish = MannequinFinish::NaturalSkin;
        recipe.pose.transition_duration = 0.0;
        recipe.style.lighting = LightingPreset::WarmRim;
        recipe.style.macro_dof = 0.0;
        recipe.style.flyaway_fuzz = 0.0;
        recipe.style.bloom_strength = 0.0;

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        {
            let mut state = shared.lock().unwrap();
            state.camera.target = Vec3::new(0.0, 0.36, 0.22);
            state.camera.distance = 1.48;
            state.camera.yaw = 0.88;
            state.camera.pitch = 0.08;
            state.snap_pose();
        }
        let size = 256;
        let diffused = render_offscreen(&device, &queue, &mut renderer, size);

        let disabled = include_str!("shaders/sss.wgsl").replace(
            "let strength = sss.params.w;",
            "let strength = 0.0;",
        );
        renderer.sss_shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("skin_sss_no_diffusion_test"),
            source: wgpu::ShaderSource::Wgsl(disabled.into()),
        }));
        renderer.pipelines = None;
        let control = render_offscreen(&device, &queue, &mut renderer, size);
        let mut changed_inside = 0;
        for (i, (a, b)) in diffused
            .chunks_exact(4)
            .zip(control.chunks_exact(4))
            .enumerate()
        {
            let x = i % size as usize;
            if x < 16 || x >= size as usize - 16 {
                assert_eq!(a, b, "background/floor at pixel {i} should not diffuse");
            } else if a != b {
                changed_inside += 1;
            }
        }
        assert!(changed_inside > 0, "turning off SSS should change the same scene");
    }

    #[test]
    fn wrinkle_shading_and_flyaway_have_independent_render_controls() {
        let Some((device, queue)) = request_test_device() else {
            assert!(
                std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
                "No GPU adapter available for the requested wrinkle & flyaway test"
            );
            eprintln!("No GPU adapter available; skipping wrinkle & flyaway test");
            return;
        };

        let mut recipe = find_preset("velvet_120d_matte").unwrap();
        recipe.silhouette.cut_type = reachin_core::CutType::Pantyhose;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(reachin_core::CutType::Pantyhose);
        recipe.pose.preset = PosePreset::APose;
        recipe.pose.transition_duration = 0.0;
        recipe.pose.knee_bend = 0.0;
        recipe.pose.hip_shift = 0.0;
        recipe.pose.heel_arch = 0.0;
        recipe.pose.animate_walk = false;
        recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
        recipe.style.flyaway_fuzz = 0.0;
        recipe.style.bloom_strength = 0.0;
        recipe.style.macro_dof = 0.0;

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        let mut flat_folds = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        flat_folds.prepare(&device, &queue);
        let source = include_str!("shaders/stocking.wgsl");
        let fold = "let fold_ao = select(pose_wr.w, 1.0, pre_posed);";
        assert_eq!(source.matches(fold).count(), 1);
        flat_folds.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wrinkle_ambient_occlusion_ablation"),
            source: wgpu::ShaderSource::Wgsl(source.replace(fold, "let fold_ao = 1.0;").into()),
        }));
        {
            let mut state = shared.lock().unwrap();
            state.camera.target = Vec3::new(0.0, 0.42, 0.0);
            state.camera.distance = 1.25;
            state.camera.yaw = std::f32::consts::PI - 0.40;
            state.camera.pitch = 0.06;
            state.snap_pose();
        }
        let neutral = render_offscreen(&device, &queue, &mut renderer, 256);
        let neutral_control = render_offscreen(&device, &queue, &mut flat_folds, 256);
        assert_frames_match(&neutral, &neutral_control, 1, 256, "A-pose has no fold AO");

        recipe.pose.preset = PosePreset::Squat;
        {
            let mut state = shared.lock().unwrap();
            state.set_recipe(recipe.clone());
            state.snap_pose();
        }
        let flexed = render_offscreen(&device, &queue, &mut renderer, 256);
        let flexed_control = render_offscreen(&device, &queue, &mut flat_folds, 256);
        let changes = |a: &[u8], b: &[u8]| {
            a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 1).count()
        };
        assert!(
            changes(&flexed, &flexed_control) > 0,
            "fold AO should be visible independently of the pose change"
        );

        recipe.style.flyaway_fuzz = 0.65;
        shared.lock().unwrap().set_recipe(recipe);
        let with_fuzz = render_offscreen(&device, &queue, &mut renderer, 256);
        assert!(
            changes(&flexed, &with_fuzz) > 0,
            "flyaway shells should be visible with pose and lighting held fixed"
        );
    }

    #[test]
    fn external_hdri_loads_rotates_and_falls_back_cleanly() {
        let Some((device, queue)) = request_test_device() else {
            assert!(
                std::env::var_os("REACHIN_REQUIRE_GPU_TESTS").is_none(),
                "No GPU adapter available for the requested external HDRI test"
            );
            eprintln!("No GPU adapter available; skipping external HDRI test");
            return;
        };

        // Build a synthetic Radiance RGBE .hdr with a bright directional softbox on one hemisphere.
        let (w, h) = (32usize, 16usize);
        let mut hdr = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
        for _y in 0..h {
            for x in 0..w {
                let rgb = if x < w / 4 {
                    [200u8, 220, 255, 132] // bright cool studio softbox bank (~12-16 linear)
                } else {
                    [40u8, 30, 25, 124] // dim warm negative-fill room
                };
                hdr.extend_from_slice(&rgb);
            }
        }
        let tmp = std::env::temp_dir().join(format!("reachin_gpu_external_hdri_{}.hdr", std::process::id()));
        std::fs::write(&tmp, &hdr).unwrap();

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        recipe.pose.preset = PosePreset::APose;
        recipe.pose.transition_duration = 0.0;
        recipe.style.lighting = LightingPreset::FashionSoftbox;
        recipe.style.bloom_strength = 0.0;
        recipe.style.macro_dof = 0.0;
        recipe.style.flyaway_fuzz = 0.0;

        let shared = Arc::new(Mutex::new(ViewportState::new(recipe.clone())));
        let mut renderer = StockingRenderer::new(shared.clone());
        renderer.prepare(&device, &queue);
        let builtin = render_offscreen(&device, &queue, &mut renderer, 256);
        assert!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision.is_none());

        let image = crate::ibl::ExternalHdri::load(&tmp).unwrap();
        let selection = shared.lock().unwrap().begin_hdri_selection();
        assert!(shared.lock().unwrap().finish_hdri_selection(selection, Some(image)));
        recipe.style.env_hdri_rotation_deg = 0.0;
        recipe.style.env_hdri_exposure = 1.0;
        shared.lock().unwrap().set_recipe(recipe.clone());
        let hdri_0 = render_offscreen(&device, &queue, &mut renderer, 256);
        let first_revision = renderer.uploaded_ibl_key.as_ref().unwrap().local_revision;
        assert!(first_revision.is_some(), "expected external HDRI to be active");

        recipe.style.env_hdri_rotation_deg = 180.0;
        shared.lock().unwrap().set_recipe(recipe.clone());
        let hdri_180 = render_offscreen(&device, &queue, &mut renderer, 256);
        assert_eq!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision, first_revision);

        let diff_vs_builtin = builtin
            .iter()
            .zip(&hdri_0)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        let diff_rot = hdri_0
            .iter()
            .zip(&hdri_180)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert!(
            diff_vs_builtin > 50,
            "external HDRI should visibly alter reflections/ambient vs built-in IBL (diff={diff_vs_builtin})"
        );
        assert!(
            diff_rot > 20,
            "rotating external HDRI by 180 deg should shift lighting/reflections (diff={diff_rot})"
        );

        // Rewrite and deliberately select the same local file again.
        // No automatic path reopening: only an explicit host selection changes the image.
        let updated = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
        let mut updated = updated;
        for _ in 0..w * h {
            updated.extend_from_slice(&[64, 96, 128, 127]);
        }
        std::fs::write(&tmp, &updated).unwrap();
        let cached = render_offscreen(&device, &queue, &mut renderer, 256);
        assert_frames_match(&hdri_180, &cached, 1, 4, "rendering never reopens a selected file");
        let selection = shared.lock().unwrap().begin_hdri_selection();
        let image = crate::ibl::ExternalHdri::load(&tmp).unwrap();
        assert!(shared.lock().unwrap().finish_hdri_selection(selection, Some(image)));
        let reloaded = render_offscreen(&device, &queue, &mut renderer, 256);
        assert_ne!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision, first_revision);
        assert_ne!(reloaded, hdri_180, "same-file reselection refreshes the preview");

        // The chooser can report a selection failure and restore built-in light.
        let _ = std::fs::remove_file(&tmp);
        let selection = shared.lock().unwrap().begin_hdri_selection();
        assert!(crate::ibl::ExternalHdri::load(&tmp).is_err());
        assert!(shared.lock().unwrap().finish_hdri_selection(selection, None));
        let fallback = render_offscreen(&device, &queue, &mut renderer, 256);
        assert!(renderer.uploaded_ibl_key.as_ref().unwrap().local_revision.is_none());
        assert_frames_match(&builtin, &fallback, 1, 4, "failed HDRI falls back to built-in IBL");
    }
}
