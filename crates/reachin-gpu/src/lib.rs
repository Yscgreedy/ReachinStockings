//! Zero-NSH-dependency `wgpu 30` rendering core for ReachinStockings.
//! Can be mounted inside NSH (`nsh-gpu`), Tauri, egui/winit, or headless tests.

pub mod camera;
pub mod bundle;
pub mod ibl;
pub mod renderer;
pub mod shaders;

use std::sync::{Arc, Mutex};

use reachin_body::BodySource;
use reachin_core::{
    AccessoryGeometryKey, PoseParams, Recipe, StockingSilhouette,
    render_budget::RenderTriangleBudget,
};

pub(crate) type ContactMeshKey = Option<(reachin_core::tension::Profile, [f32; 2])>;
pub(crate) type KnitMeshKey = Option<(reachin_core::industrial::IndustrialSpec, bool)>;

pub(crate) fn knit_mesh_key(
    recipe: &Recipe,
    knit_enabled: bool,
    stabilize_knit: bool,
) -> KnitMeshKey {
    (knit_enabled
        && matches!(
            recipe.textile.weave_type,
            reachin_core::WeaveType::PlainSheerNylon | reachin_core::WeaveType::MicroRib
        ))
    .then(|| (recipe.industrial.clone(), stabilize_knit))
}

pub(crate) fn contact_mesh_key(recipe: &Recipe) -> ContactMeshKey {
    reachin_core::strain::Reference::from_recipe(recipe).and_then(|r| {
        let p = recipe.industrial.tension.as_ref()?;
        p.contact.then(|| (p.clone(), r.metres))
    })
}

pub(crate) fn dynamic_config(recipe: &Recipe) -> Option<reachin_core::dynamics::DynamicConfig> {
    let cfg = recipe.industrial.dynamics?;
    cfg.enabled.then_some(cfg)
}

fn dynamic_inputs(
    recipe: &Recipe,
) -> Option<(
    reachin_core::dynamics::DynamicConfig,
    Option<reachin_core::tension::Profile>,
    Option<[f32; 2]>,
)> {
    Some((
        dynamic_config(recipe)?,
        recipe.industrial.tension.clone(),
        reachin_core::strain::Reference::from_recipe(recipe).map(|r| r.metres),
    ))
}

pub use camera::OrbitCamera;
pub use renderer::StockingRenderer;
pub use shaders::STOCKING_WGSL;

/// Live mesh budget stats reported back to the UI HUD.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeshStats {
    pub lod0_tris: usize,
    pub lod0_quads: usize,
    pub lod1_tris: usize,
    pub lod2_tris: usize,
    pub accessory_tris: usize,
}

fn pose_angles_differ(a: &PoseParams, b: &PoseParams) -> bool {
    a.preset != b.preset
        || (a.knee_bend - b.knee_bend).abs() > 1e-5
        || (a.hip_shift - b.hip_shift).abs() > 1e-5
        || (a.heel_arch - b.heel_arch).abs() > 1e-5
}

/// State machine for smooth pose-to-pose transitions.
/// Using an explicit `Pending` latch prevents idle time gaps from jumping straight to `1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoseTransition {
    Idle,
    Pending,
    Running { start_sec: f32 },
}

/// Shared state bridged between the UI thread and the dedicated `wgpu` render thread.
pub struct ViewportState {
    pub recipe: Recipe,
    pub camera: OrbitCamera,
    pub recipe_revision: u64,
    pub body_revision: u64,
    pub camera_revision: u64,
    pub anim_time_sec: f32,
    pub prev_pose: PoseParams,
    pub transition: PoseTransition,
    pub transition_id: u64,
    pub stats: MeshStats,
    /// Currently selected accessory ID for subtle viewport highlight rim.
    pub selected_accessory_id: Option<String>,
    /// The current body source and garment cut have not completed a matching mesh build.
    pub body_mesh_pending: bool,
    pub body_mesh_error: Option<String>,
    pub(crate) local_hdri: Option<Arc<ibl::ExternalHdri>>,
    pub(crate) hdri_revision: u64,
    hdri_selection: u64,
    /// Opt-in local knee/ankle dynamic playback state (#24).
    pub dynamic_playing: bool,
    pub dynamic_paused: bool,
    pub dynamic_time_sec: f32,
    pub dynamic_reset_rev: u64,
    pub dynamic_status: String,
}

