//! Opt-in observational diagnostics for an actual mounted NSH viewport.
//! No device/queue creation, callbacks, resource retention, or GPU submission.

use std::hash::{Hash, Hasher};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use serde_json::{Value, json};
use nsh_gpu::wgpu;
use reachin_gpu::renderer::ResourceQa;

const MAX_EVENTS: u64 = 256;
const SAMPLE_INTERVAL: u64 = 30;
static NEXT_MOUNT: AtomicU64 = AtomicU64::new(1);

fn is_enabled(value: Option<&str>) -> bool {
    value == Some("1")
}

pub(super) fn enabled() -> bool {
    is_enabled(std::env::var("REACHIN_STUDIO_HOST_QA").ok().as_deref())
}

/// Opaque, process-local hash of a wgpu handle; a diagnostic token, not
/// collision-free identity or native pointer. Never retain a target handle.
pub(super) fn token(value: &impl Hash) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hash);
    hash.finish()
}

// Keep local diagnostic records bounded, single-line and independent of
// adapter naming conventions. Do not include machine bus identifiers.
fn bounded_adapter_text(value: &str) -> Value {
    const MAX_CHARS: usize = 128;
    let text: String = value.chars().take(MAX_CHARS)
        .map(|c| if c.is_control() { '\u{FFFD}' } else { c })
        .collect();
    json!({
        "text": text,
        "truncated": value.chars().nth(MAX_CHARS).is_some(),
    })
}

/// Identity only from the adapter supplied as the origin of NSH's prepared
/// device. A bare context explicitly has no authoritative adapter identity.
pub(super) fn adapter_identity(info: Option<&wgpu::AdapterInfo>) -> Value {
    let Some(info) = info else {
        return json!({
            "status": "unavailable",
            "source": "nsh_gpu_context_origin",
        });
    };
    json!({
        "status": "available",
        "source": "nsh_gpu_context_origin",
        "backend": format!("{:?}", info.backend),
        "name": bounded_adapter_text(&info.name),
        "vendor": info.vendor,
        "device": info.device,
        "device_type": format!("{:?}", info.device_type),
        "driver": bounded_adapter_text(&info.driver),
        "driver_info": bounded_adapter_text(&info.driver_info),
    })
}

pub(super) fn emit(event: &str, mount: Option<u64>, session: Option<u32>, data: Value) {
    let record = json!({
        "schema": "reachin-studio-host-qa.v1",
        "pid": std::process::id(),
        "event": event,
        "mount": mount,
        "session": session,
        "data": data,
    });
    // A lost diagnostic sink must not change the renderer's control flow.
    let _ = writeln!(std::io::stderr().lock(), "STUDIO_HOST_QA {record}");
}

/// No file paths or handles: a safe renderer-local resource receipt.
pub(super) fn resource_receipt(qa: Option<ResourceQa>) -> Value {
    let Some(q) = qa else { return Value::Null; };
    json!({
        "prepare_returns": q.prepare_returns,
        "ibl_write_returns": q.ibl_write_returns,
        "ibl_bytes": q.ibl_bytes,
        "ibl_batches": q.ibl_batches,
        "ibl_key": q.ibl_key.map(|key| json!({
            "lighting": key.lighting,
            "local_revision": key.local_revision,
            "rotation_bits": key.rotation_bits,
            "exposure_bits": key.exposure_bits,
        })),
        "mesh_attempts": q.mesh_attempts,
        "mesh_failures": q.mesh_failures,
        "paired_mesh_uploads": q.paired_mesh_uploads,
        "accepted_mesh_uploads": q.accepted_mesh_uploads,
        "stale_mesh_results": q.stale_mesh_results,
        "accessory_rebuilds": q.accessory_rebuilds,
        "accessory_batch_creates": q.accessory_batch_creates,
        "dynamic_restore_uploads": q.dynamic_restore_uploads,
        "input_recipe_revision": q.input_recipe_revision,
        "current_body_tris": q.body_tris,
        "current_stocking_tris": q.stocking_tris,
        "current_accessory_batches": q.accessory_batches,
        "current_accessory_tris": q.accessory_tris,
    })
}

