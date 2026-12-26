//! Opt-in local knee/ankle dynamic cloth configuration and experiment report types (#24).
//!
//! Parameters are nominal by default and strictly opt-in so existing recipes,
//! presets, static preview, and static export remain unchanged.

use serde::{Deserialize, Serialize};

fn default_friction() -> f32 {
    0.35
}

fn default_bending() -> f32 {
    5e-4
}

fn default_damping() -> f32 {
    0.02
}

fn default_true() -> bool {
    true
}

fn default_substeps() -> u32 {
    2
}

fn default_iterations() -> u32 {
    8
}

/// Local anatomical region solved by the dynamic VBD experiment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DynamicRegion {
    #[default]
    Knee,
    Ankle,
}

impl DynamicRegion {
    /// Active collider & simulation region bounds along normalized arc-length `s`.
    pub fn s_bounds(self) -> [f32; 2] {
        match self {
            Self::Knee => [0.34, 0.68],
            Self::Ankle => [0.06, 0.36],
        }
    }

    /// Interior bounds where welded garment vertices are free to move dynamically;
    /// vertices outside this band are kinematically pinned to LBS skinning.
    pub fn free_s_bounds(self) -> [f32; 2] {
        match self {
            Self::Knee => [0.37, 0.65],
            Self::Ankle => [0.09, 0.33],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Knee => "knee",
            Self::Ankle => "ankle",
        }
    }
}

/// Optional local VBD simulation parameters stored inside `industrial.dynamics`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DynamicConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub region: DynamicRegion,
    #[serde(default = "default_friction")]
    pub friction: f32,
    #[serde(default = "default_bending")]
    pub bending_stiffness: f32,
    #[serde(default = "default_damping")]
    pub damping: f32,
    #[serde(default = "default_true")]
    pub hysteresis: bool,
    #[serde(default = "default_substeps")]
    pub substeps: u32,
    #[serde(default = "default_iterations")]
    pub iterations: u32,
}

impl Default for DynamicConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            region: DynamicRegion::Knee,
            friction: default_friction(),
            bending_stiffness: default_bending(),
            damping: default_damping(),
            hysteresis: default_true(),
            substeps: default_substeps(),
            iterations: default_iterations(),
        }
    }
}

impl DynamicConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !self.friction.is_finite() || !(0.0..=1.5).contains(&self.friction) {
            return Err("dynamics.friction must be finite and within [0, 1.5]".into());
        }
        if !self.bending_stiffness.is_finite() || !(0.0..=0.1).contains(&self.bending_stiffness) {
            return Err("dynamics.bending_stiffness must be finite and within [0, 0.1]".into());
        }
        if !self.damping.is_finite() || !(0.0..=0.5).contains(&self.damping) {
            return Err("dynamics.damping must be finite and within [0, 0.5]".into());
        }
        if !(1..=8).contains(&self.substeps) {
            return Err("dynamics.substeps must be within [1, 8]".into());
        }
        if !(1..=32).contains(&self.iterations) {
            return Err("dynamics.iterations must be within [1, 32]".into());
        }
        Ok(())
    }
}

/// Phase of the fixed `extend -> flex -> hold -> return` validation sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionPhase {
    Extend,
    Flex,
    Hold,
    Return,
}

impl MotionPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Extend => "extend",
            Self::Flex => "flex",
            Self::Hold => "hold",
            Self::Return => "return",
        }
    }
}

/// Per-frame position and slip measurement of a fabric marker relative to skin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkerSample {
    pub name: String,
    pub time_sec: f32,
    pub phase: MotionPhase,
    pub fabric_pos: [f32; 3],
    pub skin_ref_pos: [f32; 3],
    pub slip_mm: f32,
    pub normal_lift_mm: f32,
}

/// Contact counts for one group of garment triangles at a saved pose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceTriangleCounts {
    pub triangles: usize,
    /// Triangles intersecting or touching the posed body surface, counted once each.
    pub body_surface_contacts: usize,
}

/// Static surface contacts at a keyframe, split by the solver's vertex membership.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceContactSummary {
    pub active_band: SurfaceTriangleCounts,
    pub transition: SurfaceTriangleCounts,
    pub pinned: SurfaceTriangleCounts,
}

/// Aggregated quantitative metrics captured at a sequence keyframe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyframeSummary {
    pub label: String,
    pub time_sec: f32,
    pub phase: MotionPhase,
    pub mean_slip_mm: f32,
    pub max_slip_mm: f32,
    pub compression_wrinkle_rms_mm: f32,
    pub compression_wrinkle_max_mm: f32,
    /// Maximum free-vertex penetration into the configured contact envelope.
    pub max_penetration_mm: f32,
    pub residual_deformation_mm: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_contact: Option<SurfaceContactSummary>,
}

