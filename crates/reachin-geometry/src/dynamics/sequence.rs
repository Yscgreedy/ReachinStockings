//! Validation sequence runner, refinement comparison, and experiment suite.

use std::time::Instant;

use glam::Vec3;
use reachin_body::Skeleton;
use reachin_core::{
    Recipe,
    dynamics::{
        DynamicConfig, DynamicExperimentReport, DynamicRegion, DynamicRunMetrics,
        HistoryComparison, MarkerSample, MotionPhase, RefinementMetrics,
    },
};

use super::{Loading, LocalDynamicSolver, SEQUENCE_DURATION_SEC};
use crate::{GeneratedMesh, StockingAssetSet};

/// Output captured from a single validation sequence run.
pub struct SequenceRunOutput {
    pub metrics: DynamicRunMetrics,
    pub markers: Vec<MarkerSample>,
    pub keyframes_stocking: Vec<(String, GeneratedMesh)>,
    pub flex_peak_body: GeneratedMesh,
    pub flex_peak_kinematic: GeneratedMesh,
}

/// Run the full `extend -> flex -> hold -> return` sequence for `config`.
pub fn run_sequence(
    assets: &StockingAssetSet,
    skeleton: &Skeleton,
    recipe: &Recipe,
    config: DynamicConfig,
    label: &str,
    dt_sec: f32,
    capture_meshes: bool,
) -> SequenceRunOutput {
    let solver = LocalDynamicSolver::new(assets, skeleton, recipe, config);
    run_prepared_sequence(
        assets,
        solver,
        label,
        dt_sec,
        capture_meshes,
        Loading::Direct,
        |_, _| {},
    )
}

pub(super) fn run_prepared_sequence(
    assets: &StockingAssetSet,
    mut solver: LocalDynamicSolver,
    label: &str,
    dt_sec: f32,
    capture_meshes: bool,
    loading: Loading,
    mut observe: impl FnMut(&str, &LocalDynamicSolver),
) -> SequenceRunOutput {
    let config = solver.config;
    let mut total_frames = 0;
    let mut markers = Vec::new();
    let mut keyframes = Vec::new();
    let mut keyframes_stocking = Vec::new();
    let mut peak_max_slip_mm = 0.0_f32;
    let mut peak_compression_wrinkle_mm = 0.0_f32;
    let mut worst_penetration_mm = 0.0_f32;

    let targets = [
        ("extend", 0.20_f32),
        ("flex_peak", 0.90_f32),
        ("hold_end", 1.15_f32),
        ("return_end", SEQUENCE_DURATION_SEC),
    ];
    let mut captured = [false; 4];

    let mut flex_peak_body = assets.body_preview.clone();
    let mut flex_peak_kinematic = assets.lod0.clone();

    let start = Instant::now();
    while solver.time_sec < f64::from(SEQUENCE_DURATION_SEC) {
        total_frames += 1;
        let phase = solver.step_loading(dt_sec, loading);
        let sample_markers = solver.sample_markers(solver.time_sec(), phase);
        for m in &sample_markers {
            peak_max_slip_mm = peak_max_slip_mm.max(m.slip_mm);
        }
        markers.extend(sample_markers);

        let cur = solver.summarize("frame", phase);
        peak_compression_wrinkle_mm =
            peak_compression_wrinkle_mm.max(cur.compression_wrinkle_max_mm);
        worst_penetration_mm = worst_penetration_mm.max(1000. * solver.step_penetration);

        for (i, &(kf_label, kf_t)) in targets.iter().enumerate() {
            if !captured[i]
                && solver.time_sec()
                    >= kf_t
                        - if kf_t == SEQUENCE_DURATION_SEC {
                            0.
                        } else {
                            0.5 * dt_sec
                        }
            {
                captured[i] = true;
                observe(kf_label, &solver);
                let mut keyframe = solver.summarize(kf_label, phase);
                keyframe.surface_contact = solver.surface_contact(&assets.lod0);
                keyframes.push(keyframe);
                if capture_meshes {
                    let mut mesh = assets.lod0.clone();
                    solver.write_posed_mesh(&mut mesh);
                    keyframes_stocking.push((kf_label.to_owned(), mesh));
                    if kf_label == "flex_peak" {
                        flex_peak_body = solver.posed_body_mesh();
                        let mut kin = assets.lod0.clone();
                        solver.write_kinematic_mesh(&mut kin);
                        flex_peak_kinematic = kin;
                    }
                }
            }
        }
    }
    let wall_time_ms = start.elapsed().as_secs_f64() * 1000.0;

    let mut return_residual_mean_mm = 0.0_f32;
    let mut return_residual_max_mm = 0.0_f32;
    let mut free_n = 0usize;
    for n in &solver.nodes {
        if n.free {
            let d = n.pos.distance(n.kin_pos) * 1000.0;
            return_residual_mean_mm += d;
            return_residual_max_mm = return_residual_max_mm.max(d);
            free_n += 1;
        }
    }
    if free_n > 0 {
        return_residual_mean_mm /= free_n as f32;
    }

    let last_markers = solver.sample_markers(solver.time_sec(), MotionPhase::Return);
    let return_marker_slip_mean_mm = if last_markers.is_empty() {
        0.0
    } else {
        last_markers.iter().map(|m| m.slip_mm).sum::<f32>() / last_markers.len() as f32
    };

    let metrics = DynamicRunMetrics {
        label: label.to_owned(),
        region: config.region,
        enabled: config.enabled,
        friction: config.friction,
        hysteresis: config.hysteresis,
        damping: config.damping,
        dt_sec,
        substeps: config.substeps,
        total_substeps: solver.total_substeps,
        iterations: config.iterations,
        total_vertices: assets.lod0.vertices.len(),
        active_free_vertices: solver.active_free_vertices(),
        stretch_edges: solver.stretch_edge_count(),
        bending_edges: solver.bending_edge_count(),
        collider_triangles: solver.collider_triangle_count(),
        frames: total_frames,
        wall_time_ms,
        ms_per_frame: wall_time_ms / total_frames.max(1) as f64,
        peak_max_slip_mm,
        peak_compression_wrinkle_mm,
        worst_penetration_mm,
        return_residual_mean_mm,
        return_residual_max_mm,
        return_marker_slip_mean_mm,
        keyframes,
    };

    SequenceRunOutput {
        metrics,
        markers,
        keyframes_stocking,
        flex_peak_body,
        flex_peak_kinematic,
    }
}

