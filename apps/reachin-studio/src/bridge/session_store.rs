//! Host-owned `SessionStore` and `StudioViewportAdapter` preserving live GPU
//! and controller state across TSX HMR module reloads (ADR-001 Sec 4.4).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nsh_core::JsonValue;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker, wgpu};
use reachin_gpu::SharedViewportState;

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
/// wrapper during HMR garbage collection does not evict the backing `SessionEntry`.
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
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .attach_or_create(session_key)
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

/// `GpuRenderer` bound dynamically to a host-owned `SessionStore` entry via the
/// `"sessionId"` prop. Re-receiving the same `sessionId` across HMR reloads is a
/// strict no-op, preserving the live `StockingRenderer` and its GPU resources.
pub struct StudioViewportAdapter {
    bound_id: Option<u32>,
    inner: Option<NshStockingAdapter>,
    prepared_ctx: Option<(wgpu::Device, wgpu::Queue, GpuWaker)>,
}

impl StudioViewportAdapter {
    pub fn new() -> Self {
        Self {
            bound_id: None,
            inner: None,
            prepared_ctx: None,
        }
    }

    pub fn bound_session_id(&self) -> Option<u32> {
        self.bound_id
    }

    /// Bind this viewport adapter to `id`. When already bound to `id`, this is a
    /// strict no-op so `StockingRenderer` is never torn down across HMR reloads.
    pub fn bind_session(&mut self, id: u32) {
        if self.bound_id == Some(id) {
            return;
        }
        let Some(runtime) = lookup_runtime(id) else {
            return;
        };
        let mut adapter = NshStockingAdapter::new(runtime.shared, runtime.waker, runtime.bundle);
        runtime.renderer_instances.fetch_add(1, Ordering::AcqRel);
        if let Some((device, queue, waker)) = &self.prepared_ctx {
            adapter.prepare_with_device(device, queue, waker.clone());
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

impl GpuRenderer for StudioViewportAdapter {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        self.prepared_ctx = Some((cx.device().clone(), cx.queue().clone(), cx.waker()));
        if let Some(inner) = self.inner.as_mut() {
            inner.prepare_with_device(cx.device(), cx.queue(), cx.waker());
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
        if let Some(inner) = self.inner.as_mut() {
            inner.render(frame);
        }
    }
}
