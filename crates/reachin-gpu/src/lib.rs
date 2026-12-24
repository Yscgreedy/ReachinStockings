//! Zero-NSH-dependency `wgpu 30` rendering core for ReachinStockings.
//! Can be mounted inside NSH (`nsh-gpu`), Tauri, egui/winit, or headless tests.

pub mod camera;
pub mod renderer;

use std::sync::{Arc, Mutex};

use reachin_core::Recipe;
use reachin_geometry::generate_stocking_assets;

pub use camera::OrbitCamera;
pub use renderer::StockingRenderer;

/// Live mesh budget stats reported back to the UI HUD.
#[derive(Debug, Clone, Copy, Default)]
pub struct MeshStats {
    pub lod0_tris: usize,
    pub lod0_quads: usize,
    pub lod1_tris: usize,
    pub lod2_tris: usize,
}

/// Shared state bridged between the UI thread and the dedicated `wgpu` render thread.
pub struct ViewportState {
    pub recipe: Recipe,
    pub camera: OrbitCamera,
    pub recipe_revision: u64,
    pub camera_revision: u64,
    pub anim_time_sec: f32,
    pub stats: MeshStats,
}

impl ViewportState {
    pub fn new(recipe: Recipe) -> Self {
        let assets = generate_stocking_assets(&recipe);
        let stats = MeshStats {
            lod0_tris: assets.lod0.tri_count(),
            lod0_quads: assets.lod0.quad_count(),
            lod1_tris: assets.lod1.tri_count(),
            lod2_tris: assets.lod2.tri_count(),
        };
        Self {
            recipe,
            camera: OrbitCamera::default(),
            recipe_revision: 1,
            camera_revision: 1,
            anim_time_sec: 0.0,
            stats,
        }
    }

    pub fn update_recipe(&mut self, mut f: impl FnMut(&mut Recipe)) {
        f(&mut self.recipe);
        self.recipe.sanitize();
        self.recipe_revision = self.recipe_revision.wrapping_add(1);
    }

    pub fn set_recipe(&mut self, mut recipe: Recipe) {
        recipe.sanitize();
        self.recipe = recipe;
        self.recipe_revision = self.recipe_revision.wrapping_add(1);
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

    /// Returns `true` when continuous GPU frames are needed (walk cycle or pose transition).
    pub fn needs_animation(&self) -> bool {
        self.recipe.pose.animate_walk
    }
}

pub type SharedViewportState = Arc<Mutex<ViewportState>>;

#[cfg(test)]
mod tests {
    use super::*;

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
}
