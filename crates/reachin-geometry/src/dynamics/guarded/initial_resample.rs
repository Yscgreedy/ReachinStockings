//! Opt-in static experiment. No change to normal guarded initialization,
//! dynamics, render mesh, body, or thickness acceptance.
use super::*;
use crate::{
    conformal_clearance::{BodySurface, within_margin},
    envelope::{Envelope, Plane, resampled_rim},
};
pub use resampled_rim::{
    PatchOverlay, PatchReceipt, PhysicalCandidate, PhysicalFace, RetiredPoint, RimArc,
};
use std::collections::BTreeMap;

const MAX_SETS: usize = 4096;
const MAX_RETIRE: usize = 8;

#[derive(Debug)]
pub struct StaticResampleOutcome {
    pub original_verdict: Verdict,
    pub original_blockers: usize,
    pub attempted_sets: usize,
    pub refusals: BTreeMap<&'static str, usize>,
    /// Only a fully certified new physical topology can appear here.
    /// None is not a new usable state.
    pub accepted: Option<PhysicalCandidate>,
}

pub(super) fn static_report(
    env: &Envelope,
    layer: &Layer,
    proxy: &proxy::Proxy,
    body: &GeneratedMesh,
    candidate: Option<&PhysicalCandidate>,
) -> Result<Report, String> {
    let mut faces = proxy.static_faces(body, layer.policy.air_m)?;
    let (hard_m, activation_m) = radii(env.offsets(), env.offsets());
    for (i, &ids) in env.faces().iter().enumerate() {
        let x = ids.map(|v| env.middle()[v as usize]);
        let physical_id = candidate.map_or(ids, |c| ids.map(|v| c.retained_ids[v as usize]));
        let primitive_id = candidate.map_or(i as u32, |c| c.faces[i].stable_id);
        faces.push(Face {
            id: Id {
                piece_id: layer.piece_id,
                primitive_id,
            },
            physical_vertex_id: physical_id,
            surface: Surface::Cloth,
            start: x,
            end: x,
            hard_m,
            activation_m,
        });
    }
    Ok(contact::certify_scene(&faces, true))
}

pub(super) fn independent_static(env: &Envelope, body: &GeneratedMesh) -> bool {
    let (r, _) = radii(env.offsets(), env.offsets());
    let skin = BodySurface::new(body);
    for (i, &ids) in env.faces().iter().enumerate() {
        let [a, b, c] = ids.map(|v| env.middle()[v as usize]);
        let x = [a, b, c, c];
        if skin.blocks_step(x, r + env.offsets().air_m) {
            return false;
        }
        for &other in &env.faces()[..i] {
            if ids.iter().any(|v| other.contains(v)) {
                continue;
            }
            let y = other.map(|v| env.middle()[v as usize]);
            if within_margin(&x, &y, 2. * r) {
                return false;
            }
        }
    }
    true
}

fn sets(
    candidates: &[u32],
    k: usize,
    start: usize,
    selected: &mut Vec<u32>,
    cover: &[Vec<u32>],
    output: &mut Vec<Vec<u32>>,
) -> Result<(), &'static str> {
    if selected.len() == k {
        if cover
            .iter()
            .all(|choice| choice.iter().any(|id| selected.contains(id)))
        {
            if output.len() >= MAX_SETS {
                return Err("candidate search budget");
            }
            output.push(selected.clone());
        }
        return Ok(());
    }
    if candidates.len() - start < k - selected.len() {
        return Ok(());
    }
    for i in start..candidates.len() {
        selected.push(candidates[i]);
        sets(candidates, k, i + 1, selected, cover, output)?;
        selected.pop();
    }
    Ok(())
}

/// Static neutral single-layer diagnostic. Protected IDs are explicit
/// immovable design anchors. Retired IDs must be genuine non-original cut
/// intersections, not source vertices or anchors. Source/UV/rig/render ABI
/// remains unchanged; consumers would need an explicit transfer contract.
pub fn try_neutral_rim_resample(
    recipe: &Recipe,
    layer: &Layer,
    repair_limit_m: f64,
    plate: Option<Plane>,
    protected: &[u32],
) -> Result<StaticResampleOutcome, String> {
    let source = neutral_source(recipe, layer, repair_limit_m, plate, protected)?;
    resample_source(recipe, layer, plate, protected, &source)
}

pub(super) struct NeutralResampleSource {
    pub reference: Reference,
    pub body: GeneratedMesh,
    pub proxy: proxy::Proxy,
    pub envelope: Envelope,
}

pub(super) fn neutral_source(
    recipe: &Recipe,
    layer: &Layer,
    repair_limit_m: f64,
    plate: Option<Plane>,
    protected: &[u32],
) -> Result<NeutralResampleSource, String> {
    if recipe.silhouette.lace_welt
        || recipe.silhouette.back_seam
        || recipe.silhouette.thigh_squish != 0.
    {
        return Err(
            "explicit seam, welt or body shape needs a separate physical anchor receipt".into(),
        );
    }
    if layer.piece_id == 0 {
        return Err("missing cloth identity".into());
    }
    let (reference, body) = Reference::source(recipe, layer.side, None)?;
    let env = reference.build(&layer.session, layer.policy, layer.stand_off_m, plate)?;
    if protected.iter().any(|&v| v as usize >= env.middle().len()) {
        return Err("unknown protected anchor".into());
    }
    let proxy = proxy::Proxy::build(&body, repair_limit_m)?;
    Ok(NeutralResampleSource {
        reference,
        body,
        proxy,
        envelope: env,
    })
}

