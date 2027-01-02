use super::{GpuVertex, HDR_FORMAT, Pipelines, StockingRenderer};

impl StockingRenderer {
    pub(super) fn ensure_pipelines(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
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
                    offset: std::mem::offset_of!(GpuVertex, knit) as u64,
                    shader_location: 11,
                    format: wgpu::VertexFormat::Float32x4,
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
}
