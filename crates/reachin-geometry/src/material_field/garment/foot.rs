//! Periodic foot chart on the actual constructor graph. Only source-identical
//! seam copies share a node. Never weld by position or inferred texture UV.
use super::*;
use crate::toe_closure::{BuildTrace, ClipOrigin, SourceRidge};
use std::{collections::BTreeMap, f64::consts::TAU};

fn unit(t: f64) -> DVec2 {
    DVec2::from_angle(t * TAU)
}
fn phase(d: DVec2) -> f64 {
    (d.to_angle() / TAU).rem_euclid(1.)
}

pub(super) fn relax(mesh: &GeneratedMesh, seeds: &mut [Seed], trace: &BuildTrace) -> Vec<usize> {
    let mut first = BTreeMap::new();
    let mut root: Vec<usize> = (0..seeds.len()).collect();
    for (i, origin) in trace.clip_origins.iter().enumerate() {
        if let ClipOrigin::Original { source_vertex, .. } = *origin {
            root[i] = *first.entry(source_vertex).or_insert(i);
        }
    }
    for ridge in &trace.ridges {
        // If a cut destroyed the ring, preserve the original hard join.
        let seam: std::collections::BTreeSet<_> = ridge.vertices.iter().copied().collect();
        for (i, origin) in trace.clip_origins.iter().enumerate() {
            if let ClipOrigin::Original { source_vertex, .. } = origin
                && seam.contains(source_vertex)
            {
                seeds[i].cap = true;
            }
        }
        if let Some(updates) = solve(mesh, seeds, ridge, &first, &root) {
            for (i, &r) in root.iter().enumerate() {
                if let Some(&seed) = updates.get(&r) {
                    seeds[i] = seed;
                }
            }
        }
    }
    root
}

fn solve(
    mesh: &GeneratedMesh,
    seeds: &[Seed],
    ridge: &SourceRidge,
    first: &BTreeMap<u32, usize>,
    root: &[usize],
) -> Option<BTreeMap<usize, Seed>> {
    let ids = |v: &[u32]| {
        v.iter()
            .map(|id| first.get(id).copied())
            .collect::<Option<Vec<_>>>()
    };
    let ring = ids(&ridge.last_ring)?;
    let seam = ids(&ridge.vertices)?;
    if ring.len() < 3 || seam.len() < 3 {
        return None;
    }
    let side = seeds[ring[0]].side?;
    let sign = if side == LegSide::Left { 1. } else { -1. };
    let n = ring.len() as f64;
    // Fit a single phase and orientation to the physical transverse loop.
    // Uniform ordering prevents local geometric wrinkles reversing a turn.
    let xy = |i: usize| {
        let p = seeds[i].p;
        DVec2::new(p.y, sign * p.x)
    };
    let centre = ring.iter().map(|&i| xy(i)).sum::<DVec2>() / n;
    let fit = |dir: f64| {
        ring.iter()
            .enumerate()
            .map(|(k, &i)| unit(-dir * k as f64 / n).rotate(xy(i) - centre))
            .sum::<DVec2>()
    };
    let dir = if fit(1.).length_squared() > fit(-1.).length_squared() {
        1.
    } else {
        -1.
    };
    let shift = phase(fit(dir));
    let mut result = BTreeMap::new();
    for (k, &i) in ring.iter().enumerate() {
        let mut v = seeds[i];
        if v.side != Some(side) {
            return None;
        }
        v.turn = (shift + dir * k as f64 / n).rem_euclid(1.);
        v.s = 0.008;
        v.tip = Some(unit(v.turn));
        v.cap = false;
        result.insert(i, v);
    }
    let a = result.get(&seam[0])?.tip?;
    let b = result.get(seam.last()?)?.tip?;
    for (k, &i) in seam.iter().enumerate().skip(1).take(seam.len() - 2) {
        let mut v = seeds[i];
        v.tip = Some(a.lerp(b, k as f64 / (seam.len() - 1) as f64));
        v.cap = true;
        result.insert(i, v);
    }
    // Dirichlet data at the last toe ring and ankle. A circular average
    // transports phase without a discontinuity at the 0/1 cut.
    let mut edges = vec![Vec::new(); seeds.len()];
    let mut angular = vec![BTreeMap::<usize, f64>::new(); seeds.len()];
    for t in mesh.indices.as_chunks::<3>().0 {
        let tri = t.map(|j| root[j as usize]);
        if tri.iter().any(|&i| seeds[i].side != Some(side)) {
            continue;
        }
        for (k, &i) in tri.iter().enumerate() {
            if seeds[i].s < 0.14 && !result.contains_key(&i) {
                let j = tri[(k + 1) % 3];
                let l = tri[(k + 2) % 3];
                let u = (seeds[j].p - seeds[i].p).normalize_or_zero();
                let v = (seeds[l].p - seeds[i].p).normalize_or_zero();
                let half = u.cross(v).length() / (1. + u.dot(v)).max(1e-12);
                for id in [j, l] {
                    *angular[i].entry(id).or_default() += half.clamp(0.02, 10.);
                }
                edges[i].extend(tri.into_iter().filter(|&j| j != i));
            }
        }
    }
    let mut state: Vec<_> = seeds
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let s = result.get(&i).unwrap_or(v);
            DVec3::new((s.turn * TAU).cos(), (s.turn * TAU).sin(), s.s)
        })
        .collect();
    let mut nodes = Vec::new();
    for (i, row) in edges.iter_mut().enumerate() {
        if row.is_empty() {
            continue;
        }
        row.sort_unstable();
        row.dedup();
        nodes.push(i);
        state[i] = DVec3::ZERO;
    }
    // Inverse edge length avoids assigning a short physical edge as much
    // chart span as a long edge. Blend inverse-length and mean-value
    // weights geometrically to limit high-valence and sliver contributions.
    let weights: Vec<Vec<_>> = edges
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let mut w: Vec<_> = row
                .iter()
                .map(|&j| angular[i][&j].sqrt() / seeds[i].p.distance(seeds[j].p).max(0.001))
                .collect();
            let sum: f64 = w.iter().sum();
            for x in &mut w {
                *x /= sum;
            }
            w
        })
        .collect();
    let average = |i: usize, state: &[DVec3]| {
        edges[i]
            .iter()
            .zip(&weights[i])
            .map(|(&j, &w)| state[j] * w)
            .sum::<DVec3>()
    };
    // Solve three linear harmonic fields. Outer and inner loops must agree
    // on orientation. Singular results are rejected below.
    for _ in 0..1500 {
        let mut change = 0f64;
        for &i in &nodes {
            let next = average(i, &state);
            let delta = next - state[i];
            state[i] += delta * 1.45;
            change = change.max(delta.length_squared());
        }
        if change < 1e-22 {
            break;
        }
    }
    // Disconnected or unconverged components retain the original chart.
    for i in nodes {
        let avg = average(i, &state);
        if state[i].distance(avg) > 1e-7 {
            return None;
        }
        let mut v = seeds[i];
        let d = state[i].truncate();
        if !state[i].is_finite() || d.length_squared() < 1e-18 || state[i].z < 0.00799 {
            return None;
        }
        v.turn = phase(d);
        v.s = state[i].z;
        result.insert(i, v);
    }
    Some(result)
}
