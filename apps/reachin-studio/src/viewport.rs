use std::sync::{Arc, Mutex};

use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker};
use reachin_core::Recipe;
use reachin_gpu::renderer::BundleStatus;
use reachin_gpu::{MeshStats, SharedViewportState, StockingRenderer, ViewportState};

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

/// Make recipe changes and invalidation of the old material status atomic
/// with respect to render publication. Always lock viewport before preview.
pub(super) fn edit_viewport_recipe(
    state: &SharedViewportState,
    preview: &SharedBundlePreview,
    edit: impl FnOnce(&mut ViewportState),
) -> Recipe {
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let revision = state.recipe_revision;
    edit(&mut state);
    if state.recipe_revision != revision {
        preview.lock().unwrap_or_else(|e| e.into_inner()).status = None;
    }
    state.recipe.clone()
}

type FrameStats = (u64, MeshStats, Option<String>, bool);

#[derive(Default)]
struct FramePublication {
    stats: Option<FrameStats>,
    retry_draw: bool,
}

/// Called with both viewport and preview locked. Report only the revision
/// that the renderer actually encoded, never relabel an in-flight frame.
fn publish_frame(
    state: &ViewportState,
    preview: &mut BundlePreview,
    requested: BundlePreview,
    drawn: Option<(u64, BundleStatus)>,
    last_emitted_stats: &mut Option<FrameStats>,
) -> FramePublication {
    let Some((revision, status)) = drawn else {
        return FramePublication::default();
    };
    if revision != state.recipe_revision {
        return FramePublication {
            retry_draw: true,
            ..Default::default()
        };
    }
    let Some(changed) = preview.publish(requested, status) else {
        return FramePublication {
            retry_draw: true,
            ..Default::default()
        };
    };
    let observed = (
        revision,
        state.stats,
        state.body_mesh_error.clone(),
        state.body_mesh_pending,
    );
    let stats = if changed || last_emitted_stats.as_ref() != Some(&observed) {
        *last_emitted_stats = Some(observed.clone());
        Some(observed)
    } else {
        None
    };
    FramePublication {
        stats,
        retry_draw: false,
    }
}

/// Thin NSH `GpuRenderer` adapter around the UI-independent `reachin_gpu::StockingRenderer`.
pub struct NshStockingAdapter {
    inner: StockingRenderer,
    state: SharedViewportState,
    waker: WakerHandle,
    bundle: SharedBundlePreview,
    last_emitted_stats: Option<FrameStats>,
    retry_draw: bool,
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
            retry_draw: false,
        }
    }
    fn report_frame(
        &mut self,
        requested: BundlePreview,
        drawn: Option<(u64, BundleStatus)>,
    ) -> Option<FrameStats> {
        let (publication, needs_more) = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut preview = self.bundle.lock().unwrap_or_else(|e| e.into_inner());
            let publication = publish_frame(
                &state,
                &mut preview,
                requested,
                drawn,
                &mut self.last_emitted_stats,
            );
            (
                publication,
                state.body_mesh_pending || state.needs_animation(),
            )
        };
        // Keep requesting frames after a rejected publication even if the UI
        // edit's wake was coalesced with the superseded frame.
        self.retry_draw = publication.retry_draw;
        if needs_more || self.retry_draw {
            self.waker.wake();
        }
        publication.stats
    }
}

