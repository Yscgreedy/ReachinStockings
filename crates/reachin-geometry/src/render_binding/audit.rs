use glam::Vec3;
use reachin_body::BodySource;
use reachin_core::{
    Recipe,
    dynamics::{
        DecoupledDynamicsReport, DecoupledMotionScenario, DecoupledScenarioReport,
        DynamicConfig, RenderBudgetTransferMetrics, RenderFallbackMetrics, SurfaceContactSummary,
    },
};
use sha2::{Digest, Sha256};

use super::RenderSurfaceBinding;
use crate::{
    GeneratedMesh,
    conformal_clearance::BodySurface,
    dynamics::{LocalDynamicSolver, PhysicalFrameSnapshot, SEQUENCE_DURATION_SEC},
    generate_stocking_assets_with_provenance,
};

fn render_surface_contact(
    render_mesh: &GeneratedMesh,
    binding: &RenderSurfaceBinding,
    free_mask: &[bool],
    body_surface: &BodySurface,
) -> SurfaceContactSummary {
    let coarse_tris = binding.physical_indices.as_chunks::<3>().0;
    let mut summary = SurfaceContactSummary::default();
    for (tri, ref_tri) in render_mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(&binding.reference_triangles)
    {
        let parent = coarse_tris[ref_tri.source_triangle as usize];
        let free_count = parent.iter().filter(|&&i| free_mask[i as usize]).count();
        let group = match free_count {
            0 => &mut summary.pinned,
            3 => &mut summary.active_band,
            _ => &mut summary.transition,
        };
        group.triangles += 1;
        let pts = tri.map(|i| Vec3::from_array(render_mesh.vertices[i as usize].position));
        group.body_surface_contacts += usize::from(body_surface.intersects_triangle(pts));
    }
    summary
}

fn merge_peak_contacts(dst: &mut SurfaceContactSummary, src: SurfaceContactSummary) {
    dst.active_band.triangles = dst.active_band.triangles.max(src.active_band.triangles);
    dst.active_band.body_surface_contacts = dst
        .active_band
        .body_surface_contacts
        .max(src.active_band.body_surface_contacts);
    dst.transition.triangles = dst.transition.triangles.max(src.transition.triangles);
    dst.transition.body_surface_contacts = dst
        .transition
        .body_surface_contacts
        .max(src.transition.body_surface_contacts);
    dst.pinned.triangles = dst.pinned.triangles.max(src.pinned.triangles);
    dst.pinned.body_surface_contacts = dst
        .pinned
        .body_surface_contacts
        .max(src.pinned.body_surface_contacts);
}

