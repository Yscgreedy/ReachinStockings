use reachin_body::{
    BodySource, SharedBodyProfile, Skeleton,
    pose::{LocalPose, blend_local_poses, sample_local_pose, solve_local_pose},
};
use reachin_core::{GarmentCutTemplate, OpenPbrSurface};

use crate::{MeshStats, SharedViewportState};

mod dynamic_shell;
mod kinematic_area;
mod knit;
mod lod_fade;
pub use knit::{KnitCoverage, Level as ShellLevel};
mod optical_diagnostic;
mod passes;
mod pipelines;
mod prepare;
mod resources;
mod resource_qa;
pub use resource_qa::{IblQaKey, ResourceQa};
mod types;

use kinematic_area::KinematicArea;
pub use optical_diagnostic::{
    LinearBackplateCapture, OpticalDiagnosticPair, capture_linear_backplate,
    capture_optical_diagnostic_pair,
};
use types::{
    AccessoryDrawBatch, BLOOM_MIPS, BUNDLE_ACTIVE, BloomUniforms, GpuVertex, HAS_WELT_FLAG,
    HDR_FORMAT, HDR_LINEAR_FLAG, IblCacheKey, MeshBuffers, MeshKey, Pipelines, PostUniforms,
    RenderExt, SHADOW_MAP_SIZE, SSS_SKIN_MASK_FLAG, SkinUniforms, SssUniforms, Uniforms,
    light_view_proj,
};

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
    diagnostic_backplate: Option<f64>,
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
    knit_enabled: bool,
    stabilize_knit: bool,
    streams: Option<[knit::KnitStream; 3]>,
    requested_level: Option<ShellLevel>,
    draw_level: ShellLevel,
    fade: Option<lod_fade::Fade>,
    composite: Option<lod_fade::Composite>,
    uploaded_mesh_key: Option<MeshKey>,
    bundle_enabled: bool,
    bundle_attempted: bool,
    bundle_status: BundleStatus,
    drawn_recipe_revision: Option<u64>,
    resource_qa: Option<ResourceQa>,
    filter_enabled: bool,
    deviations: [f32; 2],
    groups: Option<crate::bundle::Preview>,
    yarn_spec:Option<reachin_core::industrial::IndustrialSpec>,
    winding:reachin_core::covered::Table,
    loads: [[f32;4];65],
    uploaded_recipe_rev: u64,
    last_local_pose: Option<LocalPose>,
    transition_from_local: Option<LocalPose>,
    active_transition_id: u64,
    shell_bindings: Option<reachin_geometry::render_binding::shell::ShellBindings>,
    dynamic_assets: Option<reachin_geometry::StockingAssetSet>,
    dynamic_solver: Option<reachin_geometry::dynamics::LocalDynamicSolver>,
    dynamic_mesh_scratch: Option<reachin_geometry::GeneratedMesh>,
    dynamic_reset_rev: u64,
    dynamic_config: Option<reachin_core::dynamics::DynamicConfig>,
    dynamic_last_wall_sec: Option<f32>,
}

/// Last frame's material path. Individual fragments still require valid chart metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BundleStatus {
    #[default]
    Off,
    RequiresShadedPbr,
    MissingChart,
    UnsupportedYarn,
    Ready,
    FilterUnavailable,
    Filtered,
}

impl StockingRenderer {
    pub fn bundle_status(&self) -> BundleStatus {
        self.bundle_status
    }

    /// Material status and recipe revision used by the last encoded frame.
    /// No receipt is published when a draw was not encoded.
    pub fn drawn_bundle_status(&self) -> Option<(u64, BundleStatus)> {
        self.drawn_recipe_revision
            .map(|revision| (revision, self.bundle_status))
    }

    /// Enable optional CPU-side receipts before the renderer's first prepare.
    /// Repeated calls preserve existing totals. Ordinary renderers keep None.
    pub fn enable_resource_qa(&mut self) {
        self.resource_qa.get_or_insert_with(ResourceQa::default);
    }

