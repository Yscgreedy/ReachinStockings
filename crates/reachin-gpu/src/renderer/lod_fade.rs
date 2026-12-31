//! Blend two complete, co-temporal linear scenes before bloom and tonemapping.
use super::{HDR_FORMAT, MeshBuffers, ShellLevel};

pub(super) struct Fade {
    pub mesh: MeshBuffers,
    pub level: ShellLevel,
    pub start: f32,
    pub old_weight: f32,
}

const DURATION: f32 = 0.16;

impl Fade {
    pub fn reverse(&mut self, now: f32, mesh: &mut MeshBuffers, level: &mut ShellLevel) {
        std::mem::swap(&mut self.mesh, mesh);
        std::mem::swap(&mut self.level, level);
        self.start = now - (DURATION - (now - self.start));
        self.old_weight = 1. - self.old_weight;
    }

    pub fn advance(&mut self, now: f32) -> bool {
        let t = (now - self.start) / DURATION;
        self.old_weight = 1. - t * t * (3. - 2. * t);
        (0.0..1.0).contains(&t)
    }
}

pub(super) struct Composite {
    texture: wgpu::Texture,
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}

impl Composite {
    pub fn ensure(slot: &mut Option<Self>, device: &wgpu::Device, width: u32, height: u32) {
        let size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        if slot.as_ref().is_some_and(|c| c.texture.size() == size) {
            return;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lod_old_hdr"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lod_crossfade"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var old_scene: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
    return vec4f(p[i], 0., 1.);
}
@fragment fn fs(@builtin(position) p:vec4f) -> @location(0) vec4f {
    return textureLoad(old_scene, vec2i(p.xy), 0);
}
"#
                .into(),
            ),
        });
        let mix = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            dst_factor: wgpu::BlendFactor::OneMinusConstant,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lod_crossfade"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: mix,
                        alpha: mix,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lod_crossfade"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&Default::default()),
                ),
            }],
        });
        *slot = Some(Self {
            texture,
            pipeline,
            group,
        });
    }

    pub fn capture(&self, encoder: &mut wgpu::CommandEncoder, scene: &wgpu::Texture) {
        encoder.copy_texture_to_texture(
            scene.as_image_copy(),
            self.texture.as_image_copy(),
            self.texture.size(),
        );
    }

    pub fn mix(&self, encoder: &mut wgpu::CommandEncoder, dst: &wgpu::TextureView, weight: f32) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lod_mix"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        let v = f64::from(weight);
        pass.set_blend_constant(wgpu::Color {
            r: v,
            g: v,
            b: v,
            a: v,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
