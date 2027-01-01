use super::{BLOOM_MIPS, StockingRenderer};

impl StockingRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_render_passes(
        &mut self,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
        encoder: &mut wgpu::CommandEncoder,
        recipe: &reachin_core::Recipe,
        is_hdr_probe: bool,
        is_hdr_beauty: bool,
        use_skin_sss: bool,
        rev: u64,
        capture_previous: bool,
    ) {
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

        let stocking_mesh = if capture_previous {
            self.fade.as_ref().map(|f| &f.mesh)
        } else {
            self.stocking_mesh.as_ref()
        };
        let clear_color = wgpu::Color {
            r: 0.04,
            g: 0.045,
            b: 0.055,
            a: 1.0,
        };

        // Pass 1: Only the body and accessories cast shadows. Reuse this
        // frame's map on the second draw of an automatic shell transition.
        if capture_previous || self.fade.is_none() {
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

        if let Some(level) = self.diagnostic_backplate {
            // Replace opaque color only. The depth and shadow maps remain the production draws.
            let _backplate = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("reachin_linear_diagnostic_backplate"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: level,
                            g: level,
                            b: level,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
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
            && let Some(stocking) = stocking_mesh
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
                if let Some(stocking) = stocking_mesh {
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

            if let (Some(fade), Some(composite)) = (&self.fade, &self.composite) {
                if capture_previous {
                    composite.capture(encoder, scene_hdr_tex);
                    return;
                }
                composite.mix(encoder, scene_hdr_view, fade.old_weight);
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

            if let Some(stocking) = stocking_mesh {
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
        self.drawn_recipe_revision = Some(rev);
    }
}