#[derive(Default)]
pub(super) struct Frames {
    pub(super) attempts: u64,
    pub(super) encoded: u64,
    pub(super) device_mismatch: u64,
    pub(super) queue_mismatch: u64,
    pub(super) unprepared: u64,
    pub(super) target_token_changes: u64,
    pub(super) size_changes: u64,
    last_target: Option<u64>,
    last_size: Option<(u32, u32)>,
}

impl Frames {
    /// Count callback invocations and the renderer's own encoded-revision
    /// witness. Neither means that the compositor presented the frame.
    pub(super) fn observe(
        &mut self,
        device_same: Option<bool>,
        queue_same: Option<bool>,
        target: u64,
        size: (u32, u32),
        encoded: bool,
    ) -> bool {
        self.attempts += 1;
        self.encoded += u64::from(encoded);
        self.device_mismatch += u64::from(device_same == Some(false));
        self.queue_mismatch += u64::from(queue_same == Some(false));
        self.unprepared += u64::from(device_same.is_none() || queue_same.is_none());
        let resized = self.last_size.is_some_and(|previous| previous != size);
        self.size_changes += u64::from(resized);
        self.target_token_changes += u64::from(self.last_target.is_some_and(|previous| previous != target));
        self.last_size = Some(size);
        self.last_target = Some(target);
        self.attempts == 1 || self.attempts.is_multiple_of(SAMPLE_INTERVAL)
            || resized || device_same != Some(true) || queue_same != Some(true)
    }

    pub(super) fn summary(&self) -> Value {
        json!({
            "render_callbacks": self.attempts,
            "encoded_revision_witnesses": self.encoded,
            "prepare_device_mismatch": self.device_mismatch,
            "prepare_queue_mismatch": self.queue_mismatch,
            "unprepared_callbacks": self.unprepared,
            "target_token_changes": self.target_token_changes,
            "size_changes": self.size_changes,
        })
    }
}

pub(super) struct HostQa {
    pub(super) mount: u64,
    pub(super) prepares: u64,
    pub(super) renderer_creates: u64,
    pub(super) renderer_prepares: u64,
    pub(super) frames: Frames,
    pub(super) dropped_events: u64,
    emitted: u64,
    last_resources: Option<ResourceQa>,
}

impl HostQa {
    fn new() -> Self {
        Self {
            mount: NEXT_MOUNT.fetch_add(1, Ordering::Relaxed),
            prepares: 0,
            renderer_creates: 0,
            renderer_prepares: 0,
            frames: Frames::default(),
            dropped_events: 0,
            emitted: 0,
            last_resources: None,
        }
    }

    pub(super) fn opt_in() -> Option<Self> {
        enabled().then(Self::new)
    }

    pub(super) fn event(&mut self, event: &str, session: Option<u32>, data: Value) {
        if self.emitted >= MAX_EVENTS {
            self.dropped_events += 1;
            return;
        }
        self.emitted += 1;
        emit(event, Some(self.mount), session, data);
    }

    pub(super) fn resources_changed(&mut self, current: Option<ResourceQa>) -> bool {
        let changed = current != self.last_resources;
        self.last_resources = current;
        changed
    }

