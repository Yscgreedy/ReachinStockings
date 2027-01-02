//! Rust-host session reuse and per-viewport GPU adapter bindings.

#[path = "host_diagnostics.rs"]
mod host_diagnostics;
use host_diagnostics::{HostQa, adapter_identity, emit, enabled, resource_receipt, token};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nsh_core::JsonValue;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker, wgpu};
use reachin_gpu::SharedViewportState;
use serde_json::json;

use crate::controller::{SharedBundlePreview, StudioController, ViewportWaker};
use crate::viewport::NshStockingAdapter;

struct SessionEntry {
    id: u32,
    key: String,
    controller: Arc<Mutex<StudioController>>,
    shared: SharedViewportState,
    waker: ViewportWaker,
    bundle: SharedBundlePreview,
    attach_count: Arc<AtomicU64>,
    renderer_instances: Arc<AtomicU64>,
}

struct SessionRuntime {
    shared: SharedViewportState,
    waker: ViewportWaker,
    bundle: SharedBundlePreview,
    renderer_instances: Arc<AtomicU64>,
}

/// Cloneable handle to a host-owned Studio session. Dropping a JS `StudioBridge`
/// wrapper does not evict the backing `SessionEntry`.
#[derive(Clone)]
pub struct SessionHandle {
    pub id: u32,
    pub key: String,
    pub controller: Arc<Mutex<StudioController>>,
    pub shared: SharedViewportState,
    pub attach_count: Arc<AtomicU64>,
    pub renderer_instances: Arc<AtomicU64>,
}

impl SessionHandle {
    pub fn attach_count(&self) -> u64 {
        self.attach_count.load(Ordering::Acquire)
    }

    pub fn renderer_create_count(&self) -> u64 {
        self.renderer_instances.load(Ordering::Acquire)
    }
}

struct SessionStore {
    next_id: u32,
    by_key: HashMap<String, u32>,
    by_id: HashMap<u32, SessionEntry>,
}

impl SessionStore {
    fn new() -> Self {
        Self {
            next_id: 1,
            by_key: HashMap::new(),
            by_id: HashMap::new(),
        }
    }

    fn attach_or_create(&mut self, session_key: &str) -> SessionHandle {
        if let Some(&id) = self.by_key.get(session_key)
            && let Some(entry) = self.by_id.get(&id)
        {
            entry.attach_count.fetch_add(1, Ordering::AcqRel);
            return SessionHandle {
                id: entry.id,
                key: entry.key.clone(),
                controller: entry.controller.clone(),
                shared: entry.shared.clone(),
                attach_count: entry.attach_count.clone(),
                renderer_instances: entry.renderer_instances.clone(),
            };
        }

        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).expect("session id overflow");

        let ctrl = StudioController::new_default();
        let shared = ctrl.shared();
        let waker = ctrl.waker();
        let bundle = ctrl.bundle();
        let controller = Arc::new(Mutex::new(ctrl));
        let attach_count = Arc::new(AtomicU64::new(1));
        let renderer_instances = Arc::new(AtomicU64::new(0));
        let key = session_key.to_owned();

        let entry = SessionEntry {
            id,
            key: key.clone(),
            controller: controller.clone(),
            shared: shared.clone(),
            waker,
            bundle,
            attach_count: attach_count.clone(),
            renderer_instances: renderer_instances.clone(),
        };
        self.by_key.insert(key.clone(), id);
        self.by_id.insert(id, entry);

        SessionHandle {
            id,
            key,
            controller,
            shared,
            attach_count,
            renderer_instances,
        }
    }

    fn reset_session(&mut self, session_key: &str) {
        if let Some(id) = self.by_key.remove(session_key) {
            self.by_id.remove(&id);
        }
    }

    fn lookup_runtime(&self, id: u32) -> Option<SessionRuntime> {
        let entry = self.by_id.get(&id)?;
        Some(SessionRuntime {
            shared: entry.shared.clone(),
            waker: entry.waker.clone(),
            bundle: entry.bundle.clone(),
            renderer_instances: entry.renderer_instances.clone(),
        })
    }
}

fn store() -> &'static Mutex<SessionStore> {
    static STORE: OnceLock<Mutex<SessionStore>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(SessionStore::new()))
}

/// Attach to an existing host session for `session_key` or create one on first attach.
pub fn attach_or_create(session_key: &str) -> SessionHandle {
    let handle = store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .attach_or_create(session_key);
    if enabled() {
        let count = handle.attach_count();
        if count <= 30 || count.is_multiple_of(30) {
            let state = handle.shared.lock().unwrap_or_else(|e| e.into_inner());
            emit("attach", None, Some(handle.id), json!({
                "attach_count": count,
                "renderer_create_count": handle.renderer_create_count(),
                "recipe_revision": state.recipe_revision,
                "camera_revision": state.camera_revision,
            }));
        }
    }
    handle
}

/// Evict the host session for `session_key` (used by tests to isolate runs).
pub fn reset_session(session_key: &str) {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .reset_session(session_key);
}

fn lookup_runtime(id: u32) -> Option<SessionRuntime> {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .lookup_runtime(id)
}

/// Owns the renderer for one mounted viewport and binds it to a host session
/// via `sessionId`. A new viewport mount needs a new renderer even if it reuses
/// the same session.
pub struct StudioViewportAdapter {
    bound_id: Option<u32>,
    inner: Option<NshStockingAdapter>,
    prepared_ctx: Option<(wgpu::Device, wgpu::Queue, GpuWaker)>,
    qa: Option<HostQa>,
}

impl StudioViewportAdapter {
    pub fn new() -> Self {
        let mut qa = HostQa::opt_in();
        if let Some(qa) = &mut qa {
            qa.event("construct", None, json!({}));
        }
        Self {
            bound_id: None,
            inner: None,
            prepared_ctx: None,
            qa,
        }
    }

