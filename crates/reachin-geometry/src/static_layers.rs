//! Opt-in static coupons. A chart is shared by anatomical side, never by UV.
//! All lengths in metres. No garment owns a second body deformation.
use crate::envelope::{Offsets, Policy};
use glam::DVec3;
use reachin_core::{
    leg_override::{LegOutcome, LegOverrides, LegSide, ResolvedLeg},
    product::AssetRef,
    thickness::Session,
    wardrobe::Wardrobe,
};
use std::collections::{BTreeMap, BTreeSet};
pub mod baseline;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chart {
    Plate,
    Cylinder,
}
const ROWS: usize = 10;
const R: f64 = 0.025;
// A strict CCD certificate needs positive slack, including at a ramp off a cuff.
const SLACK: f64 = 1e-6;
impl Chart {
    pub fn columns(self) -> usize {
        match self {
            Self::Plate => 10,
            Self::Cylinder => 160,
        }
    }
    fn point(self, [u, v]: [usize; 2], height: f64) -> DVec3 {
        let x = u as f64 / self.columns() as f64;
        let y = 0.1 * v as f64 / ROWS as f64;
        match self {
            Self::Plate => DVec3::new(x * 0.1, y, height),
            Self::Cylinder => {
                // Circumscribe the analytic support. Even a chord midpoint
                // clears the requested radius (also for unequal endpoints).
                let r = (R + height) / (std::f64::consts::PI / self.columns() as f64).cos();
                let (s, c) = (std::f64::consts::TAU * x).sin_cos();
                DVec3::new(r * c, y, -r * s)
            }
        }
    }
    fn key(self, mut p: [usize; 2]) -> [usize; 2] {
        if self == Self::Cylinder {
            p[0] %= self.columns();
        }
        p
    }
}

#[derive(Clone, Debug)]
pub enum Support {
    Solid,
    /// Continuous physical proxy, regardless of optical transparency.
    AlphaProxy,
    /// Removed chart cells, [column,row]. No faces across these openings.
    Holes(BTreeSet<[usize; 2]>),
}
#[derive(Clone, Debug)]
pub struct Domain {
    pub piece_id: String,
    pub side: LegSide,
    /// Absolute Wardrobe order (includes hidden pieces).
    pub order: usize,
    /// Half-open rows on the reference coupon, independent of posed positions.
    pub rows: std::ops::Range<usize>,
    pub support: Support,
    pub uv_scale: [f64; 2],
    pub session: Session,
    /// Optional prescribed compression on a private trial, never a contact estimate.
    pub compression: Option<reachin_core::thickness::Control>,
    pub inner_fraction: f64,
    /// Imported charts must be unsquished, raw body references.
    pub prior_body_offset_m: f64,
}

#[derive(Debug)]
pub struct Layer {
    pub source: Domain,
    pub leg: ResolvedLeg,
    pub offsets: Offsets,
    pub middle: Vec<DVec3>,
    pub uv: Vec<[f64; 2]>,
    pub physical_ids: Vec<u32>,
    pub faces: Vec<[u32; 3]>,
    pub boundary: Vec<[u32; 2]>,
    /// One reference cell per two faces. None means body-only support.
    pub cells: BTreeMap<[usize; 2], Option<String>>,
}
#[derive(Debug)]
pub struct Pair {
    pub side: LegSide,
    pub inner: String,
    pub outer: String,
    pub overlap_cells: usize,
    pub required_middle_m: f64,
    pub minimum_middle_m: f64,
    pub minimum_air_m: f64,
}
#[derive(Debug)]
pub struct Stack {
    pub body: AssetRef,
    pub pose: AssetRef,
    pub chart: Chart,
    pub layers: Vec<Layer>,
    pub pairs: Vec<Pair>,
}