impl ViewportState {
    pub fn new(recipe: Recipe) -> Self {
        let prev_pose = recipe.pose.clone();
        Self {
            recipe,
            camera: OrbitCamera::default(),
            recipe_revision: 1,
            body_revision: 0,
            camera_revision: 1,
            anim_time_sec: 0.0,
            prev_pose,
            transition: PoseTransition::Idle,
            transition_id: 0,
            stats: MeshStats::default(),
            selected_accessory_id: None,
            body_mesh_pending: true,
            body_mesh_error: None,
            local_hdri: None,
            hdri_revision: 0,
            hdri_selection: 0,
            dynamic_playing: false,
            dynamic_paused: false,
            dynamic_time_sec: 0.0,
            dynamic_reset_rev: 0,
            dynamic_status: String::new(),
        }
    }

    /// Begin a new explicit local environment selection. Invalidate any prior
    /// chooser request and show the built-in preview while the file is read.
    pub fn begin_hdri_selection(&mut self) -> u64 {
        self.hdri_selection = self.hdri_selection.wrapping_add(1);
        self.local_hdri = None;
        self.hdri_revision = self.hdri_revision.wrapping_add(1);
        self.hdri_selection
    }

    /// Complete only the still-current selection. None is an explicit fallback.
    pub fn finish_hdri_selection(
        &mut self,
        selection: u64,
        image: Option<ibl::ExternalHdri>,
    ) -> bool {
        if selection != self.hdri_selection {
            return false;
        }
        self.hdri_selection = self.hdri_selection.wrapping_add(1);
        self.local_hdri = image.map(Arc::new);
        self.hdri_revision = self.hdri_revision.wrapping_add(1);
        true
    }

    pub fn clear_hdri_selection(&mut self) {
        self.begin_hdri_selection();
    }

    pub fn play_dynamic_sequence(&mut self) {
        if dynamic_config(&self.recipe).is_none() {
            return;
        }
        self.reset_dynamic_simulation();
        self.dynamic_playing = true;
        self.dynamic_paused = false;
    }

    pub fn toggle_dynamic_pause(&mut self) {
        if self.dynamic_playing {
            self.dynamic_paused = !self.dynamic_paused;
        }
    }

    pub fn reset_dynamic_simulation(&mut self) {
        self.dynamic_playing = false;
        self.dynamic_paused = false;
        self.dynamic_time_sec = 0.0;
        self.dynamic_reset_rev = self.dynamic_reset_rev.wrapping_add(1);
        self.dynamic_status.clear();
    }

    fn record_pose_transition(&mut self, old_pose: &PoseParams) {
        if self.recipe.pose.animate_walk {
            self.prev_pose = self.recipe.pose.clone();
            self.transition = PoseTransition::Idle;
            return;
        }
        if old_pose.animate_walk || pose_angles_differ(old_pose, &self.recipe.pose) {
            if self.recipe.pose.transition_duration > 0.001 {
                self.prev_pose = old_pose.clone();
                self.transition = PoseTransition::Pending;
                self.transition_id = self.transition_id.wrapping_add(1);
            } else {
                self.snap_pose();
            }
        }
    }

    fn mark_mesh_pending(&mut self) {
        self.body_mesh_pending = true;
        self.stats = MeshStats::default();
        self.body_mesh_error = None;
    }