fn digest_sequence(digests: &[String]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"reachin-physical-sequence-v1\0");
    for d in digests {
        hasher.update(d.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct EffectiveFramePositions {
    binding: usize,
    positions: Vec<[f32; 3]>,
}

#[derive(Default)]
struct DisplacementSamples {
    count: usize,
    max_mm: f32,
    sum_squared_mm: f64,
}

impl DisplacementSamples {
    fn add(&mut self, a: [f32; 3], b: [f32; 3]) {
        let mm = Vec3::from_array(a).distance(Vec3::from_array(b)) * 1000.0;
        self.count += 1;
        self.max_mm = self.max_mm.max(mm);
        self.sum_squared_mm += f64::from(mm).powi(2);
    }

    fn compare(
        &mut self,
        a: &EffectiveFramePositions,
        b: &EffectiveFramePositions,
        matches: &BindingMatches,
    ) -> Result<(), String> {
        if a.binding == b.binding {
            if a.positions.len() != b.positions.len() {
                return Err("effective render topology has different vertex counts".into());
            }
            for (&p, &q) in a.positions.iter().zip(&b.positions) {
                self.add(p, q);
            }
        } else {
            for &(i, j) in &matches[a.binding][b.binding] {
                let (&p, &q) = a.positions.get(i as usize).zip(b.positions.get(j as usize))
                    .ok_or("render correspondence exceeds the effective topology")?;
                self.add(p, q);
            }
        }
        Ok(())
    }

    fn rms_mm(&self) -> f32 {
        if self.count == 0 {
            0.0
        } else {
            (self.sum_squared_mm / self.count as f64).sqrt() as f32
        }
    }
}

type BindingMatches = Vec<Vec<Vec<(u32, u32)>>>;

pub(super) fn audit_render_budgets(
    bindings: &[RenderSurfaceBinding],
    physical_rest: &GeneratedMesh,
    frames: &[PhysicalFrameSnapshot],
    keyframe_surfaces: &[Option<BodySurface>],
) -> Result<Vec<RenderBudgetTransferMetrics>, String> {
    if bindings.first().is_none_or(|b| !b.is_same_mesh_path())
        || frames.len() != keyframe_surfaces.len()
    {
        return Err("render audit requires a 1x binding and a surface slot for each frame".into());
    }
    let matches: BindingMatches = bindings
        .iter()
        .enumerate()
        .map(|(i, a)| {
            bindings
                .iter()
                .enumerate()
                .map(|(j, b)| {
                    if i == j { Vec::new() } else { a.matched_vertex_pairs(b) }
                })
                .collect()
        })
        .collect();

    let mut reports = Vec::with_capacity(bindings.len());
    let mut previous_budget: Option<Vec<EffectiveFramePositions>> = None;
    for (bi, binding) in bindings.iter().enumerate() {
        let mut out_mesh = binding.rest_template().clone();
        let mut all_positions: Vec<EffectiveFramePositions> = Vec::with_capacity(frames.len());
        let mut transfer_sum_ms = 0.0_f64;
        let mut transfer_max_ms = 0.0_f64;
        let mut max_offset_mm = 0.0_f32;
        let mut max_seam_gap_mm = 0.0_f32;
        let mut worst_pen_mm = 0.0_f32;
        let mut adjacent = DisplacementSamples::default();
        let mut cross_budget = DisplacementSamples::default();
        let mut adjacent_topology_switches = 0;
        let mut degenerate_faces = 0;
        let mut folded_faces = 0;
        let mut warnings = Vec::new();
        let mut peak_contacts = SurfaceContactSummary::default();
        let mut contact_sampled_frames = 0;
        let mut fallback: Option<RenderFallbackMetrics> = None;

        for (fi, (frame, surface)) in frames.iter().zip(keyframe_surfaces).enumerate() {
            let transferred = binding
                .transfer_frame_with_fallback(frame, physical_rest, &mut out_mesh)
                .map_err(|e| format!("transfer at frame {fi}, level {bi}: {e}"))?;
            let diag = transferred.diagnostics;
            let effective = if diag.fallback_to_same_mesh { 0 } else { bi };
            let effective_binding = &bindings[effective];
            transfer_sum_ms += transferred.transfer_time_ms;
            transfer_max_ms = transfer_max_ms.max(transferred.transfer_time_ms);
            let seam_gap_mm = if diag.fallback_to_same_mesh {
                effective_binding.measure_seam_gap_mm(&out_mesh)
            } else {
                diag.max_seam_gap_mm
            };
            max_seam_gap_mm = max_seam_gap_mm.max(seam_gap_mm);
            degenerate_faces += diag.degenerate_physical_faces;
            folded_faces += diag.folded_render_faces;
            for w in diag.warnings {
                if warnings.len() < 8 && !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
            for &p in &frame.penetrations_m {
                worst_pen_mm = worst_pen_mm.max(p * 1000.0);
            }
            if !effective_binding.is_same_mesh_path() {
                let coarse_tris = effective_binding.physical_indices.as_chunks::<3>().0;
                for (v, b) in out_mesh.vertices.iter().zip(effective_binding.bindings()) {
                    let tri = coarse_tris[b.source_triangle as usize];
                    let w = b.barycentric;
                    let expected = Vec3::from_array(frame.positions[tri[0] as usize]) * w[0]
                        + Vec3::from_array(frame.positions[tri[1] as usize]) * w[1]
                        + Vec3::from_array(frame.positions[tri[2] as usize]) * w[2];
                    let actual = Vec3::from_array(v.position);
                    max_offset_mm = max_offset_mm.max(actual.distance(expected) * 1000.0);
                }
            }

            let current = EffectiveFramePositions {
                binding: effective,
                positions: out_mesh.vertices.iter().map(|v| v.position).collect(),
            };
            if let Some(previous) = all_positions.last() {
                adjacent_topology_switches += usize::from(previous.binding != effective);
                adjacent.compare(previous, &current, &matches)?;
            }
            if let Some(previous) = &previous_budget {
                cross_budget.compare(&previous[fi], &current, &matches)?;
            }
            all_positions.push(current);

            if diag.fallback_to_same_mesh {
                let details = fallback.get_or_insert_with(|| RenderFallbackMetrics {
                    frames: 0,
                    render_vertices: out_mesh.vertex_count(),
                    render_triangles: out_mesh.tri_count(),
                    contact_sampled_frames: 0,
                    peak_render_surface_contacts: SurfaceContactSummary::default(),
                });
                details.frames += 1;
                if let Some(surface) = surface {
                    details.contact_sampled_frames += 1;
                    merge_peak_contacts(
                        &mut details.peak_render_surface_contacts,
                        render_surface_contact(&out_mesh, effective_binding, &frame.free_mask, surface),
                    );
                }
            } else if let Some(surface) = surface {
                contact_sampled_frames += 1;
                merge_peak_contacts(
                    &mut peak_contacts,
                    render_surface_contact(&out_mesh, effective_binding, &frame.free_mask, surface),
                );
            }
        }
        previous_budget = Some(all_positions);

        let scale = 1u32 << (2 * bi);
        reports.push(RenderBudgetTransferMetrics {
            budget_label: format!("{scale}x"),
            subdivision_levels: bi as u8,
            same_mesh_path: binding.is_same_mesh_path(),
            render_vertices: binding.rest_template().vertex_count(),
            render_triangles: binding.rest_template().tri_count(),
            binding_time_ms: binding.binding_time_ms(),
            mean_transfer_time_ms: transfer_sum_ms / frames.len().max(1) as f64,
            max_transfer_time_ms: transfer_max_ms,
            binding_memory_bytes: binding.memory_bytes(),
            max_offset_from_physical_mm: max_offset_mm,
            max_matched_budget_diff_mm: cross_budget.max_mm,
            matched_budget_samples: cross_budget.count,
            max_seam_gap_mm,
            worst_physical_penetration_mm: worst_pen_mm,
            peak_render_surface_contacts: peak_contacts,
            contact_sampled_frames,
            max_adjacent_frame_displacement_mm: adjacent.max_mm,
            rms_adjacent_frame_displacement_mm: adjacent.rms_mm(),
            adjacent_frame_samples: adjacent.count,
            adjacent_topology_switches,
            degenerate_physical_faces: degenerate_faces,
            folded_render_faces: folded_faces,
            toe_bridge_protected_vertices: binding.toe_bridge_protected_vertices,
            seam_protected_vertices: binding.seam_protected_vertices,
            fallback_triggered: fallback.is_some(),
            fallback,
            warnings,
        });
    }

    Ok(reports)
}

/// Run the #114 decoupled dynamics verification across all four motion regimes
/// (`stationary`, `knee_flex`, `crossed_leg`, `ankle_flex`) and render budgets
/// (`1x`, `4x`, `16x` up to `max_level`).
pub fn run_decoupled_dynamics_audit(
    recipe: &Recipe,
    preset_label: &str,
    dt_sec: f32,
    max_level: u8,
) -> Result<DecoupledDynamicsReport, String> {
    if !dt_sec.is_finite() || !(1.0 / 960.0..=1.0 / 15.0).contains(&dt_sec) {
        return Err("dt must be finite and within [1/960, 1/15] seconds".into());
    }
    if max_level > 2 {
        return Err("max-level must be 0, 1 or 2".into());
    }
    let body = BodySource::from_recipe(recipe)?.load()?;
    let skeleton = body.skeleton().clone();
    let (assets, provenance) = generate_stocking_assets_with_provenance(recipe, body.as_ref());
    if assets.lod0.indices.is_empty() {
        return Err("No garment triangles generated for decoupled dynamics audit".into());
    }
    let base_cfg = recipe.industrial.dynamics.unwrap_or_default();
    let mut scenarios = Vec::with_capacity(DecoupledMotionScenario::ALL.len());

    for scenario in DecoupledMotionScenario::ALL {
        let cfg = DynamicConfig {
            enabled: true,
            region: scenario.region(),
            ..base_cfg
        };
        let mut bindings = Vec::with_capacity((max_level + 1) as usize);
        for level in 0..=max_level {
            let b = RenderSurfaceBinding::bind_subdivision(
                &assets.lod0,
                level,
                Some(&provenance.lod0_toe_cap_faces),
                None,
            )
            .map_err(|e| format!("bind level {level}: {e}"))?;
            bindings.push(b);
        }

        // Pass 1: run the canonical physical solver once, capture immutable
        // snapshots (and keyframe posed body surfaces), and transfer every
        // render budget 0..=max_level over those exact immutable frames.
        let mut solver = LocalDynamicSolver::new(&assets, &skeleton, recipe, cfg);
        let mut ref_digests = Vec::new();
        let mut ref_frames = Vec::new();
        let mut keyframe_surfaces: Vec<Option<BodySurface>> = Vec::new();
        let keyframe_times = [0.20_f32, 0.90_f32, 1.15_f32, SEQUENCE_DURATION_SEC];
        let mut captured_kf = [false; 4];
        while solver.time_sec() < SEQUENCE_DURATION_SEC {
            solver.step_scenario(dt_sec, scenario);
            let frame = solver.capture_physical_frame(&assets.lod0)?;
            ref_digests.push(frame.state_digest_sha256.clone());
            ref_frames.push(frame);
            let mut surface = None;
            for (ki, &kf_t) in keyframe_times.iter().enumerate() {
                if !captured_kf[ki]
                    && solver.time_sec()
                        >= kf_t - if kf_t == SEQUENCE_DURATION_SEC { 0.0 } else { 0.5 * dt_sec }
                {
                    captured_kf[ki] = true;
                    surface = solver.posed_body_surface();
                }
            }
            keyframe_surfaces.push(surface);
        }
        let reference_digest = digest_sequence(&ref_digests);
        let reference_substeps = solver.total_substeps();
        let budget_frames_count = ref_frames.len();

        let budget_reports =
            audit_render_budgets(&bindings, &assets.lod0, &ref_frames, &keyframe_surfaces)?;

        // Pass 2: independent mid-sequence budget switching run (0 -> 1 -> max -> 1 -> 0)
        // proving the physical trajectory & total substeps remain bit-identical.
        let mut switch_solver = LocalDynamicSolver::new(&assets, &skeleton, recipe, cfg);
        let mut switch_digests = Vec::new();
        let mut switch_scratches: Vec<GeneratedMesh> =
            bindings.iter().map(|b| b.rest_template().clone()).collect();
        let mut frame_i = 0usize;
        while switch_solver.time_sec() < SEQUENCE_DURATION_SEC {
            switch_solver.step_scenario(dt_sec, scenario);
            let frame = switch_solver.capture_physical_frame(&assets.lod0)?;
            switch_digests.push(frame.state_digest_sha256.clone());
            let last = bindings.len() - 1;
            let phase = (frame_i / 4) % (2 * last).max(1);
            let active = last - last.abs_diff(phase);
            bindings[active]
                .transfer_frame_with_fallback(&frame, &assets.lod0, &mut switch_scratches[active])
                .map_err(|e| format!("switch transfer at frame {frame_i}, level {active}: {e}"))?;
            frame_i += 1;
        }
        let switch_digest = digest_sequence(&switch_digests);
        let switch_ok = switch_digest == reference_digest
            && switch_solver.total_substeps() == reference_substeps;

        scenarios.push(DecoupledScenarioReport {
            scenario,
            frames: budget_frames_count,
            dt_sec,
            total_substeps: reference_substeps,
            physical_vertices: assets.lod0.vertices.len(),
            physical_triangles: assets.lod0.tri_count(),
            physical_trajectory_sha256: reference_digest,
            trajectory_invariant_across_budgets: switch_ok,
            timestep_invariant_across_budgets: switch_solver.total_substeps() == reference_substeps,
            mid_sequence_switch_invariant: switch_ok,
            budgets: budget_reports,
        });
    }

    Ok(DecoupledDynamicsReport {
        version: 1,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        preset: preset_label.to_owned(),
        scenarios,
        limits: vec![
            "Physical simulation runs on the canonical LOD0 cloth mesh; higher render budgets consume immutable PhysicalFrameSnapshot outputs one-way.".into(),
            "Local knee/ankle band is dynamically simulated; remaining vertices are kinematically pinned to LBS.".into(),
            "Render surface contacts are sampled against the posed BodySurface at the four sequence keyframes (extend, flex_peak, hold_end, return_end).".into(),
            "Timing and memory metrics reflect Rust CPU binding structures and transfer loops, excluding GPU upload and shader execution.".into(),
            "Counts and contacts for fallback frames describe the actual 1x topology separately. Adjacent and cross-budget displacement compare identical vertices or exact dyadic matches across effective topologies; sample counts describe this coverage.".into(),
            "CrossedLeg exercises deep knee flexion at default substeps; physical penetration and surface contacts originate in the coarse physical solver and are reported rather than masked by render transfer.".into(),
        ],
    })
}

