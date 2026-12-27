//! Opt-in, source-backed LOD0 dynamics. A proposal is exactly one linear
//! substep. No inner solver iteration or nonlinear animation path is certified.
use super::{
    BodySource, DecoupledMotionScenario, DynamicConfig, GeneratedMesh, LocalDynamicSolver, Recipe,
    palette_mat4s, skin_point,
};
use crate::{
    continuous_contact::{self as contact, Face, Id, Report, Surface, Verdict},
    envelope::{Envelope, Offsets, Policy, Reference},
    render_binding::PhysicalFrameSnapshot,
};
use glam::{DVec3, Vec3};
use reachin_core::{
    leg_override::LegSide,
    thickness::{Control, Receipt, Session},
};

pub mod frozen_replay;
pub mod initial_diagnostic;
pub mod initial_resample;
mod proxy;
mod response;

/// One independent stocking on the same bundled mannequin. Piece 0 is the body.
#[derive(Clone)]
pub struct Layer {
    pub piece_id: u32,
    pub side: LegSide,
    pub session: Session,
    pub policy: Policy,
    /// Distance from the original skin to the inner surface in bind pose.
    pub stand_off_m: f64,
}

#[derive(Clone)]
struct Piece {
    layer: Layer,
    solver: LocalDynamicSolver,
    rest: GeneratedMesh,
    topology: Vec<[u32; 3]>,
    source_to_node: Vec<usize>,
}

impl Piece {
    fn new(recipe: &Recipe, config: DynamicConfig, layer: Layer) -> Result<Self, String> {
        let (reference, body) = Reference::source(recipe, layer.side, None)?;
        let env = reference.build(&layer.session, layer.policy, layer.stand_off_m, None)?;
        let (chart, _, _, ids) = reference.chart();
        let mut rest = chart.clone();
        for (v, &id) in rest.vertices.iter_mut().zip(ids) {
            v.position = env.middle()[id as usize].as_vec3().to_array();
        }
        let profile = BodySource::Bundled(recipe.pose.mannequin).load()?;
        let solver = LocalDynamicSolver::build(
            &rest,
            &body,
            profile.skeleton(),
            recipe,
            config,
            Some((ids, env.offsets().body_gap_m() as f32)),
        );
        // Keep source IDs in the public witnesses. Solver indices can follow
        // a different traversal of the UV-split vertex array.
        let mut source_to_node = vec![usize::MAX; env.middle().len()];
        for (&id, &node) in ids.iter().zip(&solver.vert_to_node) {
            source_to_node[id as usize] = node;
        }
        if source_to_node.contains(&usize::MAX) {
            return Err("missing physical vertex".into());
        }
        Ok(Self {
            source_to_node,
            layer,
            solver,
            rest,
            topology: env.faces().to_vec(),
        })
    }

    fn offsets(&self) -> Offsets {
        // The policy and session have already passed Reference::build.
        Offsets::new(&self.layer.session, self.layer.policy).expect("validated layer")
    }

    fn envelope(&self) -> Result<Envelope, String> {
        let middle = self
            .source_to_node
            .iter()
            .map(|&node| self.solver.nodes[node].pos.as_dvec3())
            .collect();
        Envelope::deformed(middle, &self.topology, self.offsets())
            .map_err(|reason| format!("piece {} endpoint envelope: {reason}", self.layer.piece_id))
    }

    fn append(&self, next: &Self, faces: &mut Vec<Face>) {
        let (hard_m, activation_m) = radii(self.offsets(), next.offsets());
        for (i, &ids) in self.topology.iter().enumerate() {
            let positions = |p: &Self| {
                ids.map(|id| p.solver.nodes[p.source_to_node[id as usize]].pos.as_dvec3())
            };
            faces.push(Face {
                id: Id {
                    piece_id: self.layer.piece_id,
                    primitive_id: i as u32,
                },
                physical_vertex_id: ids,
                surface: Surface::Cloth,
                start: positions(self),
                end: positions(next),
                hard_m,
                activation_m,
            });
        }
    }
}

// The session is held fixed during prediction. A discrete control is applied
// at the accepted endpoint only. Cover both states, including unloading.
// Unknown contact side uses the larger half. Cloth-cloth extra air gap is zero.
fn radii(a: Offsets, b: Offsets) -> (f64, f64) {
    (
        a.inner_m.max(a.outer_m).max(b.inner_m).max(b.outer_m),
        a.soft_inner_m
            .max(a.soft_outer_m)
            .max(b.soft_inner_m)
            .max(b.soft_outer_m),
    )
}