fn build(
    chart: Chart,
    d: &Domain,
    leg: ResolvedLeg,
    air: f64,
    gap: f64,
    inner: Option<&Layer>,
) -> Result<Layer, String> {
    let n = chart.columns();
    if d.rows.is_empty()
        || d.rows.end > ROWS
        || d.uv_scale.iter().any(|x| !x.is_finite() || *x == 0.)
    {
        return Err("invalid rows or UV".into());
    }
    if d.prior_body_offset_m != 0. {
        return Err("duplicate body offset".into());
    }
    if let Support::Holes(holes) = &d.support
        && holes.iter().any(|[u, v]| *u >= n || !d.rows.contains(v))
    {
        return Err("hole outside domain".into());
    }
    let mut source = d.clone();
    if let Some(control) = source.compression.take() {
        source
            .session
            .apply(control)
            .map_err(|e| format!("compression: {e}"))?;
    }
    let offsets = Offsets::new(
        &source.session,
        Policy {
            inner_fraction: d.inner_fraction,
            air_m: air,
            buffer_m: 0.,
        },
    )?;
    let mut layer = Layer {
        source,
        leg,
        offsets,
        middle: vec![],
        uv: vec![],
        physical_ids: vec![],
        faces: vec![],
        boundary: vec![],
        cells: BTreeMap::new(),
    };
    let mut supported = BTreeSet::new();
    let corners = |[u, v]: [usize; 2]| [[u, v], [u + 1, v], [u + 1, v + 1], [u, v + 1]];
    for v in d.rows.clone() {
        for u in 0..n {
            let cell = [u, v];
            if matches!(&d.support,Support::Holes(h) if h.contains(&cell)) {
                continue;
            }
            let under = inner.filter(|i| i.cells.contains_key(&cell));
            if under.is_some() {
                supported.extend(corners(cell).map(|p| chart.key(p)));
            }
            layer
                .cells
                .insert(cell, under.map(|i| i.source.piece_id.clone()));
        }
    }
    if layer.cells.is_empty() {
        return Err("empty physical domain".into());
    }
    let base = offsets.body_gap_m() + SLACK;
    let raised = match inner {
        Some(i) => {
            base.max(i.offsets.body_gap_m() + i.offsets.pair_gap_m(&offsets, gap)? + 2. * SLACK)
        }
        None => base,
    };
    let mut indices = BTreeMap::new();
    let mut edges = BTreeMap::new();
    for &cell in layer.cells.keys() {
        let q = corners(cell).map(|p| {
            *indices.entry(p).or_insert_with(|| {
                let id = layer.middle.len() as u32;
                let k = chart.key(p);
                let height = if supported.contains(&k) { raised } else { base };
                layer.middle.push(chart.point(k, height));
                layer.physical_ids.push((k[1] * (n + 1) + k[0]) as u32);
                layer.uv.push([
                    p[0] as f64 / n as f64 * d.uv_scale[0],
                    (p[1] - d.rows.start) as f64 / d.rows.len() as f64 * d.uv_scale[1],
                ]);
                id
            })
        });
        layer.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        for j in 0..4 {
            let edge = [q[j], q[(j + 1) % 4]];
            let mut key = edge.map(|i| layer.physical_ids[i as usize]);
            key.sort();
            if edges.remove(&key).is_none() {
                edges.insert(key, edge);
            }
        }
    }
    // Diagonally touching islands would join two fans at a single physical
    // vertex. A regular chart rim has exactly one incoming and outgoing edge.
    let mut starts = BTreeSet::new();
    let mut ends = BTreeSet::new();
    for edge in edges.into_values() {
        let [a, b] = edge.map(|i| layer.physical_ids[i as usize]);
        if !starts.insert(a) || !ends.insert(b) {
            return Err("non-manifold hole boundary".into());
        }
        layer.boundary.push(edge);
    }
    if starts != ends {
        return Err("broken boundary".into());
    }
    Ok(layer)
}

/// At most two active garments per side. Each side is an independent
/// analytical experiment. Failure returns no partial collection.
pub fn solve(
    w: &Wardrobe,
    edits: &[LegOverrides],
    chart: Chart,
    domains: &[Domain],
    body_air_m: f64,
    pair_air_m: f64,
) -> Result<Stack, String> {
    if [body_air_m, pair_air_m]
        .iter()
        .any(|x| !(0.0..=0.02).contains(x))
    {
        return Err("invalid air gap".into());
    }
    let mut stack = Stack {
        body: w.context().body.key.clone(),
        pose: w.context().pose.key.clone(),
        chart,
        layers: vec![],
        pairs: vec![],
    };
    let mut overrides = BTreeMap::new();
    for e in edits {
        let id = &e.input().piece_id;
        if overrides.insert(id.as_str(), e.resolve(w)?).is_some() {
            return Err(format!("{id}: duplicate overrides"));
        }
    }
    let mut inputs = BTreeMap::new();
    for d in domains {
        if inputs.insert((d.piece_id.as_str(), d.side), d).is_some() {
            return Err(format!("{} {:?}: duplicate domain", d.piece_id, d.side));
        }
    }
    for (order, p) in w.inner_to_outer().enumerate() {
        let sides = match overrides.remove(p.id.as_str()) {
            Some(s) => s,
            None => LegOverrides::new(w, &p.id)?.resolve(w)?,
        };
        for s in sides {
            let side = s.side;
            let key = format!("{} {side:?}", p.id);
            let leg = match s.outcome {
                LegOutcome::Inactive { .. } => continue,
                LegOutcome::Unsupported { reason } => return Err(format!("{key}: {reason:?}")),
                LegOutcome::Active { descriptor } => descriptor,
            };
            let d = inputs
                .remove(&(p.id.as_str(), side))
                .ok_or_else(|| format!("{key}: missing support"))?;
            if d.order != order {
                return Err(format!("{key}: contradictory order"));
            }
            let mut previous = stack.layers.iter().filter(|l| l.source.side == side);
            let inner = previous.next();
            if previous.next().is_some() {
                return Err(format!("{key}: exceeds two layers"));
            }
            let layer = build(chart, d, leg, body_air_m, pair_air_m, inner)
                .map_err(|e| format!("{key}: {e}"))?;
            if let Some(i) = inner {
                let hard = i.offsets.pair_gap_m(&layer.offsets, pair_air_m)?;
                let result = baseline::check(
                    [i.into(), (&layer).into()],
                    [i.offsets.outer_m + pair_air_m, layer.offsets.inner_m],
                );
                if !result.clear() {
                    return Err(format!(
                        "{key} over {}: unsafe geometry {result:?}",
                        i.source.piece_id
                    ));
                }
                let overlap_cells = layer.cells.values().flatten().count();
                if overlap_cells > 0 {
                    let minimum_middle_m = result
                        .nearest_m
                        .ok_or_else(|| format!("{key}: missing pair witness"))?;
                    stack.pairs.push(Pair {
                        side,
                        inner: i.source.piece_id.clone(),
                        outer: p.id.clone(),
                        overlap_cells,
                        required_middle_m: hard,
                        minimum_middle_m,
                        minimum_air_m: minimum_middle_m - i.offsets.outer_m - layer.offsets.inner_m,
                    });
                }
            }
            stack.layers.push(layer);
        }
    }
    if let Some((id, side)) = inputs.keys().next() {
        return Err(format!("{id} {side:?}: unknown or inactive side"));
    }
    Ok(stack)
}
