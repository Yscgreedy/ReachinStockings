use reachin_body::SkinPalette;
use reachin_core::Recipe;
use reachin_geometry::{StockingAssetSet, studio_props::build_studio_props};

use super::{HDR_LINEAR_FLAG, MeshBuffers, StockingRenderer, Uniforms};

pub(super) const MAX_CONTACTS: usize = 16;

#[derive(PartialEq)]
struct SceneKey {
    recipe_revision: u64,
    body_revision: u64,
    matrices: [[[f32; 4]; 4]; 16],
}

struct PropBatch {
    mesh: MeshBuffers,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    color: [f32; 3],
    roughness: f32,
    metalness: f32,
}

/// Separate preview-only GPU buffers; never edit body/garment meshes, export, or solver input.
#[derive(Default)]
pub(super) struct StudioPropsRenderer {
    key: Option<SceneKey>,
    batches: Vec<PropBatch>,
    error: Option<String>,
    #[cfg(test)]
    pub skip_cast_shadows: bool,
    pub floor: [f32; 4],
    pub contacts: [[[f32; 4]; 2]; MAX_CONTACTS],
}

impl StudioPropsRenderer {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        recipe: &Recipe,
        assets: Option<&StockingAssetSet>,
        palette: &SkinPalette,
        recipe_revision: u64,
        body_revision: u64,
        is_beauty: bool,
        moving: bool,
        layout: Option<&wgpu::BindGroupLayout>,
        skin_uniform: Option<&wgpu::Buffer>,
        knit_view: Option<&wgpu::TextureView>,
        knit_sampler: Option<&wgpu::Sampler>,
    ) -> Option<String> {
        if !recipe.style.studio_props.is_enabled() || !is_beauty {
            self.clear();
            return None;
        }

        if moving {
            self.clear();
            return Some("道具预览仅在固定姿态下支持；请等待姿态切换完成并关闭动作仿真。".into());
        }

        let (Some(assets), Some(layout), Some(skin_uniform), Some(knit_view), Some(knit_sampler)) =
            (assets, layout, skin_uniform, knit_view, knit_sampler)
        else {
            self.clear();
            return Some("等待实际人台加载完成后再生成道具。".into());
        };

        let key = SceneKey {
            recipe_revision,
            body_revision,
            matrices: palette.matrices,
        };
        if self.key.as_ref() == Some(&key) {
            return self.error.clone();
        }

        self.clear();
        self.key = Some(key);
        let scene = match build_studio_props(recipe, assets, palette) {
            Ok(scene) => scene,
            Err(error) => {
                self.error = Some(error);
                return self.error.clone();
            }
        };

        if scene.parts.is_empty()
            || !scene.floor_y.is_finite()
            || scene.ground_contacts.len() > MAX_CONTACTS
            || scene.ground_contacts.iter().any(|anchor| {
                !anchor.center.iter().all(|v| v.is_finite())
                    || !anchor.radius.iter().all(|r| r.is_finite() && *r > 0.0)
                    || !anchor.weight.is_finite()
                    || !(0.0..=1.0).contains(&anchor.weight)
            })
        {
            self.error = Some("道具接触数据无效或没有可绘制的模型。".into());
            return self.error.clone();
        }

        for part in scene.parts {
            if part.mesh.indices.is_empty() {
                self.clear();
                return Some("道具网格为空。".into());
            }

            let [r, g, b] = part.color;
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("reachin_studio_prop_uniform"),
                size: std::mem::size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("reachin_studio_prop_bg"),
                layout,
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
                        resource: wgpu::BindingResource::TextureView(knit_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(knit_sampler),
                    },
                ],
            });
            let mesh = StockingRenderer::upload_mesh(
                device,
                &part.mesh.vertices,
                &part.mesh.indices,
                false,
                None,
            );
            self.batches.push(PropBatch {
                mesh,
                uniform,
                bind_group,
                color: [r, g, b],
                roughness: part.roughness,
                metalness: part.metalness,
            });
        }
        self.floor = [
            scene.floor_y,
            1.0,
            u32::from(scene.replaces_bare_feet) as f32,
            u32::from(scene.has_podium) as f32,
        ];
        for (dst, anchor) in self.contacts.iter_mut().zip(scene.ground_contacts) {
            *dst = [
                [
                    anchor.center[0],
                    anchor.center[1],
                    anchor.radius[0],
                    anchor.radius[1],
                ],
                [anchor.weight, 0.0, 0.0, 0.0],
            ];
        }
        None
    }

    pub fn refresh_uniforms(&self, queue: &wgpu::Queue, mut u: Uniforms) {
        let style = u.flags[1];
        let lighting = u.extra_flags[1];
        // Already evaluated by the CPU: do not skin a rigid prop a second time.
        u.flags = [0, style, 0, 256 | HDR_LINEAR_FLAG];
        u.extra_flags = [0, lighting, 0, 0];
        u.pbr_coat = [0.0, 0.25, 0.0, 1.5];
        u.pbr_fuzz = [0.0; 4];
        // Opaque, no patterned cutouts, no selected overlay.
        u.pbr_ext = [0.5, 1.0, 0.0, 0.0];
        for batch in &self.batches {
            let [r, g, b] = batch.color;
            u.base_color = [r, g, b, batch.metalness];
            u.pbr_spec = [batch.roughness, batch.roughness, 0.0, 1.5];
            queue.write_buffer(&batch.uniform, 0, bytemuck::bytes_of(&u));
        }
    }

    pub fn draw_shadow(&self, pass: &mut wgpu::RenderPass<'_>) {
        #[cfg(test)]
        if self.skip_cast_shadows {
            return;
        }
        self.draw(pass);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        for batch in &self.batches {
            pass.set_bind_group(0, &batch.bind_group, &[]);
            pass.set_vertex_buffer(0, batch.mesh.vertex.slice(..));
            pass.set_index_buffer(batch.mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..batch.mesh.index_count, 0, 0..1);
        }
    }
}
