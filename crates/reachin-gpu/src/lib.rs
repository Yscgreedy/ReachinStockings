//! Zero-NSH-dependency `wgpu 30` rendering core for ReachinStockings.
//! Can be mounted inside NSH (`nsh-gpu`), Tauri, egui/winit, or headless tests.

pub mod camera;
pub mod renderer;

use std::sync::{Arc, Mutex};

use reachin_core::Recipe;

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
    pub stats: MeshStats,
}

impl ViewportState {
    pub fn new(recipe: Recipe) -> Self {
        Self {
            recipe,
            camera: OrbitCamera::default(),
            recipe_revision: 1,
            camera_revision: 1,
            stats: MeshStats::default(),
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

    pub fn reset_camera(&mut self) {
        self.camera.reset();
        self.camera_revision = self.camera_revision.wrapping_add(1);
    }
}

pub type SharedViewportState = Arc<Mutex<ViewportState>>;