    pub fn bound_session_id(&self) -> Option<u32> {
        self.bound_id
    }

    /// Bind to `id`; repeating the same ID on this adapter is a no-op.
    pub fn bind_session(&mut self, id: u32) {
        if self.bound_id == Some(id) {
            // HMR may repeat the same binding without rebuilding the renderer.
            if let Some(qa) = &mut self.qa {
                qa.event("bind_reused", Some(id), json!({}));
            }
            return;
        }
        let Some(runtime) = lookup_runtime(id) else {
            return;
        };
        let mut adapter = NshStockingAdapter::new(runtime.shared, runtime.waker, runtime.bundle);
        let prior_constructions = runtime.renderer_instances.fetch_add(1, Ordering::AcqRel);
        if let Some(qa) = &mut self.qa {
            // Preserve the outgoing renderer's totals before replacing it. As
            // with frame events, suppression at the bounded cap is explicit.
            if let Some(previous) = self.inner.as_ref() {
                qa.event("renderer_replaced", self.bound_id, json!({
                    "renderer_ordinal": qa.renderer_creates,
                    "resources": resource_receipt(previous.resource_qa_snapshot()),
                }));
            }
            qa.resources_changed(None);
            adapter.enable_resource_qa();
            qa.renderer_creates += 1;
            qa.event("bind_constructed", Some(id), json!({
                "previous_session": self.bound_id,
                "session_renderer_create_count": prior_constructions + 1,
                "prepared_context_available": self.prepared_ctx.is_some(),
            }));
        }
        if let Some((device, queue, waker)) = &self.prepared_ctx {
            adapter.prepare_with_device(device, queue, waker.clone());
            if let Some(qa) = &mut self.qa {
                qa.renderer_prepares += 1;
            }
        }
        self.bound_id = Some(id);
        self.inner = Some(adapter);
    }
}

impl Default for StudioViewportAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for StudioViewportAdapter {
    fn drop(&mut self) {
        if let Some(qa) = &self.qa {
            qa.finish(self.bound_id, self.inner.as_ref().and_then(NshStockingAdapter::resource_qa_snapshot));
        }
    }
}

impl GpuRenderer for StudioViewportAdapter {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        if let Some(qa) = &mut self.qa {
            qa.prepares += 1;
            let device_same = self.prepared_ctx.as_ref().map(|(device, _, _)| device == cx.device());
            let queue_same = self.prepared_ctx.as_ref().map(|(_, queue, _)| queue == cx.queue());
            // NSH creates this context from its actual selected adapter and
            // device. Query only that borrowed origin, never a new adapter.
            let adapter_info = cx.adapter().map(|adapter| adapter.get_info());
            qa.event("prepare", self.bound_id, json!({
                "prepare_index": qa.prepares,
                "device_same_as_previous_prepare": device_same,
                "queue_same_as_previous_prepare": queue_same,
                "device_token": token(cx.device()),
                "queue_token": token(cx.queue()),
                "max_non_sampler_bindings": cx.device().limits().max_non_sampler_bindings,
                "adapter_identity": adapter_identity(adapter_info.as_ref()),
            }));
        }
        self.prepared_ctx = Some((cx.device().clone(), cx.queue().clone(), cx.waker()));
        if let Some(inner) = self.inner.as_mut() {
            inner.prepare_with_device(cx.device(), cx.queue(), cx.waker());
            if let Some(qa) = &mut self.qa {
                qa.renderer_prepares += 1;
            }
        }
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        if name != "sessionId" {
            return;
        }
        let parsed = value.and_then(|v| {
            v.as_u64().or_else(|| {
                v.as_f64()
                    .filter(|f| f.is_finite() && *f >= 0.0 && *f <= u32::MAX as f64)
                    .map(|f| f as u64)
            })
        });
        if let Some(id) = parsed.and_then(|n| u32::try_from(n).ok()) {
            self.bind_session(id);
        }
    }

    fn animating(&self) -> bool {
        self.inner.as_ref().is_some_and(GpuRenderer::animating)
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        // Inspect only the NSH-provided handles. A token for the target avoids
        // retaining swapchain resources beyond the callback.
        let observed = self.qa.as_ref().map(|_| {
            let device_same = self.prepared_ctx.as_ref().map(|(device, _, _)| device == frame.device());
            let queue_same = self.prepared_ctx.as_ref().map(|(_, queue, _)| queue == frame.queue());
            (device_same, queue_same, token(frame.target()), (frame.width(), frame.height()))
        });
        if let Some(inner) = self.inner.as_mut() {
            inner.render(frame);
        }
        if let (Some(qa), Some((device_same, queue_same, target, size))) = (&mut self.qa, observed) {
            let encoded = self.inner.as_ref().and_then(NshStockingAdapter::host_qa_encoded_revision);
            let resources = self.inner.as_ref().and_then(NshStockingAdapter::resource_qa_snapshot);
            let changed = qa.resources_changed(resources);
            if qa.frames.observe(device_same, queue_same, target, size, encoded.is_some()) || changed {
                let snapshot = self.inner.as_ref().map(NshStockingAdapter::host_qa_snapshot);
                qa.event("frame", self.bound_id, json!({
                    "device_same_as_prepare": device_same,
                    "queue_same_as_prepare": queue_same,
                    "target_token": target,
                    "width": size.0,
                    "height": size.1,
                    "counts": qa.frames.summary(),
                    "snapshot": snapshot,
                    "renderer_ordinal": qa.renderer_creates,
                    "resources": resource_receipt(resources),
                }));
            }
        }
    }
}