pub struct GuardedSolver {
    pieces: Vec<Piece>,
    proxy: proxy::Proxy,
    initial: Vec<Piece>,
}

#[derive(Debug)]
pub struct Outcome {
    /// Zero on rejection. Never consume the unadvanced remainder implicitly.
    pub advanced_sec: f64,
    pub attempts: Vec<Verdict>,
    pub report: Report,
}

/// Bounded endpoint repair for an accepted body-contact response.
#[derive(Debug)]
pub struct BodyContactCorrection {
    /// Number of correction passes before the full scene was certified.
    pub passes: usize,
    /// Largest actual node correction relative to the original proposal.
    pub max_displacement_m: f64,
}

#[derive(Debug)]
pub struct BodyContactOutcome {
    /// The final certified (or rejected) step. `step.attempts` records the
    /// uncorrected trial at each duration, not the additional rechecks.
    pub step: Outcome,
    /// Absent when no repaired endpoint was committed.
    pub correction: Option<BodyContactCorrection>,
}

impl GuardedSolver {
    /// Complete open-toe source charts only. No fallback to coordinate welding.
    /// Body repair is opt-in via a displacement budget (zero disables it).
    pub fn new(
        recipe: &Recipe,
        config: DynamicConfig,
        mut layers: Vec<Layer>,
        repair_limit_m: f64,
    ) -> Result<Self, String> {
        config.validate()?;
        layers.sort_by_key(|l| l.piece_id);
        if layers.is_empty()
            || layers[0].piece_id == 0
            || layers.windows(2).any(|p| p[0].piece_id == p[1].piece_id)
        {
            return Err("missing or duplicate cloth identity".into());
        }
        let pieces = layers
            .into_iter()
            .map(|l| Piece::new(recipe, config, l))
            .collect::<Result<Vec<_>, _>>()?;
        let proxy = proxy::Proxy::build(&pieces[0].solver.body_template, repair_limit_m)?;
        let scene = Self {
            initial: pieces.clone(),
            pieces,
            proxy,
        };
        scene.check_initial(&scene.pieces)?;
        Ok(scene)
    }

    fn check_initial(&self, pieces: &[Piece]) -> Result<(), String> {
        let r = self.sweep(pieces, pieces)?;
        if r.verdict != Verdict::CertifiedClear {
            let first = r
                .candidates
                .iter()
                .find(|c| c.verdict != Verdict::CertifiedClear);
            return Err(format!(
                "infeasible initial scene {:?}, first blocker {first:?}",
                r.verdict
            ));
        }
        Ok(())
    }

    fn sweep(&self, old: &[Piece], new: &[Piece]) -> Result<Report, String> {
        let air = old.iter().map(|p| p.layer.policy.air_m).fold(0., f64::max);
        let mut faces = self.proxy.faces(&old[0].solver, &new[0].solver, air)?;
        for (p, q) in old.iter().zip(new) {
            p.append(q, &mut faces);
        }
        let mut report = contact::certify_scene(&faces, true);
        if report.verdict == Verdict::CertifiedClear {
            for (p, q) in old.iter().zip(new) {
                // Only the accepted start is trusted. An invalid trial shell
                // must take the same retry/rollback path as inconclusive CCD.
                let start = p.envelope()?;
                let Ok(end) = q.envelope() else {
                    report.verdict = Verdict::Unknown;
                    break;
                };
                if start.certify_linear_to(&end).is_err() {
                    report.verdict = Verdict::Unknown;
                    break;
                }
            }
        }
        Ok(report)
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.check_initial(&self.initial)?;
        self.pieces.clone_from(&self.initial);
        Ok(())
    }

    pub fn repair_distance_m(&self) -> f64 {
        self.proxy.max_move_m
    }

    /// Accepted LOD0 endpoint in source physical order, including both
    /// surfaces and directed cut edges. Obstacle gaps are not sampled here.
    pub fn envelope(&self, id: u32) -> Result<Envelope, String> {
        self.pieces
            .iter()
            .find(|p| p.layer.piece_id == id)
            .ok_or("unknown piece")?
            .envelope()
    }

    pub fn piece(&self, id: u32) -> Option<(&GeneratedMesh, Receipt, PhysicalFrameSnapshot)> {
        let p = self.pieces.iter().find(|p| p.layer.piece_id == id)?;
        Some((
            &p.rest,
            p.layer.session.accepted(),
            p.solver.capture_physical_frame(&p.rest).ok()?,
        ))
    }

