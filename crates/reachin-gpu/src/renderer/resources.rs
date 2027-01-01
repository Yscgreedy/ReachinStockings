use glam::Mat4;
use reachin_body::BodySource;
use reachin_geometry::{AccessoryPartMesh, GarmentVertex, generate_stocking_assets_for_body};
use wgpu::util::DeviceExt;

use super::{
    AccessoryDrawBatch, BLOOM_MIPS, BloomUniforms, GpuVertex, HDR_FORMAT, KinematicArea,
    MeshBuffers, StockingRenderer, Uniforms,
};

impl StockingRenderer {
    pub(super) fn ensure_depth(&mut self, device: &wgpu::Device, width: u32, height: u32) {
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

    pub(super) fn upload_mesh(
        device: &wgpu::Device,
        verts: &[GarmentVertex],
        indices: &[u32],
        garment: bool,
        contact: Option<&reachin_geometry::contact::Contact>,
    ) -> MeshBuffers {
        Self::upload_shell(None, device, verts, indices, garment, contact)
    }

    pub(super) fn upload_shell(
        knit: Option<&super::knit::KnitStream>,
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
        let expanded = knit.map(|stream| stream.expand(&gpu_verts));
        let draw_vertices = expanded.as_deref().unwrap_or(&gpu_verts);
        let indices = knit.map_or(indices, |s| s.indices.as_slice());
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("reachin_vb"),
            contents: bytemuck::cast_slice(draw_vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST
                | if cfg!(test) { wgpu::BufferUsages::COPY_SRC } else { wgpu::BufferUsages::empty() },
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

    pub(super) fn discard_draw_meshes(&mut self) {
        self.body_mesh = None;
        self.stocking_mesh = None;
        self.accessory_batches.clear();
        self.streams = None;
        self.shell_bindings = None;
        self.dynamic_assets = None;
        self.dynamic_solver = None;
        self.dynamic_mesh_scratch = None;
        self.dynamic_last_wall_sec = None;
        self.fade = None;
        self.composite = None;
        self.draw_level = super::ShellLevel::Base;
        self.uploaded_mesh_key = None;
    }

    pub(super) fn upload_accessory_batches(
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
            groups: Default::default(),
            pbr_controls: [1.0, 0.0, 0.0, 0.0],
            highlight: [0.0, 1.0, 1.0, 0.0],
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
            if let Some(qa) = &mut self.resource_qa {
                qa.accessory_batch_creates = qa.accessory_batch_creates.saturating_add(1);
            }
        }
        if let Some(qa) = &mut self.resource_qa {
            qa.accessory_rebuilds = qa.accessory_rebuilds.saturating_add(1);
        }
    }

    pub(super) fn build_assets(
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
        self.streams = None;
        use reachin_geometry::render_binding::shell::ShellBindings;
        self.shell_bindings = None;
        let assets = if self.use_knit(recipe) {
            use reachin_geometry::material_field::garment;
            let build = if self.stabilize_knit { garment::generate_preview } else { garment::generate };
            let chart = build(
                recipe, body.as_ref(), reachin_core::product::AssetRef {
                    id: "viewport".into(), revision: 3,
                },
            )?;
            use super::ShellLevel::{Base, Medium, Coarse};
            self.streams = Some([Base, Medium, Coarse].map(|level| {
                super::knit::KnitStream::new(&chart, level).stabilized(self.stabilize_knit)
            }));
            if crate::dynamic_config(recipe).is_some() {
                self.shell_bindings = Some(ShellBindings::from_garment(&chart));
            }
            chart.into_assets()
        } else if crate::dynamic_config(recipe).is_some() {
            let (assets, bindings) = ShellBindings::generate(recipe, body.as_ref());
            self.shell_bindings = Some(bindings);
            assets
        } else {
            generate_stocking_assets_for_body(recipe, body.as_ref())
        };
        if assets.lod0.indices.is_empty() {
            return Err("No garment triangles at this cut range on the selected body".to_owned());
        }
        Ok(assets)
    }

}