/// Metrics produced by a single dynamic (or kinematic baseline) sequence run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DynamicRunMetrics {
    pub label: String,
    pub region: DynamicRegion,
    pub enabled: bool,
    pub friction: f32,
    pub hysteresis: bool,
    pub damping: f32,
    pub dt_sec: f32,
    /// Configured target per 60 Hz frame.
    pub substeps: u32,
    /// Actual substeps across the whole sequence, including the partial last frame.
    #[serde(default)]
    pub total_substeps: u32,
    pub iterations: u32,
    pub total_vertices: usize,
    pub active_free_vertices: usize,
    pub stretch_edges: usize,
    pub bending_edges: usize,
    pub collider_triangles: usize,
    pub frames: usize,
    pub wall_time_ms: f64,
    pub ms_per_frame: f64,
    /// Peak slip among the named markers, not all free vertices.
    pub peak_max_slip_mm: f32,
    pub peak_compression_wrinkle_mm: f32,
    pub worst_penetration_mm: f32,
    pub return_residual_mean_mm: f32,
    pub return_residual_max_mm: f32,
    pub return_marker_slip_mean_mm: f32,
    pub keyframes: Vec<KeyframeSummary>,
}

/// Differences between two integrations at identical material and motion settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefinementMetrics {
    pub coarse_hz: u32,
    pub fine_hz: u32,
    pub marker_samples: usize,
    pub trajectory_rms_mm: f32,
    pub peak_slip_delta_mm: f32,
    pub wrinkle_delta_mm: f32,
    pub return_residual_delta_mm: f32,
}

/// Alternative motion minus direct flexion, paired by welded node at the same pose.
/// Refinement measures RMS change of the difference field, not a difference of norms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryComparison {
    pub alternative: String,
    pub keyframe: String,
    pub time_sec: f32,
    pub coarse_hz: u32,
    pub fine_hz: u32,
    pub free_nodes: usize,
    pub compression_nodes: usize,
    pub position_rms_mm: f32,
    pub position_refinement_rms_mm: f32,
    pub wrinkle_rms_mm: Option<f32>,
    pub wrinkle_refinement_rms_mm: Option<f32>,
}

/// Full report emitted by `reachin-cli dynamic-experiment`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DynamicExperimentReport {
    pub version: u32,
    pub os: String,
    pub arch: String,
    pub cpu_threads: usize,
    pub preset: String,
    pub region: DynamicRegion,
    pub baseline: DynamicRunMetrics,
    pub primary: DynamicRunMetrics,
    pub ablations: Vec<DynamicRunMetrics>,
    pub timestep_sweep: Vec<DynamicRunMetrics>,
    #[serde(default)]
    pub refinement: Vec<RefinementMetrics>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history_comparison: Vec<HistoryComparison>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history_runs: Vec<DynamicRunMetrics>,
    pub limits: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::industrial::IndustrialSpec;

    #[test]
    fn dynamics_defaults_disabled_and_backwards_compatible() {
        let cfg = DynamicConfig::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.region, DynamicRegion::Knee);
        assert!(cfg.validate().is_ok());

        for raw in [
            include_str!("../../../docs/industrial-v1.json"),
            include_str!("../../../docs/tension-v1.json"),
        ] {
            let spec = IndustrialSpec::parse(raw).unwrap();
            assert!(spec.dynamics.is_none());
        }
    }

    #[test]
    fn dynamics_roundtrip_and_validation() {
        let cfg = DynamicConfig {
            enabled: true,
            region: DynamicRegion::Ankle,
            friction: 0.55,
            bending_stiffness: 1.5e-3,
            damping: 0.04,
            hysteresis: false,
            substeps: 4,
            iterations: 12,
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let back: DynamicConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cfg);
        assert!(back.validate().is_ok());

        let mut bad = cfg;
        bad.friction = 2.0;
        assert!(bad.validate().is_err());
        bad = cfg;
        bad.damping = -0.1;
        assert!(bad.validate().is_err());
        bad = cfg;
        bad.bending_stiffness = f32::NAN;
        assert!(bad.validate().is_err());
        bad = cfg;
        bad.substeps = 0;
        assert!(bad.validate().is_err());
        bad = cfg;
        bad.iterations = 64;
        assert!(bad.validate().is_err());
    }
}