    pub(super) fn finish(&self, session: Option<u32>, resources: Option<ResourceQa>) {
        emit("drop", Some(self.mount), session, json!({
            "prepare_calls": self.prepares,
            "renderer_constructions": self.renderer_creates,
            "renderer_prepare_calls": self.renderer_prepares,
            "frames": self.frames.summary(),
            "resources": resource_receipt(resources),
            "emitted_events": self.emitted,
            "suppressed_events": self.dropped_events,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_qa_adapter_identity_is_authoritative_or_unavailable() {
        assert_eq!(adapter_identity(None), json!({
            "status": "unavailable", "source": "nsh_gpu_context_origin",
        }));
        let mut info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Dx12);
        info.name = "Fixture GPU".into();
        info.vendor = 0x10de;
        info.device = 0x1234;
        info.driver = "fixture\nDriver".into();
        info.driver_info = "界".repeat(129);
        let receipt = adapter_identity(Some(&info));
        assert_eq!(receipt["status"], "available");
        assert_eq!(receipt["source"], "nsh_gpu_context_origin");
        assert_eq!(receipt["backend"], "Dx12");
        assert_eq!(receipt["device_type"], "DiscreteGpu");
        assert_eq!(receipt["vendor"], 0x10de);
        assert_eq!(receipt["device"], 0x1234);
        assert_eq!(receipt["name"], json!({"text": "Fixture GPU", "truncated": false}));
        assert_eq!(receipt["driver"], json!({"text": "fixture\u{FFFD}Driver", "truncated": false}));
        assert_eq!(receipt["driver_info"], json!({"text": "界".repeat(128), "truncated": true}));
    }

    #[test]
    fn host_qa_only_exact_opt_in() {
        assert!(!is_enabled(None));
        assert!(!is_enabled(Some("0")));
        assert!(!is_enabled(Some("true")));
        assert!(is_enabled(Some("1")));
    }

    #[test]
    fn host_qa_witness_counts_and_sampling() {
        let mut frames = Frames::default();
        assert!(frames.observe(Some(true), Some(true), 11, (960, 620), true));
        assert!(!frames.observe(Some(true), Some(true), 22, (960, 620), false));
        assert!(frames.observe(Some(false), Some(true), 22, (1360, 860), true));
        assert!(frames.observe(None, None, 22, (1360, 860), false));
        for frame in 5..=30 {
            assert_eq!(
                frames.observe(Some(true), Some(true), 22, (1360, 860), true),
                frame == 30
            );
        }
        assert_eq!(frames.attempts, 30);
        assert_eq!(frames.encoded, 28);
        assert_eq!(frames.device_mismatch, 1);
        assert_eq!(frames.queue_mismatch, 0);
        assert_eq!(frames.unprepared, 1);
        assert_eq!(frames.target_token_changes, 1);
        assert_eq!(frames.size_changes, 1);
    }

    #[test]
    fn host_qa_resource_receipts_sample_changes_and_reset_on_rebind() {
        let mut qa = HostQa::new();
        assert!(!qa.resources_changed(None));
        let mut counts = ResourceQa::default();
        assert!(qa.resources_changed(Some(counts)));
        assert!(!qa.resources_changed(Some(counts)));
        counts.ibl_write_returns = 6;
        counts.ibl_bytes = 349_440;
        counts.ibl_batches = 1;
        counts.input_recipe_revision = Some(7);
        assert!(qa.resources_changed(Some(counts)));
        assert!(!qa.resources_changed(Some(counts)));
        let receipt = resource_receipt(Some(counts));
        assert_eq!(receipt["ibl_bytes"], 349_440);
        assert_eq!(receipt["input_recipe_revision"], 7);
        assert_eq!(resource_receipt(None), Value::Null);
        assert!(qa.resources_changed(None));
        assert!(qa.resources_changed(Some(counts)));
    }

    #[test]
    fn host_qa_receipt_budget_retains_counters() {
        let mut qa = HostQa::new();
        // Do not write hundreds of test records merely to exercise the cap.
        qa.emitted = MAX_EVENTS;
        qa.event("frame", Some(1), Value::Null);
        assert_eq!(qa.emitted, MAX_EVENTS);
        assert_eq!(qa.dropped_events, 1);
        qa.frames.observe(Some(true), Some(false), 1, (1, 1), false);
        assert_eq!(qa.frames.queue_mismatch, 1);
    }
}
