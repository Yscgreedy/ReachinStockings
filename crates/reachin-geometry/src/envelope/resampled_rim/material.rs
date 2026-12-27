use super::{
    CHORD_RESERVE_M, Edge, Envelope, GEOMETRIC_RESERVE_M, MAX_RETIRE, REL_LEDGER_LIMIT,
    RIM_ERROR_M, RING_REL_LIMIT, Reference, RetiredPoint, RimArc, SEGMENT_REL_LIMIT, Tri, overlay,
    rel,
};
use glam::{DVec2, DVec3};
use reachin_core::Recipe;
use std::collections::{BTreeMap, BTreeSet};

fn edges(loop_: &[u32]) -> impl Iterator<Item = Edge> + '_ {
    (0..loop_.len()).map(|i| [loop_[i], loop_[(i + 1) % loop_.len()]])
}
fn periodic_delta(a: f64, b: f64) -> f64 {
    let d = b - a;
    d - d.round()
}

pub(super) struct MaterialChart<'a> {
    reference: &'a Reference,
    /// Canonical render corner for the immutable physical vertex.
    corners: Vec<DVec2>,
    scale: DVec2,
}
impl<'a> MaterialChart<'a> {
    pub(super) fn new(reference: &'a Reference, recipe: &Recipe) -> Result<Self, &'static str> {
        let nominal = reachin_core::strain::Reference::from_recipe(recipe)
            .ok_or("unknown declared reference chart metric")?;
        let scale = DVec2::from_array(nominal.metres.map(f64::from));
        let mut coords = vec![None; reference.anchors.len()];
        for (&id, v) in reference.physical.iter().zip(&reference.chart.vertices) {
            if v.uv[1] != v.s_param || !v.uv.iter().all(|v| v.is_finite()) {
                return Err("invalid chart coordinates");
            }
            let p = DVec2::from_array(v.uv.map(f64::from));
            if coords[id as usize].is_none() {
                coords[id as usize] = Some(p);
            }
        }
        let corners = coords
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("missing physical chart corner")?;
        Ok(Self {
            reference,
            corners,
            scale,
        })
    }
    fn rim_length(&self, [a, b]: Edge) -> f64 {
        let a = self.corners[a as usize];
        let b = self.corners[b as usize];
        (DVec2::new(periodic_delta(a.x, b.x), b.y - a.y) * self.scale).length()
    }
    pub(super) fn patch(&self, faces: &[(usize, Tri)]) -> Result<overlay::Chart, &'static str> {
        let base = self.corners[faces[0].1[0] as usize].x;
        let mut result = BTreeMap::new();
        for &(ordinal, t) in faces {
            let corners = self.reference.chart.indices.as_chunks::<3>().0[ordinal];
            for (id, vi) in t.into_iter().zip(corners) {
                let v = self.reference.chart.vertices[vi as usize];
                let raw = DVec2::from_array(v.uv.map(f64::from));
                let u = base + periodic_delta(base, raw.x);
                let p = DVec2::new(u, raw.y) * self.scale;
                let canonical = self.corners[id as usize];
                let expected =
                    DVec2::new(base + periodic_delta(base, canonical.x), canonical.y) * self.scale;
                if p != expected {
                    return Err("unresolved periodic seam in material patch");
                }
                if let Some(old) = result.insert(id, p) {
                    if old != p {
                        return Err("unresolved periodic seam in material patch");
                    }
                }
            }
        }
        let span = result
            .values()
            .map(|v| v.x)
            .fold(f64::NEG_INFINITY, f64::max)
            - result.values().map(|v| v.x).fold(f64::INFINITY, f64::min);
        if span >= 0.5 * self.scale.x {
            return Err("ambiguous local periodic lift");
        }
        Ok(result)
    }
}

pub(crate) fn eligible_retirements(
    reference: &Reference,
    env: &Envelope,
    recipe: &Recipe,
    blocked: &[[usize; 2]],
    protected: &BTreeSet<u32>,
    hard: f64,
) -> Result<Vec<u32>, &'static str> {
    let chart = MaterialChart::new(reference, recipe)?;
    let rim_ids: BTreeSet<_> = env.rim().iter().flatten().copied().collect();
    let candidates: BTreeSet<_> = blocked
        .iter()
        .flatten()
        .flat_map(|&i| env.faces()[i])
        .filter(|i| rim_ids.contains(i))
        .collect();
    let bounds = recipe.silhouette.coverage_bounds().map(f64::from);
    let mut eligible = Vec::new();
    for v in candidates {
        if protected.contains(&v) || !bounds.contains(&chart.corners[v as usize].y) {
            continue;
        }
        let mut keys = BTreeSet::new();
        let mut supported = true;
        for (fi, t) in env.faces().iter().enumerate() {
            if let Some(k) = t.iter().position(|&id| id == v) {
                let source = reference.ancestors[fi];
                let mut pair: Vec<_> = source
                    .source_vertices
                    .into_iter()
                    .zip(source.barycentric[k])
                    .filter(|(_, w)| *w > 0.)
                    .map(|(id, _)| id)
                    .collect();
                pair.sort_unstable();
                if pair.len() != 2 {
                    supported = false;
                    break;
                }
                keys.insert(pair);
            }
        }
        if !supported || keys.len() != 1 {
            continue;
        }
        if !env.rim().iter().filter(|e| e.contains(&v)).any(|e| {
            env.middle()[e[0] as usize].distance(env.middle()[e[1] as usize])
                < hard + CHORD_RESERVE_M
        }) {
            continue;
        }
        eligible.push(v);
    }
    Ok(eligible)
}