    /// Request at most one solver substep. Controls are absolute targets for
    /// the accepted endpoint, keyed by piece ID. Failed trials are discarded.
    /// KneeFlex and AnkleFlex require the corresponding configured region.
    pub fn advance(
        &mut self,
        dt_sec: f32,
        scenario: DecoupledMotionScenario,
        controls: &[(u32, Control)],
    ) -> Result<Outcome, String> {
        self.advance_impl(dt_sec, scenario, controls, false)
            .map(|outcome| outcome.step)
    }

    /// Try a bounded, frictionless correction of the proposed cloth endpoint
    /// when only body-cloth contacts block it. The scene still uses the same
    /// full CCD gate and linear trajectory; this does not handle self contact
    /// or turn an uncertified trajectory into an accepted one.
    pub fn advance_with_body_contact(
        &mut self,
        dt_sec: f32,
        scenario: DecoupledMotionScenario,
        controls: &[(u32, Control)],
    ) -> Result<BodyContactOutcome, String> {
        self.advance_impl(dt_sec, scenario, controls, true)
    }

    fn advance_impl(
        &mut self,
        dt_sec: f32,
        scenario: DecoupledMotionScenario,
        controls: &[(u32, Control)],
        respond_to_body: bool,
    ) -> Result<BodyContactOutcome, String> {
        let base = &self.pieces[0].solver;
        if matches!(
            scenario,
            DecoupledMotionScenario::KneeFlex | DecoupledMotionScenario::AnkleFlex
        ) && scenario.region() != base.config.region
        {
            return Err(format!(
                "scenario {} requires {} region, configured {}",
                scenario.label(),
                scenario.region().label(),
                base.config.region.label()
            ));
        }
        let max_dt = 1. / (60. * base.config.substeps as f32);
        const MIN_DT: f32 = 1. / 960.;
        if !(MIN_DT..=max_dt).contains(&dt_sec) {
            return Err("request one finite solver substep".into());
        }
        for (i, (id, _)) in controls.iter().enumerate() {
            if !self.pieces.iter().any(|p| p.layer.piece_id == *id)
                || controls[..i].iter().any(|(k, _)| k == id)
            {
                return Err("unknown or duplicate thickness control".into());
            }
        }
        let mut dt = dt_sec;
        let mut attempts = Vec::new();
        loop {
            let mut trial = self.pieces.clone();
            for p in &mut trial {
                if let Some(&(_, control)) = controls.iter().find(|(id, _)| *id == p.layer.piece_id)
                {
                    p.layer.session.apply(control)?;
                    let h = Offsets::new(&p.layer.session, p.layer.policy)?;
                    p.solver.skin_offset_m = h.body_gap_m() as f32;
                }
                p.solver.step_scenario(dt, scenario);
                if p.solver.total_substeps != base.total_substeps + 1
                    || p.solver.time_sec <= base.time_sec
                {
                    return Err("no single substep available".into());
                }
            }
            let report = self.sweep(&self.pieces, &trial)?;
            attempts.push(report.verdict);
            if respond_to_body
                && let Some((report, correction)) = response::correct(self, &mut trial, &report)?
            {
                let advanced_sec = trial[0].solver.time_sec - base.time_sec;
                self.pieces = trial;
                return Ok(BodyContactOutcome {
                    step: Outcome {
                        advanced_sec,
                        attempts,
                        report,
                    },
                    correction: Some(correction),
                });
            }
            let scale = match report.verdict {
                Verdict::CertifiedClear => {
                    let advanced_sec = trial[0].solver.time_sec - base.time_sec;
                    self.pieces = trial;
                    return Ok(BodyContactOutcome {
                        step: Outcome {
                            advanced_sec,
                            attempts,
                            report,
                        },
                        correction: None,
                    });
                }
                Verdict::PotentialContact { toi_lower } => 0.9 * toi_lower,
                Verdict::Unknown => 0.5,
            };
            let shorter = dt * (scale as f32);
            if attempts.len() >= 8 || shorter < MIN_DT || shorter >= dt {
                return Ok(BodyContactOutcome {
                    step: Outcome {
                        advanced_sec: 0.,
                        attempts,
                        report,
                    },
                    correction: None,
                });
            }
            dt = shorter;
        }
    }
}

#[cfg(test)]
mod tests;
