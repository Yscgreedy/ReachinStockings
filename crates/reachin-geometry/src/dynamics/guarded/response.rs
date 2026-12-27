use super::*;
use contact::{Candidate, Class};

const MAX_PASSES: usize = 4;
const MAX_BLOCKERS: usize = 1024;
const MAX_CORRECTION_M: f64 = 0.0015;
const EXTRA_CLEARANCE_M: f64 = 0.00002;
const START_RESERVE_M: f64 = 1e-10;

fn body_blocker(c: &Candidate) -> bool {
    c.class == Class::Body
        && c.ids[0].piece_id == 0
        && c.ids[1].piece_id != 0
        && matches!(c.verdict, Verdict::PotentialContact { .. })
        && c.start.distance_m > c.hard_m + START_RESERVE_M
        && c.start.normal.is_some()
}

fn eligible(report: &Report) -> bool {
    if !matches!(report.verdict, Verdict::PotentialContact { .. }) {
        return false;
    }
    let blockers = report
        .candidates
        .iter()
        .filter(|c| c.verdict != Verdict::CertifiedClear);
    let mut n = 0;
    for blocker in blockers {
        n += 1;
        if n > MAX_BLOCKERS || !body_blocker(blocker) {
            return false;
        }
    }
    n != 0
}

fn bary_point(points: [DVec3; 3], weights: [f64; 3]) -> DVec3 {
    points.into_iter().zip(weights).map(|(p, w)| p * w).sum()
}

fn bounded_move(node: &mut super::super::Node, original: Vec3, delta: DVec3) -> bool {
    if !node.free || node.inv_mass <= 0. || delta == DVec3::ZERO {
        return false;
    }
    let from = original.as_dvec3();
    let offset = node.pos.as_dvec3() - from + delta;
    let mut new = (from + offset.clamp_length_max(MAX_CORRECTION_M)).as_vec3();
    if new.as_dvec3().distance(from) > MAX_CORRECTION_M {
        // Budget the stored f32 endpoint, not just the unrounded proposal.
        let rounding_m = new.as_dvec3().length() * f64::from(f32::EPSILON);
        let limit = (MAX_CORRECTION_M - rounding_m).max(0.);
        new = (from + offset.clamp_length_max(limit)).as_vec3();
    }
    if !new.is_finite() || new == node.pos || new.as_dvec3().distance(from) > MAX_CORRECTION_M {
        return false;
    }
    node.pos = new;
    true
}

fn project_candidate(
    body: &Face,
    cloth: &mut Piece,
    source: &[Vec3],
    c: &Candidate,
    project_plane: bool,
) -> bool {
    let Some(normal) = c.start.normal else {
        return false;
    };
    let Some(triangle) = cloth
        .rest
        .indices
        .as_chunks::<3>()
        .0
        .get(c.ids[1].primitive_id as usize)
    else {
        return false;
    };
    let nodes = triangle.map(|v| cloth.solver.vert_to_node[v as usize]);
    let p = nodes.map(|i| cloth.solver.nodes[i].pos.as_dvec3());
    let mut changed = false;
    if project_plane {
        // A closest feature can switch between endpoints. A fixed start
        // separating direction supplies a stronger endpoint proposal without
        // claiming it covers a trajectory until the entire CCD is rerun.
        let body_support = body
            .end
            .map(|q| q.dot(normal))
            .into_iter()
            .fold(f64::NEG_INFINITY, f64::max);
        let target = body_support + c.hard_m + EXTRA_CLEARANCE_M;
        for (i, pos) in nodes.into_iter().zip(p) {
            let depth = (target - pos.dot(normal)).max(0.);
            changed |= bounded_move(&mut cloth.solver.nodes[i], source[i], normal * depth);
        }
    } else {
        let body_point = bary_point(body.end, c.start.weights_a);
        let cloth_point = bary_point(p, c.start.weights_b);
        let depth = c.hard_m + EXTRA_CLEARANCE_M - (cloth_point - body_point).dot(normal);
        let inv_mass = nodes.map(|i| {
            let n = &cloth.solver.nodes[i];
            if n.free { f64::from(n.inv_mass) } else { 0. }
        });
        let weights = c.start.weights_b;
        let effective: f64 = inv_mass
            .into_iter()
            .zip(weights)
            .map(|(m, w)| m * w * w)
            .sum();
        if depth <= 0. || effective <= 0. {
            return false;
        }
        for (j, i) in nodes.into_iter().enumerate() {
            let delta = normal * (depth * inv_mass[j] * weights[j] / effective);
            changed |= bounded_move(&mut cloth.solver.nodes[i], source[i], delta);
        }
    }
    changed
}

pub(super) fn correct(
    scene: &GuardedSolver,
    trial: &mut [Piece],
    original: &Report,
) -> Result<Option<(Report, BodyContactCorrection)>, String> {
    if !eligible(original) || !trial[0].solver.config.enabled {
        return Ok(None);
    }
    let air = scene
        .pieces
        .iter()
        .map(|p| p.layer.policy.air_m)
        .fold(0., f64::max);
    let body = scene
        .proxy
        .faces(&scene.pieces[0].solver, &trial[0].solver, air)?;
    let source: Vec<Vec<Vec3>> = trial
        .iter()
        .map(|p| p.solver.nodes.iter().map(|n| n.pos).collect())
        .collect();
    let mut corrected_report = None;
    for pass in 1..=MAX_PASSES {
        let report = corrected_report.as_ref().unwrap_or(original);
        let mut changed = false;
        // First try the local minimum-feature translation. If a different
        // feature remains in the way, propose full endpoint plane clearance.
        for plane in [false, true].into_iter().skip(usize::from(pass > 1)) {
            for candidate in report
                .candidates
                .iter()
                .filter(|c| c.verdict != Verdict::CertifiedClear)
            {
                let body_id = candidate.ids[0].primitive_id as usize;
                let cloth_id = candidate.ids[1].piece_id;
                let Ok(cloth) = trial.binary_search_by_key(&cloth_id, |p| p.layer.piece_id) else {
                    return Ok(None);
                };
                let Some(body) = body.get(body_id) else {
                    return Ok(None);
                };
                changed |=
                    project_candidate(body, &mut trial[cloth], &source[cloth], candidate, plane);
            }
            if changed || plane {
                break;
            }
        }
        if !changed {
            break;
        }
        let checked = scene.sweep(&scene.pieces, trial)?;
        if checked.verdict == Verdict::CertifiedClear {
            let max_displacement_m = trial
                .iter()
                .zip(&source)
                .flat_map(|(p, o)| p.solver.nodes.iter().zip(o))
                .map(|(n, o)| n.pos.as_dvec3().distance(o.as_dvec3()))
                .fold(0., f64::max);
            for (p, old) in trial.iter_mut().zip(&scene.pieces) {
                // The uncorrected proposal updated these histories once.
                // Discard those values and integrate the certified endpoint
                // once from the last accepted material state. Measurement
                // does not project: that would mutate the certified path.
                for (edge, old_edge) in p
                    .solver
                    .stretch_edges
                    .iter_mut()
                    .zip(&old.solver.stretch_edges)
                {
                    edge.history = old_edge.history.clone();
                }
                let dt = (p.solver.time_sec - old.solver.time_sec) as f32;
                p.solver.step_penetration = 0.;
                p.solver.finish_substep(dt, false);
            }
            return Ok(Some((
                checked,
                BodyContactCorrection {
                    passes: pass,
                    max_displacement_m,
                },
            )));
        }
        if !eligible(&checked) {
            break;
        }
        corrected_report = Some(checked);
    }
    Ok(None)
}
