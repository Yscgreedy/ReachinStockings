use glam::Mat4;
use wgpu::util::DeviceExt;

use super::{
    BLOOM_MIPS, HDR_FORMAT, IblCacheKey, PostUniforms, RenderExt, SHADOW_MAP_SIZE, SkinUniforms,
    SssUniforms, StockingRenderer, Uniforms,
};

impl StockingRenderer {
    pub(super) fn upload_knit_atlas(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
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
            source: wgpu::ShaderSource::Wgsl(crate::shaders::STOCKING_WGSL.into()),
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
            groups: Default::default(),
            pbr_controls: [1.0, 0.0, 0.0, 0.0],
            highlight: [0.0, 1.0, 1.0, 0.0],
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
            knit_bands: [[0.; 4]; 6],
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
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/post.wgsl").into()),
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
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/bloom.wgsl").into()),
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
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/sss.wgsl").into()),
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
        if let Some(qa) = &mut self.resource_qa {
            qa.ibl_key = None;
        }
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
        if let Some(qa) = &mut self.resource_qa {
            qa.prepare_returns = qa.prepare_returns.saturating_add(1);
        }
    }

    pub(super) fn upload_ibl(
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
            if let Some(qa) = &mut self.resource_qa {
                qa.ibl_write_returned(bytes.len());
            }
        }
        if let Some(qa) = &mut self.resource_qa {
            qa.ibl_batch_returned(super::IblQaKey {
                lighting: key.lighting,
                local_revision: key.local_revision,
                rotation_bits: key.rotation_bits,
                exposure_bits: key.exposure_bits,
            });
        }
        self.uploaded_ibl_key = Some(key);
    }
}