// Compare the same marker at the same 120 Hz observation times on every grid.
// Changing output frequency without halving the actual integration step is not refinement.
pub(super) fn compare_refinement(
    coarse: &SequenceRunOutput,
    fine: &SequenceRunOutput,
) -> Option<RefinementMetrics> {
    let a = &coarse.metrics;
    let b = &fine.metrics;
    if b.total_substeps != 2 * a.total_substeps || a.frames < 240 || b.frames != 2 * a.frames {
        return None;
    }
    let count = coarse.markers.len() / a.frames;
    if count == 0 || fine.markers.len() != count * b.frames {
        return None;
    }
    let mut squared = 0_f64;
    let mut samples = 0;
    for frame in 1..=240 {
        let i = (frame * a.frames / 240 - 1) * count;
        let j = (frame * b.frames / 240 - 1) * count;
        for (x, y) in coarse.markers[i..i + count]
            .iter()
            .zip(&fine.markers[j..j + count])
        {
            if x.name != y.name || (x.time_sec - y.time_sec).abs() > 1e-6 {
                return None;
            }
            let delta = Vec3::from_array(x.fabric_pos) - Vec3::from_array(y.fabric_pos);
            squared += f64::from(delta.length_squared());
            samples += 1;
        }
    }
    Some(RefinementMetrics {
        coarse_hz: a.total_substeps / 2,
        fine_hz: b.total_substeps / 2,
        marker_samples: samples,
        trajectory_rms_mm: 1000. * (squared / samples as f64).sqrt() as f32,
        peak_slip_delta_mm: (a.peak_max_slip_mm - b.peak_max_slip_mm).abs(),
        wrinkle_delta_mm: (a.peak_compression_wrinkle_mm - b.peak_compression_wrinkle_mm).abs(),
        return_residual_delta_mm: (a.return_residual_mean_mm - b.return_residual_mean_mm).abs(),
    })
}