    fn mark_body_reload(&mut self) {
        self.body_revision = self.body_revision.wrapping_add(1);
        self.mark_mesh_pending();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn publish_mesh_result(
        &mut self,
        body_revision: u64,
        source: &Result<BodySource, String>,
        silhouette: &StockingSilhouette,
        accessories_geo: &[AccessoryGeometryKey],
        contact: &ContactMeshKey,
        dynamic: bool,
        knit: &KnitMeshKey,
        stats: MeshStats,
        error: Option<String>,
    ) -> bool {
        let current_knit = knit_mesh_key(
            &self.recipe,
            knit.is_some(),
            knit.as_ref().is_some_and(|(_, stabilize)| *stabilize),
        );
        if self.body_revision != body_revision
            || &self.recipe.silhouette != silhouette
            || &BodySource::from_recipe(&self.recipe) != source
            || self.recipe.accessories_geometry_key().as_slice() != accessories_geo
            || &contact_mesh_key(&self.recipe) != contact
            || dynamic_config(&self.recipe).is_some() != dynamic
            || &current_knit != knit
        {
            return false;
        }
        self.stats = stats;
        self.body_mesh_error = error;
        self.body_mesh_pending = false;
        true
    }

    /// Update only the static exporter request. The preview mesh, material
    /// revision, pose transition and running solver do not consume this field.
    pub fn set_export_render_triangle_budget(
        &mut self,
        budget: Option<RenderTriangleBudget>,
    ) -> bool {
        if self.recipe.export.render_triangle_budget == budget {
            return false;
        }
        self.recipe.export.render_triangle_budget = budget;
        true
    }

    pub fn update_recipe(&mut self, mut f: impl FnMut(&mut Recipe)) {
        let old_pose = self.recipe.pose.clone();
        let old_source = BodySource::from_recipe(&self.recipe);
        let old_silhouette = self.recipe.silhouette.clone();
        let old_acc_geo = self.recipe.accessories_geometry_key();
        let old_contact = contact_mesh_key(&self.recipe);
        let old_dyn = dynamic_inputs(&self.recipe);
        f(&mut self.recipe);
        self.recipe.sanitize();
        let new_dyn = dynamic_inputs(&self.recipe);
        if BodySource::from_recipe(&self.recipe) != old_source {
            self.mark_body_reload();
            self.reset_dynamic_simulation();
        } else if self.recipe.silhouette != old_silhouette
            || self.recipe.accessories_geometry_key() != old_acc_geo
            || contact_mesh_key(&self.recipe) != old_contact
            || new_dyn.is_some() != old_dyn.is_some()
        {
            self.mark_mesh_pending();
            self.reset_dynamic_simulation();
        } else if new_dyn != old_dyn {
            self.reset_dynamic_simulation();
        }
        self.record_pose_transition(&old_pose);
        self.recipe_revision = self.recipe_revision.wrapping_add(1);
    }

    pub fn set_recipe(&mut self, mut recipe: Recipe) {
        let old_pose = self.recipe.pose.clone();
        let old_acc_geo = self.recipe.accessories_geometry_key();
        let old_contact = contact_mesh_key(&self.recipe);
        recipe.sanitize();
        let old_dyn_on = dynamic_config(&self.recipe).is_some();
        let new_dyn_on = dynamic_config(&recipe).is_some();
        let reset_playback = old_dyn_on || new_dyn_on;
        if recipe.body_mesh_path.is_some()
            || BodySource::from_recipe(&self.recipe) != BodySource::from_recipe(&recipe)
        {
            self.mark_body_reload();
            self.reset_dynamic_simulation();
        } else if self.recipe.silhouette != recipe.silhouette
            || recipe.accessories_geometry_key() != old_acc_geo
            || contact_mesh_key(&recipe) != old_contact
            || old_dyn_on != new_dyn_on
        {
            self.mark_mesh_pending();
            self.reset_dynamic_simulation();
        } else if reset_playback {
            // Loading a recipe starts a fresh experiment even if parameters match.
            self.reset_dynamic_simulation();
        }
        self.recipe = recipe;
        self.record_pose_transition(&old_pose);
        self.recipe_revision = self.recipe_revision.wrapping_add(1);
    }

    pub fn set_selected_accessory(&mut self, id: Option<String>) {
        self.selected_accessory_id = id;
    }

    /// Snap the active pose immediately, cancelling any in-flight transition.
    pub fn snap_pose(&mut self) {
        self.prev_pose = self.recipe.pose.clone();
        self.transition = PoseTransition::Idle;
        self.transition_id = self.transition_id.wrapping_add(1);
    }

    /// Latch a pending transition at `time_sec` (so frame 1 always starts at `0.0`
    /// even after an idle gap) and return the normalized blend progress in `[0.0, 1.0]`.
    pub fn advance_transition(&mut self, time_sec: f32) -> f32 {
        self.anim_time_sec = time_sec;
        if self.recipe.pose.animate_walk {
            self.transition = PoseTransition::Idle;
            return 1.0;
        }
        let dur = self.recipe.pose.transition_duration;
        if dur <= 0.001 {
            self.transition = PoseTransition::Idle;
            self.prev_pose = self.recipe.pose.clone();
            return 1.0;
        }
        match self.transition {
            PoseTransition::Idle => 1.0,
            PoseTransition::Pending => {
                self.transition = PoseTransition::Running {
                    start_sec: time_sec,
                };
                0.0
            }
            PoseTransition::Running { start_sec } => {
                let t = ((time_sec - start_sec) / dur).clamp(0.0, 1.0);
                if t >= 1.0 {
                    self.transition = PoseTransition::Idle;
                    self.prev_pose = self.recipe.pose.clone();
                }
                t
            }
        }
    }

    /// Returns normalized transition blend progress in `[0.0, 1.0]` at `time_sec`.
    /// Returns `1.0` when walking or once the transition has settled.
    pub fn transition_blend(&self, time_sec: f32) -> f32 {
        if self.recipe.pose.animate_walk {
            return 1.0;
        }
        let dur = self.recipe.pose.transition_duration;
        if dur <= 0.001 {
            return 1.0;
        }
        match self.transition {
            PoseTransition::Idle => 1.0,
            PoseTransition::Pending => 0.0,
            PoseTransition::Running { start_sec } => ((time_sec - start_sec) / dur).clamp(0.0, 1.0),
        }
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.camera.orbit(dx, dy);
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn zoom(&mut self, delta: f32) {
        self.camera.zoom(delta);
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.camera.pan(dx, dy);
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn set_front(&mut self) {
        self.camera.set_front();
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn set_three_quarter(&mut self) {
        self.camera.set_three_quarter();
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn set_side(&mut self) {
        self.camera.set_side();
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn set_back(&mut self) {
        self.camera.set_back();
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn set_closeup(&mut self) {
        self.camera.set_closeup();
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    pub fn reset_camera(&mut self) {
        self.camera.reset();
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }

    /// Returns `true` when continuous GPU frames are needed (walk cycle, pose transition, or active dynamics).
    pub fn needs_animation(&self) -> bool {
        if self.recipe.pose.animate_walk {
            return true;
        }
        if self.dynamic_playing && !self.dynamic_paused && dynamic_config(&self.recipe).is_some() {
            return true;
        }
        match self.transition {
            PoseTransition::Idle => false,
            PoseTransition::Pending => true,
            PoseTransition::Running { start_sec } => {
                let dur = self.recipe.pose.transition_duration;
                dur > 0.001 && (self.anim_time_sec - start_sec) < dur
            }
        }
    }
}

pub type SharedViewportState = Arc<Mutex<ViewportState>>;

#[cfg(test)]
mod viewport_state_tests {
    use super::*;

    #[test]
    fn hdr_selection_invalidates_stale_results_and_retries_same_selection() {
        let mut state = ViewportState::new(Recipe::default());
        let first = state.begin_hdri_selection();
        let reviewed = state.hdri_revision;
        let second = state.begin_hdri_selection();
        assert_ne!(first, second);
        assert_ne!(reviewed, state.hdri_revision);
        assert!(!state.finish_hdri_selection(first, None));
        assert!(state.finish_hdri_selection(second, None));
        let third = state.begin_hdri_selection();
        state.clear_hdri_selection();
        assert!(!state.finish_hdri_selection(third, None));
        assert!(state.local_hdri.is_none());
    }

    #[test]
    fn viewport_state_tracks_camera_and_recipe_revisions() {
        let mut state = ViewportState::new(Recipe::default());
        assert_eq!(state.recipe_revision, 1);
        assert_eq!(state.camera_revision, 1);

        state.orbit(10.0, 5.0);
        assert_eq!(state.camera_revision, 2);
        state.zoom(20.0);
        assert_eq!(state.camera_revision, 3);
        state.pan(15.0, -5.0);
        assert_eq!(state.camera_revision, 4);
        state.set_front();
        assert_eq!(state.camera_revision, 5);
        state.set_three_quarter();
        assert_eq!(state.camera_revision, 6);
        state.set_side();
        assert_eq!(state.camera_revision, 7);
        state.set_back();
        assert_eq!(state.camera_revision, 8);
        state.set_closeup();
        assert_eq!(state.camera_revision, 9);
        state.reset_camera();
        assert_eq!(state.camera_revision, 10);

        state.update_recipe(|r| r.textile.denier = 40.0);
        assert_eq!(state.recipe_revision, 2);
        state.set_recipe(Recipe::default());
        assert_eq!(state.recipe_revision, 3);
    }

    #[test]
    fn export_budget_edits_do_not_invalidate_preview_or_reset_solver() {
        use reachin_core::{
            dynamics::DynamicConfig,
            render_budget::RenderTriangleCount,
        };
        let mut recipe = Recipe::default();
        recipe.industrial.dynamics = Some(DynamicConfig {
            enabled: true,
            ..DynamicConfig::default()
        });
        let mut state = ViewportState::new(recipe.clone());
        state.body_mesh_pending = false;
        state.stats = MeshStats { lod0_tris: 5_306, lod1_tris: 3_000, ..Default::default() };
        state.play_dynamic_sequence();
        state.dynamic_time_sec = 0.73;
        state.dynamic_status = "playing".into();
        state.transition = PoseTransition::Running { start_sec: 0.2 };
        let old_revisions = (
            state.recipe_revision, state.body_revision, state.camera_revision,
            state.dynamic_reset_rev, state.transition_id,
        );
        let old_stats = state.stats;
        let old_pose = state.prev_pose.clone();
        let old_transition = state.transition;
        let old_contact = contact_mesh_key(&state.recipe);
        let old_dynamics = dynamic_inputs(&state.recipe);
        for request in [
            Some(RenderTriangleBudget::Original {}),
            Some(RenderTriangleBudget::Fourfold {}),
            Some(RenderTriangleBudget::Sixteenfold {}),
            Some(RenderTriangleBudget::Custom {
                triangles: RenderTriangleCount::try_from(30_000).unwrap(),
            }),
            None,
        ] {
            assert!(state.set_export_render_triangle_budget(request));
            recipe.export.render_triangle_budget = request;
            assert_eq!(state.recipe, recipe);
            assert!(!state.set_export_render_triangle_budget(request));
            assert_eq!(state.stats, old_stats);
            assert!(!state.body_mesh_pending);
            assert!(state.body_mesh_error.is_none());
            assert!(state.dynamic_playing && !state.dynamic_paused);
            assert_eq!(state.dynamic_time_sec, 0.73);
            assert_eq!(state.dynamic_status, "playing");
            assert_eq!(state.prev_pose, old_pose);
            assert_eq!(state.transition, old_transition);
            assert_eq!(contact_mesh_key(&state.recipe), old_contact);
            assert_eq!(dynamic_inputs(&state.recipe), old_dynamics);
            assert_eq!(
                (state.recipe_revision, state.body_revision, state.camera_revision,
                 state.dynamic_reset_rev, state.transition_id),
                old_revisions,
            );
        }
    }

    #[test]
    fn body_reload_status_rejects_stale_source_and_accepts_same_path_retry() {
        use reachin_core::{BodyInputOrientation, BodyInputUnits, ExternalBodyInput};

        let mut state = ViewportState::new(Recipe::default());
        let initial_source = BodySource::from_recipe(&state.recipe);
        let cut = state.recipe.silhouette.clone();
        let initial_contact = contact_mesh_key(&state.recipe);
        let stats = MeshStats { lod0_tris: 12, ..Default::default() };
        assert!(state.body_mesh_pending);
        assert!(state.publish_mesh_result(0, &initial_source, &cut, &[], &initial_contact, false, &None, stats, None));
        assert!(!state.body_mesh_pending);

        state.update_recipe(|r| r.textile.denier = 30.0);
        assert_eq!(state.body_revision, 0);
        assert_eq!(state.stats, stats);
        assert!(!state.body_mesh_pending);

        let mut external = state.recipe.clone();
        external.body_mesh_path = Some("body.obj".into());
        state.set_recipe(external);
        let auto_revision = state.body_revision;
        let auto_source = BodySource::from_recipe(&state.recipe);
        assert!(state.body_mesh_pending);
        assert_eq!(state.stats, MeshStats::default());

        let mut configured = state.recipe.clone();
        configured.body_input = Some(ExternalBodyInput {
            orientation: BodyInputOrientation::ZUpPositiveY,
            units: BodyInputUnits::Mm,
        });
        state.set_recipe(configured);
        let explicit_revision = state.body_revision;
        let explicit_source = BodySource::from_recipe(&state.recipe);
        assert_ne!(explicit_revision, auto_revision);
        assert_ne!(explicit_source, auto_source);
        assert!(!state.publish_mesh_result(auto_revision, &auto_source, &cut, &[], &initial_contact, false, &None, stats, None));
        assert!(!state.publish_mesh_result(explicit_revision, &auto_source, &cut, &[], &initial_contact, false, &None, stats, None));
        let mut old_cut = cut.clone();
        old_cut.s_end = 0.2;
        assert!(!state.publish_mesh_result(explicit_revision, &explicit_source, &old_cut, &[], &initial_contact, false, &None, stats, None));
        assert!(state.body_mesh_pending);
        assert_eq!(state.stats, MeshStats::default());

        assert!(state.publish_mesh_result(
            explicit_revision,
            &explicit_source,
            &cut,
            &[],
            &initial_contact,
            false,
            &None,
            MeshStats::default(),
            Some("invalid external mesh".to_string()),
        ));
        assert!(!state.body_mesh_pending);
        assert!(state.body_mesh_error.is_some());

        // Reapplying a complete pair to the same file retries the load instead of
        // trusting the failed cache entry or advertising the previous error as new.
        state.set_recipe(state.recipe.clone());
        let retry_revision = state.body_revision;
        assert_ne!(retry_revision, explicit_revision);
        assert!(state.body_mesh_pending);
        assert!(state.body_mesh_error.is_none());
        assert!(!state.publish_mesh_result(explicit_revision, &explicit_source, &cut, &[], &initial_contact, false, &None, stats, None));
        assert!(state.publish_mesh_result(retry_revision, &explicit_source, &cut, &[], &initial_contact, false, &None, stats, None));
        assert!(!state.body_mesh_pending);
        assert_eq!(state.stats, stats);

        let mut builtin = state.recipe.clone();
        builtin.body_mesh_path = None;
        builtin.body_mesh_required = false;
        builtin.body_input = None;
        state.set_recipe(builtin);
        assert!(state.body_mesh_pending);
        assert_ne!(state.body_revision, retry_revision);
        assert!(!state.publish_mesh_result(retry_revision, &explicit_source, &cut, &[], &initial_contact, false, &None, stats, None));

        state.update_recipe(|r| r.pose.mannequin = reachin_core::BuiltinMannequin::Cc0FemaleAthletic);
        assert!(state.body_mesh_pending);
        assert_eq!(
            BodySource::from_recipe(&state.recipe),
            Ok(BodySource::Bundled(reachin_core::BuiltinMannequin::Cc0FemaleAthletic))
        );
    }

    #[test]
    fn rapid_cut_change_tracks_latest_result_without_reloading_body() {
        let mut state = ViewportState::new(Recipe::default());
        let body_revision = state.body_revision;
        let source = BodySource::from_recipe(&state.recipe);
        let cut_a = state.recipe.silhouette.clone();
        let contact = contact_mesh_key(&state.recipe);
        let stats = MeshStats { lod0_tris: 12, ..Default::default() };
        assert!(state.publish_mesh_result(body_revision, &source, &cut_a, &[], &contact, false, &None, stats, None));
        assert!(!state.body_mesh_pending);

        let mut b = state.recipe.clone();
        b.silhouette.s_end = 0.56;
        state.set_recipe(b);
        let cut_b = state.recipe.silhouette.clone();
        assert_eq!(state.body_revision, body_revision);
        assert!(state.body_mesh_pending);
        assert_eq!(state.stats, MeshStats::default());

        state.update_recipe(|r| r.silhouette.s_end = 0.64);
        let cut_c = state.recipe.silhouette.clone();
        let contact_c = contact_mesh_key(&state.recipe);
        assert_ne!(cut_b, cut_c);
        assert!(!state.publish_mesh_result(body_revision, &source, &cut_b, &[], &contact, false, &None, stats, None));
        assert!(state.body_mesh_pending);
        assert_eq!(state.stats, MeshStats::default());

        state.update_recipe(|r| r.textile.denier = 30.0);
        assert_eq!(state.body_revision, body_revision);
        assert!(state.body_mesh_pending);
        assert!(state.publish_mesh_result(
            body_revision, &source, &cut_c, &[], &contact_c, false, &None, MeshStats::default(), Some("cut failed".to_string()),
        ));
        assert!(!state.body_mesh_pending);
        assert!(state.body_mesh_error.is_some());

        state.update_recipe(|r| r.silhouette.s_end = cut_a.s_end);
        assert_eq!(state.recipe.silhouette, cut_a);
        assert_eq!(state.body_revision, body_revision);
        assert!(state.body_mesh_pending);
        assert!(state.body_mesh_error.is_none());
        assert!(!state.publish_mesh_result(body_revision, &source, &cut_c, &[], &contact_c, false, &None, stats, None));
        assert!(state.publish_mesh_result(body_revision, &source, &cut_a, &[], &contact, false, &None, stats, None));

        state.update_recipe(|r| r.textile.denier = 40.0);
        assert!(!state.body_mesh_pending);
        assert_eq!(state.body_revision, body_revision);
        assert_eq!(state.stats, stats);
        assert!(state.body_mesh_error.is_none());
    }

    #[test]
    fn pose_transition_needs_animation_lifecycle() {
        use reachin_core::PosePreset;

        let mut recipe = Recipe::default();
        recipe.pose.preset = PosePreset::Relaxed;
        recipe.pose.animate_walk = false;
        recipe.pose.transition_duration = 0.55;

        let mut state = ViewportState::new(recipe);
        assert!(!state.needs_animation());
        assert_eq!(state.transition_blend(0.0), 1.0);

        // Changing pose preset after a long idle gap (1.0s -> 12.0s) must still
        // start at blend_t = 0.0 on the very first rendered frame.
        state.anim_time_sec = 1.0;
        state.update_recipe(|r| r.pose.preset = PosePreset::Squat);
        assert_eq!(state.prev_pose.preset, PosePreset::Relaxed);
        assert_eq!(state.transition, PoseTransition::Pending);
        assert!(state.needs_animation());
        assert!((state.transition_blend(12.0) - 0.0).abs() < 1e-5);

        // First rendered frame after 11s idle latches start_sec = 12.0 and returns 0.0.
        assert!((state.advance_transition(12.0) - 0.0).abs() < 1e-5);
        assert_eq!(
            state.transition,
            PoseTransition::Running { start_sec: 12.0 }
        );
        assert!(state.needs_animation());

        // Mid-transition still requests animation frames.
        assert!((state.advance_transition(12.275) - 0.5).abs() < 1e-4);
        assert!(state.needs_animation());

        // Once settled past duration, needs_animation returns false.
        assert_eq!(state.advance_transition(12.56), 1.0);
        assert_eq!(state.transition, PoseTransition::Idle);
        assert!(!state.needs_animation());

        // Fine-tune slider change also triggers transition.
        state.update_recipe(|r| r.pose.knee_bend = 0.4);
        assert!(state.needs_animation());
        assert!((state.prev_pose.knee_bend - 0.0).abs() < 1e-5);

        // Walk cycle keeps needs_animation true regardless of transition.
        state.update_recipe(|r| r.pose.animate_walk = true);
        assert!(state.needs_animation());
        assert_eq!(state.transition, PoseTransition::Idle);
    }

    #[test]
    fn static_contact_toggle_marks_mesh_pending_and_rejects_stale_results() {
        let mut recipe = Recipe::default();
        recipe.industrial.tension = None;
        let spec = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../docs/tension-v1.json"
        ))
        .unwrap();
        let mut state = ViewportState::new(recipe.clone());
        let body_rev = state.body_revision;
        let source = BodySource::from_recipe(&state.recipe);
        let cut = state.recipe.silhouette.clone();
        let stats = MeshStats { lod0_tris: 24, ..Default::default() };
        assert!(state.publish_mesh_result(body_rev, &source, &cut, &[], &None, false, &None, stats, None));
        assert!(!state.body_mesh_pending);

        recipe.industrial = spec.clone();
        state.set_recipe(recipe.clone());
        assert!(state.body_mesh_pending);
        assert_eq!(state.body_revision, body_rev);
        let contact_on = contact_mesh_key(&state.recipe);
        assert!(contact_on.is_some());
        assert!(!state.publish_mesh_result(body_rev, &source, &cut, &[], &None, false, &None, stats, None));
        assert!(state.publish_mesh_result(body_rev, &source, &cut, &[], &contact_on, false, &None, stats, None));
        assert!(!state.body_mesh_pending);

        // Toggle static contact off via update_recipe: must mark pending and reject old contact key.
        state.update_recipe(|r| {
            r.industrial.tension.as_mut().unwrap().contact = false;
        });
        assert!(state.body_mesh_pending);
        assert_eq!(state.body_revision, body_rev);
        assert!(contact_mesh_key(&state.recipe).is_none());
        assert!(!state.publish_mesh_result(body_rev, &source, &cut, &[], &contact_on, false, &None, stats, None));
        assert!(state.publish_mesh_result(body_rev, &source, &cut, &[], &None, false, &None, stats, None));
        assert!(!state.body_mesh_pending);
    }

    #[test]
    fn dynamic_playback_pause_replay_and_recipe_switch_reset() {
        let mut recipe = Recipe::default();
        let mut state = ViewportState::new(recipe.clone());
        // Disabled by default: play does nothing.
        state.play_dynamic_sequence();
        assert!(!state.dynamic_playing);
        assert!(!state.needs_animation());

        let mut spec = reachin_core::industrial::IndustrialSpec::parse(include_str!(
            "../../../docs/tension-v1.json"
        ))
        .unwrap();
        spec.dynamics = Some(reachin_core::dynamics::DynamicConfig {
            enabled: true,
            ..Default::default()
        });
        spec.tension.as_mut().unwrap().contact = false;
        recipe.industrial = spec;
        state.set_recipe(recipe.clone());
        assert_eq!(state.dynamic_reset_rev, 1);
        state.play_dynamic_sequence();
        state.update_recipe(|r| {
            r.industrial
                .tension
                .as_mut()
                .unwrap()
                .stiffness_scale[0] *= 2.;
        });
        assert!(!state.dynamic_playing);
        state.play_dynamic_sequence();
        state.set_recipe(recipe);
        assert!(!state.dynamic_playing);

        state.play_dynamic_sequence();
        assert!(state.dynamic_playing && !state.dynamic_paused);
        assert!(state.needs_animation());
        let rev_after_play = state.dynamic_reset_rev;

        state.toggle_dynamic_pause();
        assert!(state.dynamic_paused);
        assert!(!state.needs_animation());

        state.toggle_dynamic_pause();
        assert!(!state.dynamic_paused);
        assert!(state.needs_animation());

        // Switching recipe / disabling dynamics must reliably reset playback state.
        state.update_recipe(|r| {
            r.industrial.dynamics.as_mut().unwrap().enabled = false;
        });
        assert!(!state.dynamic_playing);
        assert!(!state.dynamic_paused);
        assert_eq!(state.dynamic_time_sec, 0.0);
        assert!(state.dynamic_reset_rev > rev_after_play);
    }

    #[test]
    fn publish_mesh_result_rejects_mismatched_dynamic_and_knit_keys() {
        let mut state = ViewportState::new(Recipe::default());
        state.update_recipe(|r| r.textile.weave_type = reachin_core::WeaveType::PlainSheerNylon);
        let body_rev = state.body_revision;
        let source = BodySource::from_recipe(&state.recipe);
        let cut = state.recipe.silhouette.clone();
        let contact = contact_mesh_key(&state.recipe);
        let knit_on = knit_mesh_key(&state.recipe, true, true);
        assert!(knit_on.is_some());
        let stats = MeshStats { lod0_tris: 32, ..Default::default() };

        // Reject mismatched dynamic flag.
        assert!(!state.publish_mesh_result(body_rev, &source, &cut, &[], &contact, true, &None, stats, None));
        assert!(state.body_mesh_pending);

        // Enable dynamics: marks pending, rejects old dynamic=false result, accepts dynamic=true.
        state.update_recipe(|r| {
            r.industrial.dynamics = Some(reachin_core::dynamics::DynamicConfig {
                enabled: true,
                ..Default::default()
            });
        });
        assert!(state.body_mesh_pending);
        let dyn_contact = contact_mesh_key(&state.recipe);
        assert!(!state.publish_mesh_result(body_rev, &source, &cut, &[], &dyn_contact, false, &None, stats, None));
        assert!(state.publish_mesh_result(body_rev, &source, &cut, &[], &dyn_contact, true, &None, stats, None));
        assert!(!state.body_mesh_pending);

        // Disable dynamics again: marks pending, rejects dynamic=true result.
        state.update_recipe(|r| r.industrial.dynamics.as_mut().unwrap().enabled = false);
        assert!(state.body_mesh_pending);
        assert!(!state.publish_mesh_result(body_rev, &source, &cut, &[], &dyn_contact, true, &None, stats, None));

        // Knit key check: mismatch in industrial spec must be rejected.
        let knit_current = knit_mesh_key(&state.recipe, true, true);
        assert!(knit_current.is_some());
        assert_ne!(knit_on, knit_current);
        assert!(!state.publish_mesh_result(body_rev, &source, &cut, &[], &contact, false, &knit_on, stats, None));
        assert!(state.body_mesh_pending);

        // Knit key check: switching to ineligible weave_type (Fishnet) rejects stale knit=Some build.
        state.update_recipe(|r| r.textile.weave_type = reachin_core::WeaveType::Fishnet);
        assert!(knit_mesh_key(&state.recipe, true, true).is_none());
        assert!(!state.publish_mesh_result(body_rev, &source, &cut, &[], &contact, false, &knit_current, stats, None));
        assert!(state.body_mesh_pending);

        // Non-knit, non-dynamic build matches when weave_type is Fishnet.
        assert!(state.publish_mesh_result(body_rev, &source, &cut, &[], &contact, false, &None, stats, None));
        assert!(!state.body_mesh_pending);
    }
}