fn arc_receipt(
    chain: Vec<u32>,
    chart: &MaterialChart<'_>,
    layers: &[&[DVec3]; 4],
    hard: f64,
) -> Result<(RimArc, Vec<RetiredPoint>), &'static str> {
    if chain.len() < 3 || chain.len() - 2 > MAX_RETIRE {
        return Err("rim component retirement budget");
    }
    let [a, b] = [chain[0], *chain.last().unwrap()];
    let start = chart.corners[a as usize];
    let delta = periodic_delta(start.x, chart.corners[b as usize].x);
    if delta == 0. || delta.abs() >= 0.5 {
        return Err("ambiguous cut material arc");
    }
    let mut old_ref = 0.;
    let ref_len = chart.rim_length([a, b]);
    let mut params = Vec::new();
    let mut prev = 0.;
    for (i, &v) in chain.iter().enumerate() {
        let p = chart.corners[v as usize];
        if p.y != start.y {
            return Err("cut coordinate changed");
        }
        if i > 0 {
            old_ref += chart.rim_length([chain[i - 1], v]);
            let t = periodic_delta(start.x, p.x) / delta;
            if !(prev < t && t <= 1.) {
                return Err("nonmonotone same-material cut arc");
            }
            prev = t;
            if v != b {
                params.push(RetiredPoint {
                    stable_id: v,
                    replacement_edge: [a, b],
                    t,
                });
            }
        }
    }
    if prev != 1. || rel(old_ref, ref_len) > REL_LEDGER_LIMIT {
        return Err("reference rim length not conserved");
    }
    let mut receipt = RimArc {
        edge: [a, b],
        original_chain: chain.clone(),
        original_reference_length_m: old_ref,
        replacement_reference_length_m: ref_len,
        old_geometry_lengths_m: [0.; 4],
        new_geometry_lengths_m: [0.; 4],
        max_error_m: [0.; 4],
    };
    for k in 0..4 {
        let p = layers[k][a as usize];
        let q = layers[k][b as usize];
        let d = q - p;
        let chord = d.length();
        let arc = chain
            .windows(2)
            .map(|w| layers[k][w[0] as usize].distance(layers[k][w[1] as usize]))
            .sum::<f64>();
        if k == 1 && chord < hard + CHORD_RESERVE_M {
            return Err("replacement chord below hard-distance prefilter");
        }
        if rel(arc, chord) > SEGMENT_REL_LIMIT {
            return Err("boundary segment length budget");
        }
        let mut last = 0.;
        for v in &params {
            let old = layers[k][v.stable_id as usize];
            let projection = (old - p).dot(d) / d.length_squared();
            if !(last < projection && projection < 1.) {
                return Err("nonmonotone spatial rim chord");
            }
            last = projection;
            receipt.max_error_m[k] = receipt.max_error_m[k].max(old.distance(p.lerp(q, v.t)));
        }
        if receipt.max_error_m[k] + GEOMETRIC_RESERVE_M > RIM_ERROR_M {
            return Err("same-material rim error budget");
        }
        receipt.old_geometry_lengths_m[k] = arc;
        receipt.new_geometry_lengths_m[k] = chord;
    }
    Ok((receipt, params))
}

pub(super) fn ring_replacement(
    loops: &[Vec<u32>],
    retire: &BTreeSet<u32>,
    chart: &MaterialChart<'_>,
    layers: &[&[DVec3]; 4],
    hard: f64,
) -> Result<
    (
        Vec<RimArc>,
        Vec<RetiredPoint>,
        Vec<f64>,
        Vec<f64>,
        Vec<Edge>,
    ),
    &'static str,
> {
    let mut arcs = Vec::new();
    let mut retired = Vec::new();
    let mut old_ref = Vec::new();
    let mut new_ref = Vec::new();
    let mut new_boundary = Vec::new();
    for loop_ in loops {
        let first = loop_
            .iter()
            .position(|v| !retire.contains(v))
            .ok_or("retired complete rim")?;
        let sorted: Vec<_> = loop_[first..]
            .iter()
            .chain(&loop_[..first])
            .copied()
            .collect();
        let kept: Vec<_> = sorted
            .iter()
            .copied()
            .filter(|v| !retire.contains(v))
            .collect();
        if kept.len() < 3 {
            return Err("retired rim topology");
        }
        let from = edges(&sorted).map(|e| chart.rim_length(e)).sum::<f64>();
        let to = edges(&kept).map(|e| chart.rim_length(e)).sum::<f64>();
        if rel(from, to) > REL_LEDGER_LIMIT {
            return Err("whole reference ring length changed");
        }
        for k in 0..4 {
            let measure = |l: &[u32]| {
                edges(l)
                    .map(|[a, b]| layers[k][a as usize].distance(layers[k][b as usize]))
                    .sum::<f64>()
            };
            if rel(measure(&sorted), measure(&kept)) > RING_REL_LIMIT {
                return Err("whole geometry ring budget");
            }
        }
        old_ref.push(from);
        new_ref.push(to);
        new_boundary.extend(edges(&kept));
        let mut chain = vec![sorted[0]];
        for v in sorted
            .iter()
            .copied()
            .skip(1)
            .chain(std::iter::once(sorted[0]))
        {
            chain.push(v);
            if !retire.contains(&v) {
                if chain.len() > 2 {
                    let (r, p) = arc_receipt(chain, chart, layers, hard)?;
                    arcs.push(r);
                    retired.extend(p);
                }
                chain = vec![v];
            }
        }
    }
    if retired.iter().map(|v| v.stable_id).collect::<BTreeSet<_>>() != *retire {
        return Err("retired identity not in original rim");
    }
    Ok((arcs, retired, old_ref, new_ref, new_boundary))
}
