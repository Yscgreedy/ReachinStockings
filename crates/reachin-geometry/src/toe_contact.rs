//! Optional static 3D toe fit. Constructor lineage, not a spatial weld, ties
//! duplicate vertices across charts and levels. All dimensions are metres.
use crate::{
    GeneratedMesh, StockingAssetSet,
    conformal_clearance::{BodySurface, keeps_orientation, motion_may_hit},
    dynamics::{palette_mat4s, skin_point},
    foot_frame::{FootObservation, NeutralBodyFrame, diagnose_neutral_feet},
    mesher::{build_unsolved_observed, recompute_smooth_normals, solve_assets_contact},
    toe_closure::{BuildTrace, ClipOrigin, ConstructorSide, LodDestination, ToeClosureDiagnostic},
};
use glam::{DVec3, Vec3};
use reachin_body::{BodyProfile, evaluate_pose};
use reachin_core::{PoseParams, PosePreset, Recipe};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct CapMap {
    // (constructor id, side index) per retained cap vertex. Cut loop excluded.
    levels: [BTreeMap<u32, (u32, usize)>; 3],
}
impl CapMap {
    pub(crate) fn capture(&mut self, trace: &BuildTrace, maps: [&[Option<LodDestination>]; 2]) {
        for (i, origin) in trace.clip_origins.iter().enumerate() {
            let ClipOrigin::Original {
                source_vertex: id, ..
            } = *origin
            else {
                continue;
            };
            let Some(r) = trace.ridges.iter().find(|r| r.cap_vertices.contains(&id)) else {
                continue;
            };
            let owner = (id, usize::from(r.side == ConstructorSide::NegativeX));
            self.levels[0].insert(i as u32, owner);
            for (lod, map) in maps.iter().enumerate() {
                if let Some(d) = map[i].filter(|d| d.exact) {
                    self.levels[lod + 1].insert(d.vertex, owner);
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ToeFit {
    pub contacts: usize,
    pub spans: usize,
    pub fixed: usize,
    pub iterations: usize,
    pub residual_m: f64,
    pub active_passes: usize,
    pub pinned: usize,
    pub contact_mean_before_m: f64,
    pub contact_mean_after_m: f64,
    pub max_span_move_m: f64,
    /// LOD0 reference area of faces touching at least one generated cap site.
    pub cap_area_m2: f64,
    /// Portion of that area whose triangle actually changed, not a chart coverage.
    pub changed_area_m2: f64,
    pub fallback: Option<&'static str>,
}

#[derive(Clone, Copy, Default)]
struct Site {
    p: DVec3,
    n: DVec3,
    gap: f64,
    limit: f64,
    contact: bool,
    side: usize,
}

const TARGET: f64 = 0.0014;
const PROBE: f64 = 0.010;
const MAX_SPAN: f64 = 0.0016;
const MIN_CLEARANCE: f64 = 0.0001;

fn point(mesh: &GeneratedMesh, i: u32) -> DVec3 {
    Vec3::from(mesh.vertices[i as usize].position).as_dvec3()
}
fn area([a, b, c]: [DVec3; 3]) -> DVec3 {
    (b - a).cross(c - a)
}

struct Domain {
    sites: Vec<Site>,
    ids: BTreeMap<u32, usize>,
    neighbors: Vec<BTreeSet<usize>>,
    bridges: Vec<[DVec3; 2]>,
}

fn domain(
    mesh: &GeneratedMesh,
    map: &CapMap,
    feet: [&FootObservation; 2],
    body: &BodySurface,
) -> Result<Domain, &'static str> {
    let mut sites = vec![];
    let mut ids = BTreeMap::new();
    let mut unique = BTreeMap::new();
    let mut bridges = vec![];
    for foot in feet {
        if foot.fallback.is_some()
            || foot.confidence <= 0.
            || foot.frame.is_none()
            || foot.transition_candidate.is_none()
            || foot.distal_peak_candidates.len() < 2
        {
            return Err("missing reliable bilateral transition or distal witnesses");
        }
        let mut peaks: Vec<_> = foot
            .distal_peak_candidates
            .iter()
            .map(|p| DVec3::from(p.surface_witness_m))
            .collect();
        let lat = DVec3::from(foot.frame.as_ref().unwrap().lateral);
        peaks.sort_by(|a, b| a.dot(lat).total_cmp(&b.dot(lat)));
        bridges.extend(peaks.windows(2).map(|w| [w[0], w[1]]));
    }
    for (&v, &(id, side)) in &map.levels[0] {
        let i = *unique.entry(id).or_insert_with(|| {
            sites.push(Site {
                p: point(mesh, v),
                side,
                ..Site::default()
            });
            sites.len() - 1
        });
        if sites[i].p != point(mesh, v) {
            return Err("divergent seam copies");
        }
        ids.insert(v, i);
    }
    let mut neighbors = vec![BTreeSet::new(); sites.len()];
    let mut rim = vec![false; sites.len()];
    for &f in mesh.indices.as_chunks::<3>().0 {
        let normal = area(f.map(|i| point(mesh, i)));
        for k in 0..3 {
            if let Some(&i) = ids.get(&f[k]) {
                sites[i].n += normal;
                for j in [f[(k + 1) % 3], f[(k + 2) % 3]] {
                    if let Some(&other) = ids.get(&j) {
                        neighbors[i].insert(other);
                    } else {
                        rim[i] = true;
                    }
                }
            }
        }
    }
    // Smooth directions over physical distance, independently of UV sampling density.
    let raw = sites.clone();
    for (i, s) in sites.iter_mut().enumerate() {
        let foot = feet[s.side];
        let frame = foot.frame.as_ref().unwrap();
        let section = foot.transition_candidate.as_ref().unwrap().s_interval_m[1];
        let forward = frame.local_coordinates_m(s.p.to_array())[2];
        if rim[i] || forward <= section || neighbors[i].len() < 3 {
            continue;
        }
        let mut sum = DVec3::ZERO;
        for t in &raw {
            let w = (1. - s.p.distance_squared(t.p) / 0.012f64.powi(2)).max(0.);
            if t.side == s.side && w > 0. {
                sum += w * w * t.n;
            }
        }
        s.n = sum.normalize_or_zero();
        if s.n.dot(raw[i].n) <= 0. {
            continue;
        }
        let (q, normal) = body.closest(s.p);
        s.gap = s.p.distance(q);
        if (s.p - q).dot(normal) <= 0. || s.gap <= TARGET {
            continue;
        }
        // A rolling ball sees exposed peaks. Deep or oblique nearest points
        // cannot pull a bridge into a cleft. Only elastic coupling acts there.
        let center = s.p + PROBE * s.n;
        let (witness, _) = body.closest(center);
        s.contact = (s.p - q).dot(s.n) > 0.8 * s.gap && q.distance(witness) < 0.004;
        let taper = ((forward - section) / 0.015).clamp(0., 1.);
        s.limit = (s.gap - TARGET).min(if s.contact { 0.003 } else { MAX_SPAN }) * taper;
    }
    for side in [0, 1] {
        if !sites
            .iter()
            .any(|s| s.side == side && s.contact && s.limit > 0.)
        {
            return Err("no supported contact core");
        }
    }
    Ok(Domain {
        sites,
        ids,
        neighbors,
        bridges,
    })
}

// Sparse quadratic terms w/2 (sum a_i u_i - target)^2 for inward travel u.
struct Term {
    coeff: Vec<(usize, f64)>,
    target: f64,
    weight: f64,
}

fn relax(d: &Domain, report: &mut ToeFit) -> Result<Vec<f64>, &'static str> {
    let mut terms = vec![];
    for (i, s) in d.sites.iter().enumerate() {
        if s.limit == 0. {
            report.fixed += 1;
        } else if s.contact {
            report.contacts += 1;
            terms.push(Term {
                coeff: vec![(i, 1.)],
                target: s.gap - TARGET,
                weight: 1.,
            });
        } else {
            report.spans += 1;
        }
        let fan = &d.neighbors[i];
        if fan.is_empty() {
            continue;
        }
        let mut bending = vec![(i, 1.)];
        for &j in fan {
            bending.push((j, -1. / fan.len() as f64));
            if j <= i {
                continue;
            }
            let t = d.sites[j];
            let edge = t.p - s.p;
            let dir = edge.normalize_or_zero();
            // Linearized extension relative to a 2% shorter rest edge.
            terms.push(Term {
                coeff: vec![(i, dir.dot(s.n)), (j, -dir.dot(t.n))],
                target: -0.02 * edge.length(),
                weight: 0.5,
            });
            terms.push(Term {
                coeff: vec![(i, 1.), (j, -1.)],
                target: 0.,
                weight: 0.45,
            });
        }
        terms.push(Term {
            coeff: bending,
            target: 0.,
            weight: 0.8,
        });
    }
    let mut bound = vec![0.; d.sites.len()];
    for term in &terms {
        let l1 = term.coeff.iter().map(|(_, a)| a.abs()).sum::<f64>();
        for &(i, a) in &term.coeff {
            bound[i] += a.abs() * term.weight * l1;
        }
    }
    let scale = bound.into_iter().fold(0., f64::max).recip();
    let mut u = vec![0.; d.sites.len()];
    let mut g = u.clone();
    for iter in 1..=1000 {
        g.fill(0.);
        for term in &terms {
            let e = term.coeff.iter().map(|&(i, a)| a * u[i]).sum::<f64>() - term.target;
            for &(i, a) in &term.coeff {
                g[i] += term.weight * a * e;
            }
        }
        let mut residual = 0.0f64;
        for (i, x) in u.iter_mut().enumerate() {
            let next = (*x - scale * g[i]).clamp(0., d.sites[i].limit);
            residual = residual.max((next - *x).abs());
            *x = next;
        }
        report.iterations = iter;
        report.residual_m = residual;
        if residual < 1e-8 {
            return Ok(u);
        }
    }
    Err("projected solve did not converge")
}

type Palette = [glam::Mat4; 16];

fn posed(src: &GeneratedMesh, pal: Option<&Palette>) -> GeneratedMesh {
    let mut m = src.clone();
    if let Some(pal) = pal {
        for v in &mut m.vertices {
            v.position = skin_point(Vec3::from(v.position), &v.joints, &v.weights, pal).to_array();
        }
    }
    m
}

// Merge exact copies for adjacency tests only. Output keeps every chart split.
fn canonical(mesh: &mut GeneratedMesh) {
    let mut ids = BTreeMap::new();
    for i in &mut mesh.indices {
        let key = mesh.vertices[*i as usize].position.map(f32::to_bits);
        *i = *ids.entry(key).or_insert(*i);
    }
}

// #117 publishes a point witness, not source ancestry. Retain every
// eligible original edge rather than silently selecting a coincident one.
const WITNESS_EPSILON_M: f64 = 1e-8;

struct PeakBinding {
    candidates: Vec<(u32, u32, f64)>,
}

fn bind_peak(skin: &GeneratedMesh, p: DVec3) -> Result<PeakBinding, &'static str> {
    let mut edges = BTreeSet::new();
    for f in skin.indices.as_chunks::<3>().0 {
        for k in 0..3 {
            let (i, j) = (f[k], f[(k + 1) % 3]);
            edges.insert((i.min(j), i.max(j)));
        }
    }
    let mut candidates = Vec::new();
    for (i, j) in edges {
        let a = point(skin, i);
        let e = point(skin, j) - a;
        let len = e.length_squared();
        if !len.is_finite() || len <= 0. {
            continue;
        }
        let t = (p - a).dot(e) / len;
        if (-1e-8..=1. + 1e-8).contains(&t)
            && p.distance(a + e * t.clamp(0., 1.)) < WITNESS_EPSILON_M
        {
            candidates.push((i, j, t.clamp(0., 1.)));
        }
    }
    if candidates.is_empty() {
        Err("unregistered peak source edge")
    } else {
        Ok(PeakBinding { candidates })
    }
}

fn transport(binding: &PeakBinding, posed: &GeneratedMesh) -> Result<DVec3, &'static str> {
    let witnesses = binding
        .candidates
        .iter()
        .map(|&(i, j, t)| point(posed, i).lerp(point(posed, j), t))
        .collect::<Vec<_>>();
    for (i, &a) in witnesses.iter().enumerate() {
        if !a.is_finite()
            || witnesses[i + 1..]
                .iter()
                .any(|&b| a.distance(b) > WITNESS_EPSILON_M)
        {
            return Err("ambiguous peak source edge under pose");
        }
    }
    // Candidates are ordered by actual edge IDs, and agree under this pose.
    witnesses
        .first()
        .copied()
        .ok_or("unregistered peak source edge")
}

fn check(
    old: &GeneratedMesh,
    new: &GeneratedMesh,
    pal: Option<&Palette>,
    body: &BodySurface,
    bridges: &[[DVec3; 2]],
    blocked: &mut BTreeSet<u32>,
) -> Result<(), &'static str> {
    let mut a = posed(old, pal);
    let mut b = posed(new, pal);
    canonical(&mut a);
    canonical(&mut b);
    if a.indices != b.indices {
        return Err("seam mismatch");
    }
    let mut changed = vec![];
    'triangle: for (ordinal, &ids) in b.indices.as_chunks::<3>().0.iter().enumerate() {
        let tri = ids.map(|i| point(&a, i));
        let end = ids.map(|i| point(&b, i));
        if tri == end {
            continue;
        }
        let n = area(tri);
        let new_n = area(end);
        if !keeps_orientation(tri, end)
            || new_n.dot(n) < 0.8 * n.length_squared()
            || new_n.length() > 1.2 * n.length()
            || new_n.dot(n) < 0.96 * new_n.length() * n.length()
        {
            blocked.extend(ids);
            continue 'triangle;
        }
        if body.blocks_triangle_motion(tri, end, MIN_CLEARANCE)
            || bridges
                .iter()
                .any(|&[p, q]| motion_may_hit(tri, end, &[p, q, q], 0.0006))
        {
            blocked.extend(ids);
            continue 'triangle;
        }
        changed.push((ordinal, ids, end));
    }
    let shell = BodySurface::new(&b);
    if blocked.is_empty()
        && bridges
            .iter()
            .any(|&[p, q]| shell.blocks_step([p, q, p, q], 0.0006))
    {
        return Err("unverified bridge");
    }
    for (ordinal, ids, t) in changed {
        if shell.final_triangle_hit(ordinal, ids, t) {
            blocked.extend(ids);
        }
    }
    Ok(())
}