pub(super) struct HistoryField {
    pub(super) label: String,
    pub(super) time_sec: f32,
    pub(super) positions: Vec<Vec3>,
    pub(super) lifts: Vec<f32>,
}

impl HistoryField {
    pub(super) fn capture(label: &str, solver: &LocalDynamicSolver) -> Self {
        Self {
            label: label.into(),
            time_sec: solver.time_sec(),
            positions: solver
                .nodes
                .iter()
                .filter(|n| n.free)
                .map(|n| n.pos)
                .collect(),
            lifts: solver.compression_lifts().collect(),
        }
    }

    pub(super) fn subtract(mut self, other: &Self) -> Self {
        assert_eq!(self.label, other.label);
        assert!((self.time_sec - other.time_sec).abs() < 1e-6);
        assert_eq!(self.positions.len(), other.positions.len());
        assert_eq!(self.lifts.len(), other.lifts.len());
        for (p, q) in self.positions.iter_mut().zip(&other.positions) {
            *p -= *q;
        }
        for (x, y) in self.lifts.iter_mut().zip(&other.lifts) {
            *x -= *y;
        }
        self
    }

    pub(super) fn position_rms(&self) -> f32 {
        let sum: f64 = self
            .positions
            .iter()
            .map(|p| f64::from(p.length_squared()))
            .sum();
        1000. * (sum / self.positions.len() as f64).sqrt() as f32
    }

    pub(super) fn wrinkle_rms(&self) -> Option<f32> {
        let sum: f64 = self.lifts.iter().map(|x| f64::from(*x).powi(2)).sum();
        (!self.lifts.is_empty()).then(|| 1000. * (sum / self.lifts.len() as f64).sqrt() as f32)
    }

    pub(super) fn compare(self, coarse: &Self, alternative: &str) -> HistoryComparison {
        let position_rms_mm = self.position_rms();
        let wrinkle_rms_mm = self.wrinkle_rms();
        let change = self.subtract(coarse);
        HistoryComparison {
            alternative: alternative.into(),
            keyframe: change.label.clone(),
            time_sec: change.time_sec,
            coarse_hz: 480,
            fine_hz: 960,
            free_nodes: change.positions.len(),
            compression_nodes: change.lifts.len(),
            position_rms_mm,
            position_refinement_rms_mm: change.position_rms(),
            wrinkle_rms_mm,
            wrinkle_refinement_rms_mm: change.wrinkle_rms(),
        }
    }
}