    /// Observe only renderer-local work and current draw resources. No GPU query.
    pub fn resource_qa_snapshot(&self) -> Option<ResourceQa> {
        let mut qa = self.resource_qa?;
        qa.body_tris = self.body_mesh.as_ref().map_or(0, |m| u64::from(m.index_count / 3));
        qa.stocking_tris = self.stocking_mesh.as_ref().map_or(0, |m| u64::from(m.index_count / 3));
        qa.accessory_batches = self.accessory_batches.len() as u64;
        qa.accessory_tris = self.accessory_batches.iter()
            .map(|b| u64::from(b.mesh.index_count / 3)).sum();
        Some(qa)
    }

    /// Opt into the synthetic #145 footprint model within #146.
    pub fn set_bundle_filter(&mut self, enabled: bool) {
        self.filter_enabled = enabled;
    }

    /// Switching paths keeps the current industrial table warm for A/B comparisons.
    pub fn set_bundle_scattering(&mut self, enabled: bool) {
        self.bundle_enabled = enabled;
    }

    fn select_bundle(&mut self, recipe: &reachin_core::Recipe, has_chart: bool) -> BundleStatus {
        use reachin_core::{DebugViewMode, StyleProfile, WeaveType};
        if !self.bundle_enabled {
            return BundleStatus::Off;
        }
        if recipe.style.profile != StyleProfile::PhotorealPbr
            || recipe.style.debug_view != DebugViewMode::Shaded
        {
            return BundleStatus::RequiresShadedPbr;
        }
        if !has_chart {
            return BundleStatus::MissingChart;
        }
        // A failed build is cached too. A successful all-zero table is valid.
        if !self.bundle_attempted {
            self.groups = crate::bundle::preview(&recipe.industrial);
            self.deviations = if self.groups.is_some() {
                crate::bundle::footprint::deviations(&recipe.industrial).unwrap_or_default()
            } else {
                [0.; 2]
            };
            self.bundle_attempted = true;
        }
        if self.groups.is_none() {
            BundleStatus::UnsupportedYarn
        } else if !self.filter_enabled {
            BundleStatus::Ready
        } else if matches!(
            recipe.textile.weave_type,
            WeaveType::PlainSheerNylon | WeaveType::MicroRib
        ) && self.deviations.iter().any(|&x| x > 0.)
        {
            BundleStatus::Filtered
        } else {
            BundleStatus::FilterUnavailable
        }
    }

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
            diagnostic_backplate: None,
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
            knit_enabled: false,
            stabilize_knit: true,
            streams: None,
            requested_level: Some(ShellLevel::Base),
            draw_level: ShellLevel::Base,
            fade: None,
            composite: None,
            uploaded_mesh_key: None,
            bundle_enabled: false,
            bundle_attempted: false,
            bundle_status: BundleStatus::Off,
            drawn_recipe_revision: None,
            resource_qa: None,
            filter_enabled: false,
            deviations: [0.; 2],
            groups: Default::default(),
            yarn_spec:None,
            winding:Default::default(),
            loads: [[0.;4];65],
            uploaded_recipe_rev: 0,
            last_local_pose: None,
            transition_from_local: None,
            active_transition_id: 0,
            shell_bindings: None,
            dynamic_assets: None,
            dynamic_solver: None,
            dynamic_mesh_scratch: None,
            dynamic_reset_rev: 0,
            dynamic_config: None,
            dynamic_last_wall_sec: None,
        }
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
        self.drawn_recipe_revision = None;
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

        if let Some(qa) = &mut self.resource_qa {
            qa.input_recipe_revision = Some(rev);
        }
        let mesh_key = MeshKey {
            body_source: BodySource::from_recipe(&recipe),
            body_revision,
            dynamic: crate::dynamic_config(&recipe).is_some(),
            knit: crate::knit_mesh_key(&recipe, self.knit_enabled, self.stabilize_knit),
            silhouette: recipe.silhouette.clone(),
            contact: crate::contact_mesh_key(&recipe),
            accessories_geo: recipe.accessories_geometry_key(),
        };
        let mesh_changed = self.uploaded_mesh_key.as_ref() != Some(&mesh_key);
        let retry_failed = self.body_mesh.is_none() && rev != self.uploaded_recipe_rev;

        // A rapid cut A→B→A can leave the old key cached while the UI is
        // awaiting a result; pending must get a matching completion too.
        // Opt-in local knee/ankle VBD dynamic solver (#24).
        let active_dyn_cfg = crate::dynamic_config(&recipe);
        let leaving_solver = active_dyn_cfg.is_none() && self.dynamic_solver.is_some();
        let fade_time = (format != HDR_FORMAT && recipe.style.debug_view == reachin_core::DebugViewMode::Shaded)
            .then_some(time_sec);
        let previous_level = self.draw_level;
        let rebuilding = mesh_changed || retry_failed || mesh_pending;
        if rebuilding {
            if let Some(qa) = &mut self.resource_qa {
                qa.mesh_attempts = qa.mesh_attempts.saturating_add(1);
            }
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
                    // Count paired uploads only after the selected shell buffer exists.
                    self.select_shell(device, camera.distance, active_dyn_cfg.is_some(), true, fade_time);
                    (stats, None)
                }
                Err(err) => {
                    self.discard_draw_meshes();
                    self.cached_body_profile = None;
                    (MeshStats::default(), Some(err))
                }
            };
            let built = body_mesh_error.is_none();
            let accepted = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.publish_mesh_result(
                    mesh_key.body_revision,
                    &mesh_key.body_source,
                    &mesh_key.silhouette,
                    &mesh_key.accessories_geo,
                    &mesh_key.contact,
                    mesh_key.dynamic,
                    &mesh_key.knit,
                    stats,
                    body_mesh_error,
                )
            };
            if let Some(qa) = &mut self.resource_qa {
                qa.mesh_result(built, accepted);
            }
            if !accepted {
                // A newer recipe arrived during the mesh build. Discard the
                // draw meshes; the profile remains guarded by source + revision.
                self.discard_draw_meshes();
            }
            self.uploaded_mesh_key = Some(mesh_key);
        }
        self.uploaded_recipe_rev = rev;

        if !rebuilding {
            self.select_shell(device, camera.distance, active_dyn_cfg.is_some(), leaving_solver, fade_time);
        }
        if leaving_solver && self.stocking_mesh.is_some()
            && let Some(qa) = &mut self.resource_qa
        {
            qa.dynamic_restore_uploads = qa.dynamic_restore_uploads.saturating_add(1);
        }
        let stream = self.streams.as_ref().map(|s| &s[self.draw_level as usize]);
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
                // A paused switch creates a new buffer too. Both sides of a
                // fade consume the same pose, metrics and physical gap samples.
                if (advanced || need_init || previous_level != self.draw_level)
                    && let (Some(assets), Some(mesh), Some(bindings)) =
                        (&self.dynamic_assets, &self.stocking_mesh, &self.shell_bindings)
                {
                    scratch.vertices.copy_from_slice(&assets.lod0.vertices);
                    let gaps = solver.write_posed_mesh(scratch);
                    let physical = dynamic_shell::vertices(scratch, &gaps);
                    let upload = |level, target: &MeshBuffers| {
                        let stream = self.streams.as_ref().map(|s| &s[level as usize]);
                        dynamic_shell::upload(queue, target, stream, &physical, bindings,
                            knit::shell(assets, level), level);
                    };
                    upload(self.draw_level, mesh);
                    if let Some(fade) = &self.fade {
                        upload(fade.level, &fade.mesh);
                    }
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
            && area.update(knit::shell(assets, self.draw_level), &palette)
        {
            knit::write_vertices(stream, queue, &mesh.vertex, area.vertices());
        }
        if !dynamic_pre_posed
            && let Some(fade) = &mut self.fade
            && fabric_reference.is_some()
            && recipe.textile.weave_type == reachin_core::WeaveType::PlainSheerNylon
            && let Some(assets) = &self.dynamic_assets
            && let Some(area) = &mut fade.mesh.kinematic_area
            && area.update(knit::shell(assets, fade.level), &palette)
        {
            let previous = self.streams.as_ref().map(|s| &s[fade.level as usize]);
            knit::write_vertices(previous, queue, &fade.mesh.vertex, area.vertices());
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
            knit_bands: stream.map_or([[0.; 4]; 6], |s| s.bands),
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

        let (pbr, auto_roughness) = OpenPbrSurface::from_recipe_with_auto_roughness(&recipe);

        let tex = &recipe.textile;
        let [tr, tg, tb] = tex.top_color.unwrap_or(pbr.base_color);
        let [pr, pg, pb] = tex.motif_dye();
        let [s_start, s_end] = recipe.silhouette.coverage_bounds();
        let fabric = fabric_reference.map_or([0.; 4], |r| {
            [r.metres[0], r.metres[1], r.frequency[0], r.frequency[1]]
        });
        if self.yarn_spec.as_ref() != Some(&recipe.industrial) {
            self.bundle_attempted = false;
            self.groups = None;
            self.deviations = [0.; 2];
            self.winding = reachin_core::covered::Table::from_spec(&recipe.industrial);
            self.loads = recipe
                .industrial
                .effective_tension_profile()
                .and_then(|t| t.table())
                .map_or([[0.; 4]; 65], |t| t.0);
            self.yarn_spec = Some(recipe.industrial.clone());
        }
        self.bundle_status = self.select_bundle(&recipe, fabric_reference.is_some());
        let bundle_active = matches!(
            self.bundle_status,
            BundleStatus::Ready | BundleStatus::Filtered | BundleStatus::FilterUnavailable
        );
        let groups = if bundle_active {
            self.groups.unwrap_or_default()
        } else {
            Default::default()
        };
        let [inner_sd, outer_sd] = if self.bundle_status == BundleStatus::Filtered {
            self.deviations
        } else {
            [0.; 2]
        };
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
            groups,
            pbr_controls: [pbr.specular_weight, inner_sd, outer_sd, auto_roughness],
            highlight: [
                recipe.textile.axis_rotation_radians(),
                recipe.textile.micro_normal_gain(),
                recipe.textile.roughness_variation(),
                u8::from(recipe.textile.anisotropy_override.is_some()) as f32,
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
                1u32 | if is_stocking && bundle_active { BUNDLE_ACTIVE } else { 0 },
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
            && self.diagnostic_backplate.is_none()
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
                    groups: Default::default(),
                    pbr_controls: [acc_pbr.specular_weight, 0.0, 0.0, 0.0],
                    highlight: [0.0, 1.0, 1.0, 0.0],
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

        if self.fade.is_some() {
            if self.stocking_mesh.is_some() && self.body_mesh.is_some() {
                lod_fade::Composite::ensure(&mut self.composite, device, width, height);
                self.encode_render_passes(
                    target, width, height, encoder, &recipe, is_hdr_probe, is_hdr_beauty,
                    use_skin_sss, rev, true,
                );
            } else {
                self.fade = None;
                self.composite = None;
            }
        }
        self.encode_render_passes(
            target,
            width,
            height,
            encoder,
            &recipe,
            is_hdr_probe,
            is_hdr_beauty,
            use_skin_sss,
            rev,
            false,
        );
    }
}

#[cfg(test)]
mod filament_tests;
#[cfg(test)]
mod bundle_tests;
#[cfg(test)]
mod strain_tests;
#[cfg(test)]
mod static_chart_tests;
#[cfg(test)]
mod transmission_tests;

#[cfg(test)]
mod tests;