// Extend the travel bounds over physical space. Near-coincident ridge
// samples cannot receive unrelated offsets just because their graph is sparse.
fn smooth_field(sites: &[Site], u: &[f64]) -> Vec<DVec3> {
    sites
        .iter()
        .map(|s| {
            if s.limit == 0. {
                return DVec3::ZERO;
            }
            let mut weight = 0.;
            let mut sum = DVec3::ZERO;
            let mut limit = s.limit;
            for (t, &a) in sites.iter().zip(u) {
                if t.side != s.side {
                    continue;
                }
                let r = s.p.distance(t.p);
                if r > 0.024 {
                    continue;
                }
                let w = (-0.5 * (r / 0.006).powi(2)).exp();
                sum += t.n * a * w;
                weight += w;
                limit = limit.min(t.limit + 0.15 * r);
            }
            (sum / weight).clamp_length_max(limit)
        })
        .collect()
}

fn fit(
    body: &dyn BodyProfile,
    assets: &mut StockingAssetSet,
    map: &CapMap,
    report: &mut ToeFit,
) -> Result<(), &'static str> {
    let skin = &assets.body_preview;
    let positions: Vec<_> = skin
        .vertices
        .iter()
        .map(|v| v.position.map(f64::from))
        .collect();
    let obs = diagnose_neutral_feet(
        &positions,
        skin.indices.as_chunks::<3>().0,
        NeutralBodyFrame {
            sagittal_origin_m: [0.; 3],
            up: [0., 1., 0.],
            toward_left: [1., 0., 0.],
        },
    )
    .map_err(|_| "invalid neutral frame")?;
    let collider = BodySurface::new(skin);
    let mut d = domain(&assets.lod0, map, [&obs.left, &obs.right], &collider)?;
    let mut bound_bridges = Vec::new();
    for &[a, b] in &d.bridges {
        bound_bridges.push([bind_peak(skin, a)?, bind_peak(skin, b)?]);
    }
    let mut poses = Vec::new();
    for preset in [
        PosePreset::APose,
        PosePreset::Seated,
        PosePreset::SeatedCrossed,
        PosePreset::HighHeel,
        PosePreset::Squat,
    ] {
        let p = palette_mat4s(&evaluate_pose(
            body.skeleton(),
            &PoseParams {
                preset,
                ..Default::default()
            },
            0.,
        ));
        let target = posed(skin, Some(&p));
        let mut bridges = Vec::new();
        for [a, b] in &bound_bridges {
            bridges.push([transport(a, &target)?, transport(b, &target)?]);
        }
        poses.push((p, BodySurface::new(&target), bridges));
    }
    let old = [&assets.lod0, &assets.lod1, &assets.lod2];
    let lookup: BTreeMap<_, _> = map.levels[0]
        .iter()
        .map(|(v, (id, _))| (*id, d.ids[v]))
        .collect();
    let initial = d.sites.clone();
    for pass in 1..=20 {
        report.active_passes = pass;
        let mut iteration = ToeFit::default();
        let u = relax(&d, &mut iteration)?;
        report.iterations += iteration.iterations;
        report.residual_m = iteration.residual_m;
        if pass == 1 {
            report.contacts = iteration.contacts;
            report.spans = iteration.spans;
            report.fixed = iteration.fixed;
        }
        let shifts = smooth_field(&d.sites, &u);
        let mut pinned = BTreeSet::new();
        let mut any_blocked = false;
        let mut trial = old.map(Clone::clone);
        for (k, m) in trial.iter_mut().enumerate() {
            for (&i, &(id, _)) in &map.levels[k] {
                let &site = lookup.get(&id).ok_or("missing cap source")?;
                let delta = shifts[site];
                if delta.length_squared() > 0. {
                    m.vertices[i as usize].position =
                        (point(old[k], i) - delta).as_vec3().to_array();
                }
            }
            for (pal, tree, bridges) in std::iter::once((None, &collider, &d.bridges))
                .chain(poses.iter().map(|(p, t, b)| (Some(p), t, b)))
            {
                let mut blocked = BTreeSet::new();
                check(old[k], m, pal, tree, bridges, &mut blocked)?;
                any_blocked |= !blocked.is_empty();
                for v in blocked {
                    if let Some((id, _)) = map.levels[k].get(&v) {
                        pinned.insert(lookup[id]);
                    }
                }
            }
        }
        if !pinned.is_empty() {
            for i in pinned {
                if d.sites[i].limit > 0. {
                    // Restrict the offending fan locally, then re-equilibrate
                    // tension. Keep the original contact set for reporting.
                    if shifts[i].length() < 0.00015 || pass >= 12 {
                        report.pinned += 1;
                        d.sites[i].limit = 0.;
                    } else {
                        d.sites[i].limit = 0.5 * shifts[i].length();
                    }
                }
            }
            continue;
        }
        // A changed canonical face can be blocked without a usable exact
        // cap ID (e.g. ambiguous coincident copies). Never treat the lack
        // of a pinnable site as an accepted safety check.
        if any_blocked {
            return Err("blocked face has no exact pinnable cap ancestry");
        }
        let mut before = [0.; 2];
        let mut after = [0.; 2];
        let mut span = 0.0f64;
        for (i, s) in initial.iter().enumerate() {
            if s.limit <= 0. {
                continue;
            }
            if s.contact {
                let p = s.p - shifts[i];
                before[s.side] += s.gap;
                after[s.side] += p.distance(collider.closest(p).0);
            } else {
                span = span.max(shifts[i].length());
            }
        }
        if (0..2).any(|i| after[i] >= before[i]) {
            return Err("no contact improvement");
        }
        for (m, base) in trial.iter_mut().zip(old) {
            recompute_smooth_normals(m);
            for (v, initial) in m.vertices.iter_mut().zip(&base.vertices) {
                if v.position == initial.position {
                    *v = *initial;
                }
            }
        }

        for &f in old[0].indices.as_chunks::<3>().0 {
            if f.iter().any(|v| d.ids.contains_key(v)) {
                let points = f.map(|v| point(old[0], v));
                let size = area(points).length() * 0.5;
                report.cap_area_m2 += size;
                if points != f.map(|v| point(&trial[0], v)) {
                    report.changed_area_m2 += size;
                }
            }
        }
        report.contact_mean_before_m = before.iter().sum::<f64>() / report.contacts as f64;
        report.contact_mean_after_m = after.iter().sum::<f64>() / report.contacts as f64;
        report.max_span_move_m = span;
        [assets.lod0, assets.lod1, assets.lod2] = trial;
        return Ok(());
    }
    Err("active set did not stabilize")
}

