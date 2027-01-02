use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker, wgpu};
use reachin_gpu::renderer::{BundleStatus, ResourceQa};
use reachin_gpu::{MeshStats, SharedViewportState, StockingRenderer, ViewportState};

use crate::controller::{BundlePreview, SharedBundlePreview, ViewportWaker};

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
    waker: ViewportWaker,
    bundle: SharedBundlePreview,
    last_emitted_stats: Option<FrameStats>,
    retry_draw: bool,
}

impl NshStockingAdapter {
    pub fn new(
        state: SharedViewportState,
        waker: ViewportWaker,
        bundle: SharedBundlePreview,
    ) -> Self {
        use reachin_gpu::renderer::ShellLevel;
        let mut inner = StockingRenderer::new(state.clone());
        match std::env::var("REACHIN_SHELL_LOD").as_deref() {
            Ok("auto") => inner.set_auto_shell_level(),
            Ok("1") => inner.set_shell_level(ShellLevel::Medium),
            Ok("2") => inner.set_shell_level(ShellLevel::Coarse),
            _ => inner.set_shell_level(ShellLevel::Base),
        }
        inner.set_material_knit(std::env::var("REACHIN_MATERIAL_KNIT").as_deref() == Ok("1"));
        inner.set_knit_stabilization(std::env::var("REACHIN_KNIT_STABILIZE").as_deref() != Ok("0"));
        Self {
            inner,
            bundle,
            state,
            waker,
            last_emitted_stats: None,
            retry_draw: false,
        }
    }

    pub(crate) fn enable_resource_qa(&mut self) {
        self.inner.enable_resource_qa();
    }

    pub(crate) fn resource_qa_snapshot(&self) -> Option<ResourceQa> {
        self.inner.resource_qa_snapshot()
    }

    /// Prepare GPU pipelines and bind the viewport waker directly without
    /// constructing a synthetic `GpuContext`.
    pub fn prepare_with_device(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        waker: GpuWaker,
    ) {
        self.waker.set(move || waker.wake());
        self.inner.prepare(device, queue);
    }

    /// Diagnostic snapshot after a render call. The drawn revision comes from
    /// the renderer; the camera and mesh state are contemporaneous samples,
    /// not proof that a particular camera revision was presented.
    pub(crate) fn host_qa_snapshot(&self) -> serde_json::Value {
        let drawn = self.inner.drawn_bundle_status().map(|(revision, _)| revision);
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        serde_json::json!({
            "encoded_recipe_revision": drawn,
            "requested_recipe_revision": state.recipe_revision,
            "sampled_camera_revision": state.camera_revision,
            "shell_lod": self.inner.drawn_shell_level().map(|level| level as usize),
            "shell_transition": self.inner.shell_transition_active(),
            "sampled_mesh": {
                "lod0_tris": state.stats.lod0_tris,
                "lod0_quads": state.stats.lod0_quads,
                "lod1_tris": state.stats.lod1_tris,
                "lod2_tris": state.stats.lod2_tris,
                "accessory_tris": state.stats.accessory_tris,
            },
            "body_pending": state.body_mesh_pending,
            "body_error": state.body_mesh_error.is_some(),
        })
    }

    pub(crate) fn host_qa_encoded_revision(&self) -> Option<u64> {
        self.inner.drawn_bundle_status().map(|(revision, _)| revision)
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
        self.prepare_with_device(cx.device(), cx.queue(), cx.waker());
    }

    fn animating(&self) -> bool {
        self.retry_draw
            || self.inner.shell_transition_active()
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
    use std::sync::{Arc, Mutex};

    use reachin_core::Recipe;

    use super::*;
    use crate::controller::edit_viewport_recipe;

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
        let waker = ViewportWaker::default();
        waker.set({
            let wakes = wakes.clone();
            move || {
                wakes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        });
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