impl GpuRenderer for NshStockingAdapter {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.waker.set(cx.waker());
        self.inner.prepare(cx.device(), cx.queue());
    }

    fn animating(&self) -> bool {
        self.retry_draw
            || self
                .state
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

        if let Some((_, stats, body_mesh_error, body_mesh_pending)) =
            self.report_frame(requested, self.inner.drawn_bundle_status())
        {
            frame.emit(
                "stats",
                serde_json::json!({
                    "lod0_tris": stats.lod0_tris,
                    "lod0_quads": stats.lod0_quads,
                    "lod1_tris": stats.lod1_tris,
                    "lod2_tris": stats.lod2_tris,
                    "body_mesh_error": body_mesh_error,
                    "body_mesh_pending": body_mesh_pending,
                }),
            );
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

    #[test]
    fn recipe_edit_during_draw_stays_pending_until_that_revision_is_drawn() {
        let mut state = ViewportState::new(Recipe::default());
        state.body_mesh_pending = false;
        let shared = Arc::new(Mutex::new(state));
        let preview = Arc::new(Mutex::new(BundlePreview {
            enabled: true,
            filter: true,
            status: None,
        }));
        let requested = *preview.lock().unwrap();
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let waker = WakerHandle::default();
        waker.set(GpuWaker::new({
            let wakes = wakes.clone();
            move || {
                wakes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }));
        let mut adapter = NshStockingAdapter::new(shared.clone(), waker, preview.clone());
        let revision_a = shared.lock().unwrap().recipe_revision;
        let initial = adapter.report_frame(requested, Some((revision_a, BundleStatus::Filtered)));
        assert_eq!(initial.unwrap().0, revision_a);
        assert!(!adapter.animating());
        assert_eq!(preview.lock().unwrap().status, Some(BundleStatus::Filtered));

        // A second frame snapshots A and starts an expensive lookup. Before
        // its receipt arrives, the UI changes the recipe (but not the toggles).
        edit_viewport_recipe(&shared, &preview, |state| {
            state.update_recipe(|recipe| {
                recipe.style.profile = reachin_core::StyleProfile::AnimeNpr;
            });
        });
        let revision_b = shared.lock().unwrap().recipe_revision;
        assert_ne!(revision_a, revision_b);
        assert_eq!(preview.lock().unwrap().status, None);

        let stale = adapter.report_frame(requested, Some((revision_a, BundleStatus::Filtered)));
        assert!(adapter.animating(), "retry survives a coalesced wake");
        assert_eq!(wakes.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert!(stale.is_none(), "A must not be emitted as B");
        assert_eq!(preview.lock().unwrap().status, None);

        let fresh = adapter.report_frame(
            requested,
            Some((revision_b, BundleStatus::RequiresShadedPbr)),
        );
        assert!(!adapter.animating());
        assert_eq!(fresh.unwrap().0, revision_b);
        assert_eq!(
            preview.lock().unwrap().status,
            Some(BundleStatus::RequiresShadedPbr)
        );
        assert!(
            adapter
                .report_frame(
                    requested,
                    Some((revision_b, BundleStatus::RequiresShadedPbr))
                )
                .is_none()
        );
        assert_eq!(wakes.load(std::sync::atomic::Ordering::Relaxed), 1);

        // Loading a recipe clears the status through the same edit path.
        edit_viewport_recipe(&shared, &preview, |state| {
            state.set_recipe(Recipe::default())
        });
        assert_eq!(preview.lock().unwrap().status, None);
    }

    #[test]
    fn stale_draw_cannot_consume_current_stats_even_when_the_status_matches() {
        let state = ViewportState::new(Recipe::default());
        let mut preview = BundlePreview {
            enabled: true,
            filter: false,
            status: Some(BundleStatus::Ready),
        };
        let requested = preview;
        let previous = (
            state.recipe_revision.wrapping_sub(1),
            state.stats,
            None,
            true,
        );
        let mut last = Some(previous.clone());
        let stale = publish_frame(
            &state,
            &mut preview,
            requested,
            Some((previous.0, BundleStatus::Ready)),
            &mut last,
        );
        assert!(stale.retry_draw);
        assert!(stale.stats.is_none());
        assert_eq!(last, Some(previous));
        let missing = publish_frame(&state, &mut preview, requested, None, &mut last);
        assert!(missing.stats.is_none());
        let current = publish_frame(
            &state,
            &mut preview,
            requested,
            Some((state.recipe_revision, BundleStatus::Ready)),
            &mut last,
        );
        assert!(!current.retry_draw);
        assert_eq!(current.stats.unwrap().0, state.recipe_revision);

        // A late receipt for the right recipe but the wrong toggle still
        // cannot acknowledge the request.
        preview.filter = true;
        preview.status = None;
        let stale_toggle = publish_frame(
            &state,
            &mut preview,
            requested,
            Some((state.recipe_revision, BundleStatus::Ready)),
            &mut last,
        );
        assert!(stale_toggle.retry_draw);
        assert!(stale_toggle.stats.is_none());
        assert_eq!(preview.status, None);
    }
}