/// Generate all three static LODs with a shared, bounded toe displacement.
/// Any unsupported input or failed safety check keeps the entire original set.
pub fn generate_with_toe_contact(
    recipe: &Recipe,
    body: &dyn BodyProfile,
) -> (StockingAssetSet, ToeFit) {
    let mut map = CapMap::default();
    let mut diagnostic = ToeClosureDiagnostic::default();
    let mut assets = build_unsolved_observed(recipe, body, Some(&mut diagnostic), Some(&mut map));
    solve_assets_contact(recipe, &mut assets);
    let mut report = ToeFit::default();
    report.fallback = if recipe.silhouette.open_toe || diagnostic.ridges.len() != 2 {
        Some("no bilateral closed cap")
    } else {
        fit(body, &mut assets, &map, &mut report).err()
    };
    (assets, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_body::BodySource;
    use reachin_core::{BuiltinMannequin, CutType};
    fn fixture(name: &str, positions: &[[f32; 3]], indices: &[u32]) -> GeneratedMesh {
        let vertices = positions
            .iter()
            .map(|&position| crate::GarmentVertex {
                position,
                normal: [0., 0., 1.],
                tangent: [1., 0., 0., 1.],
                uv: [0.; 2],
                stretch: 1.,
                s_param: 0.,
                joints: [0; 4],
                weights: [1., 0., 0., 0.],
            })
            .collect();
        GeneratedMesh {
            name: name.into(),
            vertices,
            indices: indices.to_vec(),
            quads: vec![],
            squish_morph_deltas: vec![],
        }
    }

    fn fixture_mm(name: &str, positions: &[[f32; 3]], indices: &[u32]) -> GeneratedMesh {
        fixture(
            name,
            &positions
                .iter()
                .map(|p| p.map(|x| x * 0.001))
                .collect::<Vec<_>>(),
            indices,
        )
    }

    #[test]
    fn synchronous_guard_blocks_reported_shared_edge_midpath_collision() {
        let old = fixture_mm(
            "start",
            &[[0., 0., 0.], [15., 0., 0.], [0., 18., 0.], [15., -18., 0.]],
            &[0, 1, 2, 1, 0, 3],
        );
        let new = fixture_mm(
            "end",
            &[
                [0., 0.8, 2.],
                [15., -0.8, 2.],
                [0., 18., 2.],
                [15., -18., 2.],
            ],
            &old.indices,
        );
        let obstacle = fixture_mm(
            "obstacle",
            &[[7.49, -0.01, 1.], [7.51, -0.01, 1.], [7.5, 0.02, 1.]],
            &[0, 1, 2],
        );
        let collider = BodySurface::new(&obstacle);
        let mut blocked = BTreeSet::new();
        check(&old, &new, None, &collider, &[], &mut blocked).unwrap();
        assert_eq!(blocked, BTreeSet::from([0, 1, 2, 3]));
    }

    #[test]
    fn final_incident_guard_detects_shared_vertex_interior_overlap() {
        let old = fixture_mm(
            "start",
            &[
                [0., 0., 0.],
                [10., 0., 0.],
                [10., 1., 0.],
                [10., 1.1, 0.],
                [10., 2.1, 0.],
            ],
            &[0, 1, 2, 0, 3, 4],
        );
        let new = fixture_mm(
            "end",
            &[
                [0., 0., 0.],
                [10., 0.5, 0.],
                [10., 1.5, 0.],
                [10., 1.1, 0.],
                [10., 2.1, 0.],
            ],
            &old.indices,
        );
        let body = fixture(
            "far",
            &[[0., 0., 1.], [1., 0., 1.], [0., 1., 1.]],
            &[0, 1, 2],
        );
        let shell = BodySurface::new(&new);
        let ids = [0, 1, 2];
        let tri = ids.map(|i| point(&new, i));
        assert!(!shell.nonincident_hit(ids, tri)); // #110 old guard's limitation remains isolated
        assert!(shell.final_triangle_hit(0, ids, tri));
        let before = BodySurface::new(&old);
        assert!(!before.final_triangle_hit(0, ids, ids.map(|i| point(&old, i))));
        let mut blocked = BTreeSet::new();
        check(
            &old,
            &new,
            None,
            &BodySurface::new(&body),
            &[],
            &mut blocked,
        )
        .unwrap();
        assert_eq!(blocked, BTreeSet::from(ids));
        let duplicate = fixture_mm(
            "duplicate",
            &[[0., 0., 0.], [10., 0., 0.], [10., 1., 0.]],
            &[0, 1, 2, 0, 1, 2],
        );
        assert!(BodySurface::new(&duplicate).final_triangle_hit(
            0,
            ids,
            ids.map(|i| point(&duplicate, i))
        ));
    }

    #[test]
    fn peak_binding_fails_closed_on_differently_skinned_coincident_edges() {
        let mut old = fixture_mm(
            "crossed edges",
            &[
                [-10., 0., 0.],
                [10., 0., 0.],
                [0., 0., 10.],
                [0., -10., 0.],
                [0., 10., 0.],
                [0., 0., -10.],
            ],
            &[0, 1, 2, 3, 4, 5],
        );
        let mut posed = old.clone();
        for v in &mut posed.vertices[..3] {
            v.position[2] += 0.01;
        }
        let a = bind_peak(&old, DVec3::ZERO).unwrap();
        assert_eq!(a.candidates.len(), 2);
        assert_eq!(
            transport(&a, &posed),
            Err("ambiguous peak source edge under pose")
        );
        old.indices = [3, 4, 5, 0, 1, 2].into();
        let b = bind_peak(&old, DVec3::ZERO).unwrap();
        assert_eq!(a.candidates, b.candidates);
        assert_eq!(
            transport(&b, &posed),
            Err("ambiguous peak source edge under pose")
        );
        for v in &mut posed.vertices[3..] {
            v.position[2] += 0.01;
        }
        assert!(
            transport(&b, &posed)
                .unwrap()
                .distance(DVec3::new(0., 0., 0.01))
                < WITNESS_EPSILON_M
        );
        assert!(bind_peak(&old, DVec3::splat(1.)).is_err());
    }

    #[test]
    fn actual_caps() {
        for m in BuiltinMannequin::ALL {
            let b = BodySource::Bundled(m).load().unwrap();
            let mut r = Recipe::default();
            r.pose.mannequin = m;
            r.silhouette.cut_type = CutType::Pantyhose;
            r.silhouette.s_end = 0.90;
            r.silhouette.thigh_squish = 0.;
            r.silhouette.open_toe = false;
            let baseline = crate::generate_stocking_assets_for_body(&r, b.as_ref());
            let start = std::time::Instant::now();
            let (out, report) = generate_with_toe_contact(&r, b.as_ref());
            eprintln!("{m:?} {:?} {report:?}", start.elapsed());
            let supported = m != BuiltinMannequin::Cc0FemaleGeneric;
            if supported {
                assert!(report.fallback.is_none());
                assert!(report.contacts > 0 && report.spans > 0 && report.fixed > 0);
                assert!(report.max_span_move_m <= MAX_SPAN + 1e-9);
                assert!(report.contact_mean_after_m < report.contact_mean_before_m);
                assert!(report.changed_area_m2 > 0. && report.changed_area_m2 < report.cap_area_m2);
                assert!(report.residual_m < 1e-8);
            } else {
                assert_eq!(
                    report.fallback,
                    Some("missing reliable bilateral transition or distal witnesses")
                );
            }
            for (a, b) in [
                (&baseline.lod0, &out.lod0),
                (&baseline.lod1, &out.lod1),
                (&baseline.lod2, &out.lod2),
            ] {
                assert_eq!(a.indices, b.indices);
                assert_eq!(a.vertices.len(), b.vertices.len());
                let mut moved = [0; 2];
                for (x, y) in a.vertices.iter().zip(&b.vertices) {
                    if x.position != y.position {
                        assert!(x.position[1] < 0.12 && x.position[2] > 0.12);
                        moved[usize::from(x.position[0] < 0.)] += 1;
                        assert_eq!(
                            (x.uv, x.weights, x.joints, x.stretch, x.s_param),
                            (y.uv, y.weights, y.joints, y.stretch, y.s_param)
                        );
                    } else {
                        assert_eq!(bytemuck::bytes_of(x), bytemuck::bytes_of(y));
                    }
                }
                assert!(moved.into_iter().all(|count| (count > 0) == supported));
            }
        }
    }

    #[test]
    fn open_toe_is_unchanged() {
        let b = BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard)
            .load()
            .unwrap();
        let mut r = Recipe::default();
        r.silhouette.open_toe = true;
        let old = crate::generate_stocking_assets_for_body(&r, b.as_ref());
        let (new, report) = generate_with_toe_contact(&r, b.as_ref());
        assert_eq!(report.fallback, Some("no bilateral closed cap"));
        assert_eq!(old.lod0.indices, new.lod0.indices);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&old.lod0.vertices),
            bytemuck::cast_slice::<_, u8>(&new.lod0.vertices)
        );
    }
    #[test]
    fn protected_chord_detects_interior_dip() {
        let sweep = [DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::Y];
        let a = DVec3::new(0.25, 0.25, -0.001);
        let b = DVec3::new(0.25, 0.25, 0.001);
        assert!(crate::conformal_clearance::within_margin(
            &sweep,
            &[a, b, b],
            0.0006
        ));
        assert!(!crate::conformal_clearance::within_margin(
            &sweep,
            &[b, b + DVec3::X, b],
            0.0006
        ));
    }
}
