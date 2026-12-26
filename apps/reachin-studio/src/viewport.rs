use std::sync::{Arc, Mutex};

use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker};
use reachin_gpu::{MeshStats, SharedViewportState, StockingRenderer};

/// Shared handle to the active viewport's `GpuWaker` so UI controls can schedule
/// on-demand redraws without running a continuous 60–120fps busy loop.
#[derive(Clone, Default)]
pub struct WakerHandle(Arc<Mutex<Option<GpuWaker>>>);

impl WakerHandle {
    pub fn set(&self, waker: GpuWaker) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    pub fn wake(&self) {
        if let Some(w) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w.wake();
        }
    }
}

/// Thin NSH `GpuRenderer` adapter around the UI-independent `reachin_gpu::StockingRenderer`.
pub struct NshStockingAdapter {
    inner: StockingRenderer,
    state: SharedViewportState,
    waker: WakerHandle,
    last_emitted_stats: Option<(u64, MeshStats, Option<String>, bool)>,
}

impl NshStockingAdapter {
    pub fn new(state: SharedViewportState, waker: WakerHandle) -> Self {
        Self {
            inner: {
                let mut renderer = StockingRenderer::new(state.clone());
                renderer.set_bundle_filter(
                    std::env::var("REACHIN_BUNDLE_FILTER").as_deref() == Ok("1"),
                );
                renderer.set_bundle_scattering(
                    std::env::var("REACHIN_BUNDLE_SCATTERING").as_deref() == Ok("1"),
                );
                renderer
            },
            state,
            waker,
            last_emitted_stats: None,
        }
    }
}

impl GpuRenderer for NshStockingAdapter {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.waker.set(cx.waker());
        self.inner.prepare(cx.device(), cx.queue());
    }

    fn animating(&self) -> bool {
        self.state
            .lock()
            .map(|g| g.body_mesh_pending || g.needs_animation())
            .unwrap_or(false)
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.anim_time_sec = frame.time().as_secs_f32();
        }
        let device = frame.device().clone();
        let queue = frame.queue().clone();
        let target = frame.target().clone();
        let format = frame.format();
        let width = frame.width();
        let height = frame.height();
        let encoder = frame.encoder();
        self.inner
            .render(&device, &queue, &target, format, width, height, encoder);

        let (rev, stats, body_mesh_error, body_mesh_pending, needs_more) = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                guard.recipe_revision,
                guard.stats,
                guard.body_mesh_error.clone(),
                guard.body_mesh_pending,
                guard.body_mesh_pending || guard.needs_animation(),
            )
        };
        if needs_more {
            // A superseded mesh build has to redraw even when the UI's wake
            // was coalesced with this frame; matching success/failure ends it.
            self.waker.wake();
        }
        let observed = (rev, stats, body_mesh_error, body_mesh_pending);
        if self.last_emitted_stats.as_ref() != Some(&observed) {
            frame.emit(
                "stats",
                serde_json::json!({
                    "lod0_tris": stats.lod0_tris,
                    "lod0_quads": stats.lod0_quads,
                    "lod1_tris": stats.lod1_tris,
                    "lod2_tris": stats.lod2_tris,
                    "body_mesh_error": &observed.2,
                    "body_mesh_pending": observed.3,
                }),
            );
            self.last_emitted_stats = Some(observed);
        }
    }
}