/// Run the full baseline + ablation + timestep sweep report for Issue #24.
pub fn run_experiment_suite(
    assets: &StockingAssetSet,
    skeleton: &Skeleton,
    recipe: &Recipe,
    preset: &str,
    region: DynamicRegion,
    base_dt_sec: f32,
    run_ablation: bool,
) -> Result<(DynamicExperimentReport, SequenceRunOutput), String> {
    let base_cfg = recipe.industrial.dynamics.unwrap_or(DynamicConfig {
        enabled: true,
        region,
        ..DynamicConfig::default()
    });

    let primary_cfg = DynamicConfig {
        enabled: true,
        region,
        ..base_cfg
    };
    let solver = LocalDynamicSolver::new(assets, skeleton, recipe, primary_cfg);
    if solver.active_free_vertices() == 0 {
        return Err(format!(
            "The {} region has no free garment vertices; choose a covered region or a longer cut",
            region.label()
        ));
    }

    let mut baseline_cfg = base_cfg;
    baseline_cfg.enabled = false;
    baseline_cfg.region = region;
    let baseline = run_sequence(
        assets,
        skeleton,
        recipe,
        baseline_cfg,
        "kinematic_baseline",
        base_dt_sec,
        false,
    )
    .metrics;

    let primary_out = run_prepared_sequence(
        assets,
        solver,
        "default_dynamic",
        base_dt_sec,
        true,
        Loading::Direct,
        |_, _| {},
    );

    let mut ablations = Vec::new();
    let mut timestep_sweep = Vec::new();
    let mut refinement = Vec::new();
    let mut history_comparison = Vec::new();
    let mut history_runs = Vec::new();
    if run_ablation {
        for (label, friction, hysteresis, damping) in [
            ("low_friction", 0.05, true, 0.02),
            ("high_friction", 0.65, true, 0.02),
            ("elastic_no_hysteresis", 0.05, false, 0.02),
            ("undamped_low_friction", 0.05, true, 0.0),
        ] {
            let mut cfg = primary_cfg;
            cfg.friction = friction;
            cfg.hysteresis = hysteresis;
            cfg.damping = damping;
            ablations.push(
                run_sequence(assets, skeleton, recipe, cfg, label, base_dt_sec, false).metrics,
            );
        }
        let mut previous = None;
        let mut coarse_fields = [Vec::new(), Vec::new()];
        for (label, dt) in [
            ("dt_1_60s", 1.0 / 60.0),
            ("dt_1_120s", 1.0 / 120.0),
            ("dt_1_240s", 1.0 / 240.0),
            ("dt_1_480s", 1.0 / 480.0),
            ("dt_1_960s", 1.0 / 960.0),
        ] {
            let run = if dt <= 1. / 480. {
                // At both rates even the maximum configured substeps give one step/frame.
                let sample = |name: &str, loading| {
                    let mut fields = Vec::new();
                    let solver = LocalDynamicSolver::new(assets, skeleton, recipe, primary_cfg);
                    let out = run_prepared_sequence(
                        assets,
                        solver,
                        name,
                        dt,
                        false,
                        loading,
                        |key, solver| fields.push(HistoryField::capture(key, solver)),
                    );
                    (out, fields)
                };
                let (direct, reference) = sample(label, Loading::Direct);
                for ((name, loading), coarse) in [
                    ("reload", Loading::Reload),
                    ("stationary", Loading::Stationary),
                ]
                .into_iter()
                .zip(&mut coarse_fields)
                {
                    let (alternative, fields) = sample(&format!("{name}_{label}"), loading);
                    history_runs.push(alternative.metrics);
                    // The stationary control only shares the two straight poses.
                    let differences = fields
                        .into_iter()
                        .zip(&reference)
                        .filter(|(a, _)| {
                            loading != Loading::Stationary
                                || matches!(a.label.as_str(), "extend" | "return_end")
                        })
                        .map(|(a, b)| a.subtract(b));
                    if dt == 1. / 480. {
                        coarse.extend(differences);
                    } else {
                        history_comparison.extend(
                            differences.zip(coarse).map(|(fine, c)| fine.compare(c, name)),
                        );
                    }
                }
                direct
            } else {
                run_sequence(assets, skeleton, recipe, primary_cfg, label, dt, false)
            };
            if let Some(coarse) = previous.as_ref()
                && let Some(delta) = compare_refinement(coarse, &run)
            {
                refinement.push(delta);
            }
            if let Some(coarse) = previous.replace(run) {
                timestep_sweep.push(coarse.metrics);
            }
        }
        if let Some(last) = previous {
            timestep_sweep.push(last.metrics);
        }
    }

    let report = DynamicExperimentReport {
        version: 1,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        cpu_threads: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        preset: preset.to_owned(),
        region,
        baseline,
        primary: primary_out.metrics.clone(),
        ablations,
        timestep_sweep,
        refinement,
        history_comparison,
        history_runs,
        limits: vec![
            "Implicit vertex block descent. Refinement compares matched marker positions at 120 Hz.".into(),
            "Local knee/ankle band only; rest of garment is kinematically pinned to LBS.".into(),
            "Uses nominal friction, bending, and damping defaults until #19 target-hosiery dynamic calibration.".into(),
            "Primitive contact is limited to bundled outward closed body meshes. Other body inputs use vertex contact only.".into(),
            "Reported penetration depth uses free vertices and the 1.4 mm contact envelope.".into(),
            "Keyframe surface contacts count triangles touching or crossing the posed body; this does not measure depth, enclosed triangles, between-frame tunneling, or cloth self-collision.".into(),
            "Static exports remain unchanged when dynamics are disabled.".into(),
        ],
    };

    Ok((report, primary_out))
}
