use std::sync::{Arc, Mutex};

use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker};
use reachin_gpu::renderer::BundleStatus;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundlePreview {
    pub enabled: bool,
    pub filter: bool,
    pub status: Option<BundleStatus>,
}

impl BundlePreview {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var("REACHIN_BUNDLE_SCATTERING").as_deref() == Ok("1"),
            filter: std::env::var("REACHIN_BUNDLE_FILTER").as_deref() == Ok("1"),
            status: None,
        }
    }

    // A toggle may race a cold table build. Never publish stale settings,
    // and notify the UI even if a quick off/on ends at the previous mode.
    fn publish(&mut self, request: Self, status: BundleStatus) -> Option<bool> {
        if (self.enabled, self.filter) != (request.enabled, request.filter) {
            return None;
        }
        let changed = self.status != Some(status);
        self.status = Some(status);
        Some(changed)
    }

    pub fn label(self) -> &'static str {
        if !self.enabled {
            return "原有着色路径";
        }
        match self.status {
            None => "等待视口刷新",
            Some(BundleStatus::RequiresShadedPbr) => "需切换至写实 PBR 和正常着色",
            Some(BundleStatus::MissingChart) => "缺少有效织物参考域，已回退",
            Some(BundleStatus::UnsupportedYarn) => "无法构建包覆纱可见性表，已回退",
            Some(BundleStatus::Ready) => "纤维束表已加载",
            Some(BundleStatus::Filtered) => "纤维束表与方向过滤已加载",
            Some(BundleStatus::FilterUnavailable) => "纤维束表已加载，当前织法或方向分布不启用过滤",
            Some(BundleStatus::Off) => "原有着色路径",
        }
    }
}

pub type SharedBundlePreview = Arc<Mutex<BundlePreview>>;

/// Thin NSH `GpuRenderer` adapter around the UI-independent `reachin_gpu::StockingRenderer`.
pub struct NshStockingAdapter {
    inner: StockingRenderer,
    state: SharedViewportState,
    waker: WakerHandle,
    bundle: SharedBundlePreview,
    last_emitted_stats: Option<(u64, MeshStats, Option<String>, bool)>,
}

impl NshStockingAdapter {
    pub fn new(
        state: SharedViewportState,
        waker: WakerHandle,
        bundle: SharedBundlePreview,
    ) -> Self {
        Self {
            inner: StockingRenderer::new(state.clone()),
            bundle,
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
        let requested = *self.bundle.lock().unwrap_or_else(|e| e.into_inner());
        self.inner.set_bundle_scattering(requested.enabled);
        self.inner.set_bundle_filter(requested.filter);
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
        let published = self
            .bundle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .publish(requested, self.inner.bundle_status());
        if published.is_none() {
            self.waker.wake();
        }
        let observed = (rev, stats, body_mesh_error, body_mesh_pending);
        if published == Some(true) || self.last_emitted_stats.as_ref() != Some(&observed) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_preview_rejects_stale_and_acknowledges_coalesced_toggles() {
        let mut state = BundlePreview {
            enabled: true,
            filter: false,
            status: None,
        };
        let request = state;
        assert_eq!(state.publish(request, BundleStatus::Ready), Some(true));
        assert_eq!(state.publish(request, BundleStatus::Ready), Some(false));
        state.enabled = false;
        state.status = None;
        assert_eq!(state.publish(request, BundleStatus::Ready), None);
        assert!(state.status.is_none());
        state.enabled = true;
        assert_eq!(state.publish(request, BundleStatus::Ready), Some(true));
        state.filter = true;
        state.status = None;
        assert_eq!(state.publish(request, BundleStatus::Ready), None);
        assert_eq!(state.publish(state, BundleStatus::Filtered), Some(true));
    }
}
