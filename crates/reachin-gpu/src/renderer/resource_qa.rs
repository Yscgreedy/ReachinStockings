//! Opt-in renderer-local resource receipts. CPU call-return observations only;
//! no device-wide allocation/peak, GPU completion, or validation guarantee.

use reachin_core::LightingPreset;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IblQaKey {
    pub lighting: LightingPreset,
    pub local_revision: Option<u64>,
    pub rotation_bits: u32,
    pub exposure_bits: u32,
}

/// Cumulative resource work on one renderer, including work later discarded.
/// Accepted mesh results are counted separately from upload call returns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceQa {
    pub prepare_returns: u64,
    pub ibl_write_returns: u64,
    pub ibl_bytes: u64,
    pub ibl_batches: u64,
    pub ibl_key: Option<IblQaKey>,
    pub mesh_attempts: u64,
    pub mesh_failures: u64,
    pub paired_mesh_uploads: u64,
    pub accepted_mesh_uploads: u64,
    pub stale_mesh_results: u64,
    pub accessory_rebuilds: u64,
    pub accessory_batch_creates: u64,
    pub dynamic_restore_uploads: u64,
    pub input_recipe_revision: Option<u64>,
    // Current draw resources, sampled without retaining handles.
    pub body_tris: u64,
    pub stocking_tris: u64,
    pub accessory_batches: u64,
    pub accessory_tris: u64,
}

impl ResourceQa {
    pub(super) fn ibl_write_returned(&mut self, bytes: usize) {
        self.ibl_write_returns = self.ibl_write_returns.saturating_add(1);
        self.ibl_bytes = self.ibl_bytes.saturating_add(bytes as u64);
    }

    pub(super) fn ibl_batch_returned(&mut self, key: IblQaKey) {
        self.ibl_batches = self.ibl_batches.saturating_add(1);
        self.ibl_key = Some(key);
    }

    pub(super) fn mesh_result(&mut self, built: bool, accepted: bool) {
        if built {
            self.paired_mesh_uploads = self.paired_mesh_uploads.saturating_add(1);
            if accepted {
                self.accepted_mesh_uploads = self.accepted_mesh_uploads.saturating_add(1);
            }
        } else {
            self.mesh_failures = self.mesh_failures.saturating_add(1);
        }
        if !accepted {
            self.stale_mesh_results = self.stale_mesh_results.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_qa_distinguishes_work_from_accepted_meshes_and_complete_ibl_batches() {
        let mut q = ResourceQa::default();
        q.ibl_write_returned(262_144);
        assert_eq!(q.ibl_batches, 0);
        assert_eq!(q.ibl_key, None);
        for bytes in [65_536, 16_384, 4096, 1024, 256] {
            q.ibl_write_returned(bytes);
        }
        let key = IblQaKey {
            lighting: LightingPreset::FashionSoftbox,
            local_revision: None,
            rotation_bits: 0,
            exposure_bits: 0,
        };
        q.ibl_batch_returned(key);
        assert_eq!((q.ibl_write_returns, q.ibl_bytes, q.ibl_batches), (6, 349_440, 1));
        assert_eq!(q.ibl_key, Some(key));
        q.mesh_result(true, true);
        q.mesh_result(true, false);
        q.mesh_result(false, true);
        q.mesh_result(false, false);
        assert_eq!(q.paired_mesh_uploads, 2);
        assert_eq!(q.accepted_mesh_uploads, 1);
        assert_eq!(q.mesh_failures, 2);
        assert_eq!(q.stale_mesh_results, 2);
    }
}