pub(super) fn resample_source(
    recipe: &Recipe,
    layer: &Layer,
    plate: Option<Plane>,
    protected: &[u32],
    source: &NeutralResampleSource,
) -> Result<StaticResampleOutcome, String> {
    let NeutralResampleSource {
        reference,
        body,
        proxy,
        envelope: env,
    } = source;
    let original = static_report(env, layer, proxy, body, None)?;
    let blocked: Vec<_> = original
        .candidates
        .iter()
        .filter(|c| c.verdict != Verdict::CertifiedClear)
        .collect();
    let mut outcome = StaticResampleOutcome {
        original_verdict: original.verdict,
        original_blockers: blocked.len(),
        attempted_sets: 0,
        refusals: BTreeMap::new(),
        accepted: None,
    };
    if original.verdict == Verdict::CertifiedClear {
        return Ok(outcome);
    }
    let refuse = |o: &mut StaticResampleOutcome, reason: &'static str| {
        *o.refusals.entry(reason).or_default() += 1;
    };
    if !matches!(
        original.verdict,
        Verdict::PotentialContact { toi_lower: 0. }
    ) || blocked.is_empty()
        || initial_diagnostic::fixed_rim_clearance(env)?.verdict()
            != initial_diagnostic::FixedRimVerdict::ProvenInfeasible
    {
        refuse(&mut outcome, "not a proven initial fixed-rim obstruction");
        return Ok(outcome);
    }
    let mut pairs = Vec::new();
    let (_, _, ancestors, _) = reference.chart();
    for c in blocked {
        if c.class != contact::Class::SelfContact
            || c.ids.iter().any(|id| id.piece_id != layer.piece_id)
            || !matches!(c.verdict, Verdict::PotentialContact { toi_lower: 0. })
            || c.start.normal.is_none()
            || c.start.distance_m >= c.hard_m
        {
            refuse(&mut outcome, "nonlocal, body or ambiguous initial blocker");
            return Ok(outcome);
        }
        let [a, b] = c.ids.map(|id| id.primitive_id as usize);
        if !ancestors[a]
            .source_vertices
            .iter()
            .any(|v| ancestors[b].source_vertices.contains(v))
        {
            refuse(&mut outcome, "blocker not in local source fan");
            return Ok(outcome);
        }
        pairs.push([a, b]);
    }
    let (radius, _) = radii(env.offsets(), env.offsets());
    let protected = protected.iter().copied().collect();
    let eligible = resampled_rim::eligible_retirements(
        reference,
        env,
        recipe,
        &pairs,
        &protected,
        2. * radius,
    )?;
    if eligible.is_empty() || eligible.len() > 20 {
        refuse(
            &mut outcome,
            "no bounded eligible unprotected short-rim cut set",
        );
        return Ok(outcome);
    }
    let cover: Vec<Vec<u32>> = pairs
        .iter()
        .map(|pair| {
            eligible
                .iter()
                .copied()
                .filter(|v| pair.iter().any(|&i| env.faces()[i].contains(v)))
                .collect()
        })
        .collect();
    if cover.iter().any(Vec::is_empty) {
        refuse(&mut outcome, "a blocker has no eligible cut vertex");
        return Ok(outcome);
    }
    for k in 1..=MAX_RETIRE.min(eligible.len()) {
        let mut trial_sets = Vec::new();
        if let Err(reason) = sets(&eligible, k, 0, &mut Vec::new(), &cover, &mut trial_sets) {
            refuse(&mut outcome, reason);
            return Ok(outcome);
        }
        let mut best: Option<(Vec<u32>, PhysicalCandidate)> = None;
        for ids in trial_sets {
            if outcome.attempted_sets >= MAX_SETS {
                refuse(&mut outcome, "candidate search budget");
                return Ok(outcome);
            }
            outcome.attempted_sets += 1;
            let retire = ids.iter().copied().collect();
            let candidate = match resampled_rim::make_candidate(
                reference,
                env,
                recipe,
                &retire,
                2. * radius,
                plate,
            ) {
                Ok(c) => c,
                Err(reason) => {
                    refuse(&mut outcome, reason);
                    continue;
                }
            };
            let checked = static_report(&candidate.envelope, layer, proxy, body, Some(&candidate))?;
            if checked.verdict != Verdict::CertifiedClear {
                refuse(&mut outcome, "complete new physical scene not certified");
                continue;
            }
            if !independent_static(&candidate.envelope, body) {
                refuse(&mut outcome, "independent static margin check");
                continue;
            }
            if best.as_ref().is_none_or(|(old_ids, old)| {
                candidate
                    .rim_error()
                    .total_cmp(&old.rim_error())
                    .then(ids.cmp(old_ids))
                    .is_lt()
            }) {
                best = Some((ids, candidate));
            }
        }
        if let Some((_, best)) = best {
            outcome.accepted = Some(best);
            return Ok(outcome);
        }
    }
    Ok(outcome)
}
