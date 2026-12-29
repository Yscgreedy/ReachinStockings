//! Optional source-address artifact for an exact bundled neutral LOD0 snapshot.
//!
//! An authored Q24 chart map is a separate geometric sampling address, not a
//! knitted rest pattern. This validator does not generate a seam, compute
//! material strain, modify the garment, write a texture or apply a host graph.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::Path,
};

use glam::{DVec2, DVec3};
use reachin_body::{BodySource, Skeleton};
use reachin_core::Recipe;
use reachin_geometry::{
    GarmentVertex, GeneratedMesh, generate_stocking_assets_for_body,
    style_topology::inspect_style_topology,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{ChartRoughness, MAX_FACES, validate_scope, vertex_domain};
use crate::regional_fit::sha;

pub const MAX_MAP_BYTES: usize = 4 * 1024 * 1024;
const MAX_CHARTS: usize = 16;
const MAX_TOTAL_TEXELS: u64 = 8 * 1024 * 1024;
const MAX_PAIR_WORK: u64 = 4_000_000;
const MAX_RASTER_WORK: u64 = 32_000_000;
const Q: u32 = 1 << 24;
type Point = [u32; 2];
type Tri = [Point; 3];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Source {
    body: String,
    resolved_recipe_sha256: String,
    raw_vertex_sha256: String,
    raw_index_sha256: String,
    body_vertices_sha256: String,
    body_indices_sha256: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Map {
    schema: String,
    source: Source,
    charts: Vec<Chart>,
    /// Canonical raw physical representative IDs of *every* two-face edge
    /// whose chart or chart-corner IDs differ at either end. Strict sorted order.
    seams: Vec<[u32; 2]>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Chart {
    id: String,
    resolution: u32,
    uv_q24: Vec<Point>,
    /// Each record is [raw face ordinal, raw corner0/1/2, chart corner0/1/2]
    /// in actual generated LOD0 winding. No inferred corner permutation.
    faces: Vec<[u32; 7]>,
}

fn edge(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

fn source_mesh(recipe: &Recipe, bytes: &[u8]) -> Result<(GeneratedMesh, Source), String> {
    validate_scope(recipe, ChartRoughness::default())?;
    if !cfg!(target_endian = "little") {
        return Err("source-address requires little-endian source encoding".into());
    }
    let body = BodySource::Bundled(recipe.pose.mannequin).load()?;
    let skeleton = Skeleton::ue5_lower_body_reference();
    if !body
        .skeleton()
        .joints
        .iter()
        .map(|j| &j.name)
        .eq(skeleton.joints.iter().map(|j| &j.name))
    {
        return Err("source-address requires the exact bundled lower-body joint ordering".into());
    }
    let assets = generate_stocking_assets_for_body(recipe, body.as_ref());
    let mesh = assets.lod0;
    if !inspect_style_topology(&mesh, &recipe.silhouette).matches_style()
        || mesh.squish_morph_deltas.iter().flatten().any(|&d| d != 0.)
        || mesh.indices.is_empty()
        || !mesh.indices.len().is_multiple_of(3)
        || mesh.tri_count() > MAX_FACES
        || mesh.vertices.len() > 3 * MAX_FACES
    {
        return Err(
            "source-address requires bounded neutral style-correct closed garment geometry".into(),
        );
    }
    let source = Source {
        body: recipe.pose.mannequin.id().into(),
        resolved_recipe_sha256: sha(bytes),
        raw_vertex_sha256: sha(bytemuck::cast_slice(&mesh.vertices)),
        raw_index_sha256: sha(bytemuck::cast_slice(&mesh.indices)),
        body_vertices_sha256: sha(bytemuck::cast_slice(&assets.body_preview.vertices)),
        body_indices_sha256: sha(bytemuck::cast_slice(&assets.body_preview.indices)),
    };
    Ok((mesh, source))
}

fn same_neutral_copy(a: &GarmentVertex, b: &GarmentVertex) -> bool {
    let du = f64::from(a.uv[0]) - f64::from(b.uv[0]);
    // Exact numeric neutral geometry/skin agreement; only the known periodic U
    // addition is allowed a small f32 round-trip error. No proximity welding.
    a.position == b.position
        && a.normal == b.normal
        && a.joints == b.joints
        && a.weights == b.weights
        && a.stretch == b.stretch
        && a.s_param == b.s_param
        && a.uv[1] == b.uv[1]
        && (du - du.round()).abs() <= 2e-6
}

fn copy_groups(mesh: &GeneratedMesh) -> Result<(Vec<u32>, Vec<Vec<u32>>), String> {
    let mut first = BTreeMap::<[u32; 3], u32>::new();
    let mut groups = BTreeMap::<u32, Vec<u32>>::new();
    let mut reps = Vec::with_capacity(mesh.vertices.len());
    for (i, v) in mesh.vertices.iter().enumerate() {
        vertex_domain(v)?; // existing strict neutral coordinates and skin range
        let key = v.position.map(|x| if x == 0. { 0 } else { x.to_bits() });
        let rep = *first.entry(key).or_insert(i as u32);
        if !same_neutral_copy(v, &mesh.vertices[rep as usize]) {
            return Err(format!(
                "source-address ambiguous exact coordinate copy at raw vertex {i}"
            ));
        }
        reps.push(rep);
        groups.entry(rep).or_default().push(i as u32);
    }
    Ok((reps, groups.into_values().filter(|g| g.len() > 1).collect()))
}

#[derive(Default)]
struct Work {
    pair_visits: u64,
    pair_exact_tests: u64,
    raster_visits: u64,
}

fn orient(a: Point, b: Point, c: Point) -> i128 {
    let ([ax, ay], [bx, by], [cx, cy]) = (a.map(i128::from), b.map(i128::from), c.map(i128::from));
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn centroid_inside(t: Tri, double_area: i128) -> bool {
    let q = t.map(|p| p.map(|v| i128::from(v) * 3));
    let centroid = [
        t.iter().map(|p| i128::from(p[0])).sum(),
        t.iter().map(|p| i128::from(p[1])).sum(),
    ];
    let o = |a: [i128; 2], b: [i128; 2], c: [i128; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    (0..3).all(|i| o(q[i], q[(i + 1) % 3], centroid) == 3 * double_area)
}

/// Exact separating axes of two positive-area, CCW integer triangles.
/// Distinct chart vertex IDs may not touch even at one point. Incident
/// triangles may meet at their common declared vertex/edge and nowhere else.
fn pair_legal(a: Tri, b: Tri, ia: [u32; 3], ib: [u32; 3]) -> bool {
    let mut interior = true;
    for (first, second) in [(a, b), (b, a)] {
        for k in 0..3 {
            let side = second
                .map(|p| orient(first[k], first[(k + 1) % 3], p))
                .into_iter()
                .max()
                .unwrap();
            if side < 0 {
                return true;
            } // strictly separated closed triangles
            if side == 0 {
                interior = false;
            }
        }
    }
    if interior {
        return false;
    }
    // Closed boundary contact must be the identical declared chart vertex or
    // edge. Non-shared endpoint on the other triangle is a foreign contact.
    if !ia.iter().any(|id| ib.contains(id)) {
        return false;
    }
    for (first, second, fi, si) in [(a, b, ia, ib), (b, a, ib, ia)] {
        for k in 0..3 {
            if !si.contains(&fi[k])
                && (0..3).all(|j| orient(second[j], second[(j + 1) % 3], first[k]) >= 0)
            {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: Point,
    hi: Point,
}
fn bounds(t: Tri) -> Bounds {
    Bounds {
        lo: std::array::from_fn(|i| t.iter().map(|p| p[i]).min().unwrap()),
        hi: std::array::from_fn(|i| t.iter().map(|p| p[i]).max().unwrap()),
    }
}

fn certify_uv(uv: &[Point], faces: &[[u32; 3]], work: &mut Work) -> Result<Vec<Tri>, String> {
    let triangles: Vec<Tri> = faces.iter().map(|f| f.map(|i| uv[i as usize])).collect();
    for (i, &tri) in triangles.iter().enumerate() {
        let area = orient(tri[0], tri[1], tri[2]);
        if area <= 0 || !centroid_inside(tri, area) {
            return Err(format!(
                "source-address nonpositive Q24 chart triangle or inverse {i}"
            ));
        }
    }
    let bbox: Vec<_> = triangles.iter().copied().map(bounds).collect();
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_unstable_by_key(|&i| (bbox[i].lo[0], i));
    let mut active: Vec<usize> = Vec::new();
    for i in order {
        // Traversal and active-list removal are both included in the visit bound.
        work.pair_visits += active.len() as u64;
        if work.pair_visits > MAX_PAIR_WORK {
            return Err("source-address pair work budget exceeded".into());
        }
        active.retain(|&j| bbox[j].hi[0] >= bbox[i].lo[0]);
        work.pair_visits += active.len() as u64;
        if work.pair_visits > MAX_PAIR_WORK {
            return Err("source-address pair work budget exceeded".into());
        }
        for &j in &active {
            if bbox[j].hi[1] < bbox[i].lo[1] || bbox[i].hi[1] < bbox[j].lo[1] {
                continue;
            }
            work.pair_exact_tests += 1;
            if !pair_legal(triangles[i], triangles[j], faces[i], faces[j]) {
                return Err(format!(
                    "source-address Q24 overlap or foreign contact at chart triangles {i}/{j}"
                ));
            }
        }
        active.push(i);
    }
    Ok(triangles)
}

#[derive(Clone, Copy)]
struct EdgeUse {
    face: usize,
    forward: bool,
}
/// The link of an interior vertex in an indexed triangulated disk is one
/// cycle; the link of a boundary vertex is one path. Merely counting edge
/// incidences, disk Euler characteristic and boundary loops is not enough
/// to certify a single local fan.
fn single_vertex_fan(link: &[[u32; 2]], boundary: bool) -> bool {
    let mut graph = BTreeMap::<u32, Vec<u32>>::new();
    let mut seen = BTreeSet::new();
    for &[a, b] in link {
        if a == b || !seen.insert(edge(a, b)) {
            return false;
        }
        graph.entry(a).or_default().push(b);
        graph.entry(b).or_default().push(a);
    }
    if graph.len() < if boundary { 2 } else { 3 } {
        return false;
    }
    let mut endpoints = 0;
    for neighbors in graph.values() {
        match neighbors.len() {
            1 => endpoints += 1,
            2 => (),
            _ => return false,
        }
    }
    if endpoints != if boundary { 2 } else { 0 } {
        return false;
    }
    let start = *graph.keys().next().unwrap();
    let mut visited = BTreeSet::from([start]);
    let mut stack = vec![start];
    while let Some(i) = stack.pop() {
        for &j in &graph[&i] {
            if visited.insert(j) {
                stack.push(j);
            }
        }
    }
    visited.len() == graph.len()
}

fn disk_topology(faces: &[[u32; 3]], vertices: usize) -> Result<(), String> {
    let mut edges = BTreeMap::<[u32; 2], Vec<EdgeUse>>::new();
    let mut seen = BTreeSet::new();
    let mut links = vec![Vec::new(); vertices];
    for (i, f) in faces.iter().enumerate() {
        let mut sorted = *f;
        sorted.sort_unstable();
        if sorted[0] == sorted[1] || sorted[1] == sorted[2] || !seen.insert(sorted) {
            return Err("source-address duplicated or degenerate chart topology face".into());
        }
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            let Some(link) = links.get_mut(a as usize) else {
                return Err("source-address invalid chart vertex ID".into());
            };
            link.push([b, f[(k + 2) % 3]]);
            let e = edges.entry(edge(a, b)).or_default();
            if e.len() == 2 {
                return Err("source-address nonmanifold chart edge".into());
            }
            e.push(EdgeUse {
                face: i,
                forward: a < b,
            });
        }
    }
    let mut adj = vec![Vec::new(); faces.len()];
    let mut next = BTreeMap::<u32, u32>::new();
    let mut incoming = BTreeSet::new();
    for (&[a, b], uses) in &edges {
        match uses.as_slice() {
            [first, second] => {
                if first.forward == second.forward {
                    return Err("source-address inconsistent chart winding".into());
                }
                adj[first.face].push(second.face);
                adj[second.face].push(first.face);
            }
            [one] => {
                let (start, end) = if one.forward { (a, b) } else { (b, a) };
                if next.insert(start, end).is_some() || !incoming.insert(end) {
                    return Err("source-address chart boundary is not a simple loop".into());
                }
            }
            _ => unreachable!(),
        }
    }
    if vertices as i64 - edges.len() as i64 + faces.len() as i64 != 1
        || next.is_empty()
        || next.len() != incoming.len()
        || next.keys().any(|v| !incoming.contains(v))
    {
        return Err("source-address each chart must be a connected disk".into());
    }
    for (id, link) in links.iter().enumerate() {
        if !single_vertex_fan(link, next.contains_key(&(id as u32))) {
            return Err(format!("source-address nonmanifold chart vertex fan {id}"));
        }
    }
    let start = *next.keys().next().unwrap();
    let mut current = start;
    let mut boundary = 0;
    loop {
        current = next[&current];
        boundary += 1;
        if current == start {
            break;
        }
        if boundary > next.len() {
            return Err("source-address invalid boundary loop".into());
        }
    }
    if boundary != next.len() {
        return Err("source-address multiple chart boundary loops".into());
    }
    let mut stack = vec![0usize];
    let mut visited = vec![false; faces.len()];
    visited[0] = true;
    while let Some(i) = stack.pop() {
        for &j in &adj[i] {
            if !visited[j] {
                visited[j] = true;
                stack.push(j);
            }
        }
    }
    if visited.iter().any(|&v| !v) {
        return Err("source-address disconnected chart faces".into());
    }
    Ok(())
}

fn raster(
    triangles: &[Tri],
    ordinals: &[u32],
    resolution: u32,
    work: &mut Work,
) -> Result<Value, String> {
    let step = Q / resolution;
    let mut owner = vec![u32::MAX; (resolution as usize).pow(2)];
    let mut counts = Vec::with_capacity(triangles.len());
    for (&tri, &ordinal) in triangles.iter().zip(ordinals) {
        let area = orient(tri[0], tri[1], tri[2]);
        let b = bounds(tri);
        let lo = b.lo.map(|x| (x / step).saturating_sub(1));
        let hi = b.hi.map(|x| (x / step + 2).min(resolution));
        work.raster_visits += u64::from(hi[0] - lo[0]) * u64::from(hi[1] - lo[1]);
        if work.raster_visits > MAX_RASTER_WORK {
            return Err("source-address raster work budget exceeded".into());
        }
        let mut count = 0u32;
        let include = |a: Point, b: Point, e: i128| {
            // Deterministic half-open edge ownership with opposite-directed edge ties.
            e > 0 || (e == 0 && (b[1] > a[1] || (b[1] == a[1] && b[0] < a[0])))
        };
        for y in lo[1]..hi[1] {
            for x in lo[0]..hi[0] {
                let point = [x * step + step / 2, y * step + step / 2];
                let e = [
                    orient(tri[1], tri[2], point),
                    orient(tri[2], tri[0], point),
                    orient(tri[0], tri[1], point),
                ];
                if !(0..3).all(|k| include(tri[(k + 1) % 3], tri[(k + 2) % 3], e[k])) {
                    continue;
                }
                // Exact rational point -> face barycentrics -> point replay.
                if e.iter().sum::<i128>() != area
                    || e.iter().any(|&v| v < 0)
                    || (0..2).any(|k| {
                        (0..3).map(|i| i128::from(tri[i][k]) * e[i]).sum::<i128>()
                            != i128::from(point[k]) * area
                    })
                {
                    return Err("source-address sampled inverse arithmetic disagreement".into());
                }
                let slot = &mut owner[(y * resolution + x) as usize];
                if *slot != u32::MAX {
                    return Err("source-address ambiguous texel owner".into());
                }
                *slot = ordinal;
                count += 1;
            }
        }
        if count == 0 {
            return Err(format!(
                "source-address raw face {ordinal} has no sample at {resolution}x{resolution}"
            ));
        }
        counts.push(count);
    }
    let covered = counts.iter().map(|&n| u64::from(n)).sum::<u64>();
    let mut sorted = counts.clone();
    sorted.sort_unstable();
    let q = |p: f64| sorted[(p * (sorted.len() - 1) as f64).floor() as usize];
    Ok(json!({
        "resolution":resolution, "covered_texels":covered,
        "uncovered_texels":u64::from(resolution).pow(2)-covered,
        "all_faces_sampled":true, "sampled_unique_rational_inverse_count":covered,
        "sample_counts":ordinals.iter().zip(&counts).map(|(&f,&n)|[f,n]).collect::<Vec<_>>(),
        "samples_per_face":{"min":sorted[0],"p05":q(0.05),"p50":q(0.5),"p95":q(0.95),"max":sorted.last().unwrap()},
        "texel_owner_u32_le_sha256":sha(bytemuck::cast_slice(&owner)),
        "texel_owner_order":"increasing_local_chart_v_then_u_uncovered_u32_max",
    }))
}

fn geometric_condition(mesh: &GeneratedMesh, raw: [u32; 3], uv: Tri) -> Result<f64, String> {
    let p = raw.map(|i| DVec3::from_array(mesh.vertices[i as usize].position.map(f64::from)));
    let a = p[1] - p[0];
    let b = p[2] - p[0];
    let x = a.length();
    let h = a.cross(b).length() / x;
    let z = a.dot(b) / x;
    if !x.is_finite() || !h.is_finite() || x <= 0. || h <= 0. {
        return Err("source-address degenerate neutral geometry".into());
    }
    let q = uv.map(|a| DVec2::from_array(a.map(|n| f64::from(n) / f64::from(Q))));
    let du = q[1] - q[0];
    let dv = q[2] - q[0];
    let c0 = du / x;
    let c1 = (dv - du * (z / x)) / h;
    let trace = c0.length_squared() + c1.length_squared();
    let det = c0.perp_dot(c1).abs();
    let lambda = (trace + (trace * trace - 4. * det * det).max(0.).sqrt()) / 2.;
    let condition = lambda / det;
    if !condition.is_finite() || det <= 0. {
        return Err("source-address unrepresentable geometric distortion".into());
    }
    Ok(condition.max(1.))
}

#[derive(Clone, Copy)]
struct Assignment {
    chart: usize,
    corners: [u32; 3],
    physical: [u32; 3],
}

fn actual_seams(assign: &[Option<Assignment>]) -> Result<Vec<[u32; 2]>, String> {
    // Compare two incident actual source face edges in canonical physical
    // representative order. Chart ID or either endpoint instance change
    // means a declared address seam, not a manufacturing panel seam.
    let mut edges = BTreeMap::<[u32; 2], Vec<(usize, [u32; 2], bool)>>::new();
    for a in assign {
        let a = a.ok_or("source-address incomplete face assignment")?;
        for k in 0..3 {
            let n = (k + 1) % 3;
            let p = a.physical[k];
            let q = a.physical[n];
            if p == q {
                return Err("source-address collapsed physical source edge".into());
            }
            let forward = p < q;
            let mapped = if forward {
                [a.corners[k], a.corners[n]]
            } else {
                [a.corners[n], a.corners[k]]
            };
            let uses = edges.entry(edge(p, q)).or_default();
            if uses.len() == 2 {
                return Err("source-address nonmanifold physical source edge".into());
            }
            uses.push((a.chart, mapped, forward));
        }
    }
    let mut seams = Vec::new();
    for (e, uses) in edges {
        if let [a, b] = uses.as_slice() {
            if a.2 == b.2 {
                return Err("source-address inconsistent physical source winding".into());
            }
            if a.0 != b.0 || a.1 != b.1 {
                seams.push(e);
            }
        }
    }
    Ok(seams)
}

fn preflight(map: &Map) -> Result<u64, String> {
    if map.schema != "reachin-source-address-map.v1"
        || map.charts.is_empty()
        || map.charts.len() > MAX_CHARTS
        || map.seams.len() > 3 * MAX_FACES
    {
        return Err("unsupported source-address schema or chart bounds".into());
    }
    let mut total_texels = 0u64;
    let mut total_faces = 0usize;
    let mut prior_id: Option<&str> = None;
    for chart in &map.charts {
        if chart.id.is_empty()
            || chart.id.len() > 64
            || !chart
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
            || prior_id.is_some_and(|id| id >= chart.id.as_str())
        {
            return Err(
                "source-address chart IDs must be unique sorted bounded identifiers".into(),
            );
        }
        prior_id = Some(&chart.id);
        if !matches!(chart.resolution, 256 | 512 | 1024)
            || chart.faces.is_empty()
            || chart.faces.len() > MAX_FACES
            || chart.uv_q24.is_empty()
            || chart.uv_q24.len() > 3 * chart.faces.len()
        {
            return Err("source-address invalid chart size or resolution".into());
        }
        total_texels += u64::from(chart.resolution).pow(2);
        total_faces += chart.faces.len();
        if total_texels > MAX_TOTAL_TEXELS {
            return Err("source-address total texel budget exceeded".into());
        }
        if total_faces > MAX_FACES {
            return Err("source-address total face budget exceeded".into());
        }
    }
    if map.seams.iter().any(|s| s[0] >= s[1]) || map.seams.windows(2).any(|w| w[0] >= w[1]) {
        return Err("source-address seams must be unique sorted representative edge pairs".into());
    }
    Ok(total_texels)
}

fn validate_layout(mesh: &GeneratedMesh, map: &Map) -> Result<Value, String> {
    let total_texels = preflight(map)?;
    let (reps, copies) = copy_groups(mesh)?;
    let source = mesh.indices.as_chunks::<3>().0;
    let mut assign = vec![None; source.len()];
    let mut work = Work::default();
    let mut total_covered = 0u64;
    let mut total_corners = 0usize;
    let mut reports = Vec::new();
    for (ci, chart) in map.charts.iter().enumerate() {
        if chart.faces.len() > source.len() {
            return Err("source-address chart exceeds actual source face count".into());
        }
        total_corners += 3 * chart.faces.len();
        if total_corners > 3 * source.len() {
            return Err("source-address duplicate or unbounded source faces".into());
        }
        let mut unique_uv = BTreeSet::new();
        if chart
            .uv_q24
            .iter()
            .any(|p| p.iter().any(|&v| v > Q) || !unique_uv.insert(*p))
        {
            return Err("source-address out-of-range or duplicate Q24 vertex coordinates".into());
        }
        let mut vertex_source = vec![None; chart.uv_q24.len()];
        let mut raw = Vec::with_capacity(chart.faces.len());
        let mut corners = Vec::with_capacity(chart.faces.len());
        let mut ordinals = Vec::with_capacity(chart.faces.len());
        for &[f, r0, r1, r2, c0, c1, c2] in &chart.faces {
            let r = [r0, r1, r2];
            let c = [c0, c1, c2];
            let fi = f as usize;
            if ordinals.last().is_some_and(|&prev| prev >= f)
                || source.get(fi) != Some(&r)
                || assign.get(fi).is_none_or(Option::is_some)
                || r.iter().any(|&v| v as usize >= reps.len())
                || c.iter().any(|&v| v as usize >= vertex_source.len())
            {
                return Err(
                    "source-address unknown, duplicate or reordered source face/corner".into(),
                );
            }
            let physical = r.map(|j| reps[j as usize]);
            for k in 0..3 {
                let slot = &mut vertex_source[c[k] as usize];
                if slot.is_some_and(|id| id != physical[k]) {
                    return Err(
                        "source-address chart vertex aliases distinct physical source corners"
                            .into(),
                    );
                }
                *slot = Some(physical[k]);
            }
            assign[fi] = Some(Assignment {
                chart: ci,
                corners: c,
                physical,
            });
            ordinals.push(f);
            raw.push(r);
            corners.push(c);
        }
        if vertex_source.iter().any(Option::is_none) {
            return Err("source-address unreferenced chart vertex".into());
        }
        disk_topology(&corners, chart.uv_q24.len()).map_err(|e| format!("{}: {e}", chart.id))?;
        let uv = certify_uv(&chart.uv_q24, &corners, &mut work)
            .map_err(|e| format!("{}: {e}", chart.id))?;
        let sampling = raster(&uv, &ordinals, chart.resolution, &mut work)
            .map_err(|e| format!("{}: {e}", chart.id))?;
        total_covered += sampling["covered_texels"]
            .as_u64()
            .expect("generated covered count");
        let mut conditions = raw
            .iter()
            .copied()
            .zip(uv.iter().copied())
            .map(|(r, u)| geometric_condition(mesh, r, u))
            .collect::<Result<Vec<_>, _>>()?;
        conditions.sort_unstable_by(f64::total_cmp);
        let q = |v: f64| conditions[(v * (conditions.len() - 1) as f64).floor() as usize];
        reports.push(json!({
            "chart_id":chart.id,"triangles":chart.faces.len(),"chart_vertices":chart.uv_q24.len(),
            "connected_disk":true,"continuous_exact_q24_inverse":true,
            "exact_rational_centroid_inverse_count":chart.faces.len(),
            "chart_vertex_raw_representatives":vertex_source.into_iter().flatten().collect::<Vec<_>>(),
            "sampling":sampling,
            "geometric_condition_neutral_to_address":{"min":q(0.),"p50":q(0.5),"p95":q(0.95),"max":q(1.)},
            "geometric_condition_above_100_face_count":conditions.iter().filter(|&&v|v>100.).count(),
            "geometric_distortion_is_not_material_strain":true,
        }));
    }
    if assign.iter().any(Option::is_none) {
        return Err("source-address missing original raw source faces".into());
    }
    let seams = actual_seams(&assign)?;
    if map.seams != seams {
        return Err("source-address declared seams do not exactly match physical source address discontinuities".into());
    }
    let original_uv: Vec<_> = mesh.vertices.iter().map(|v| v.uv).collect();
    Ok(json!({
        "raw_source_faces":source.len(),"raw_source_vertices":mesh.vertices.len(),
        "raw_representatives_u32_le_sha256":sha(bytemuck::cast_slice(&reps)),
        "exact_neutral_periodic_copy_groups":copies,
        "source_pattern_uv_f32x2_le_sha256":sha(bytemuck::cast_slice(&original_uv)),
        "source_pattern_uv_by_raw_vertex":original_uv,
        "declared_source_seams":seams,
        "q24_denominator":Q,
        "allocated_texels":total_texels,"covered_texels":total_covered,
        "texel_utilization":total_covered as f64/total_texels as f64,
        "work":{"pair_visits":work.pair_visits,"pair_exact_tests":work.pair_exact_tests,"raster_bbox_visits":work.raster_visits,
            "max_pair_visits":MAX_PAIR_WORK,"max_raster_bbox_visits":MAX_RASTER_WORK,"max_total_texels":MAX_TOTAL_TEXELS},
        "charts":reports,
        "boundary_address_policy":"exact shared chart edge or vertex only; chart IDs distinguish seams",
        "scope":"frozen_neutral_generated_lod0_geometric_address_only",
        "physical_rest_chart_validated":false,"optical_texture_mip_quality_validated":false,"host_material_application":false,
        "warning":"Q24 geometric inverse and sampled-face coverage do not certify optical fidelity. Inspect geometric condition and sample counts; severe toe distortion or one-centre faces can fail filtering. No authored relaxed dimensions, measured strain, native posed transfer or editable host weld are inferred."
    }))
}

/// Retain an explicitly supplied source-bound map and deterministic address
/// receipt in a new directory. No material or GLB is generated or edited.
/// The map's source identity must agree with the actual regenerated neutral
/// geometry, including ordered raw face/corner and exact periodic-copy groups.
pub fn export_source_address(
    recipe: &Recipe,
    map_bytes: &[u8],
    out: &Path,
) -> Result<Value, String> {
    if map_bytes.len() > MAX_MAP_BYTES {
        return Err("source-address map exceeds 4 MiB".into());
    }
    if out.exists() {
        return Err("source-address requires a new output directory".into());
    }
    let map: Map =
        serde_json::from_slice(map_bytes).map_err(|e| format!("source-address map: {e}"))?;
    preflight(&map)?;
    let recipe_bytes = recipe
        .to_json_pretty()
        .map_err(|e| e.to_string())?
        .into_bytes();
    if map.source.body != recipe.pose.mannequin.id()
        || map.source.resolved_recipe_sha256 != sha(&recipe_bytes)
    {
        return Err("source-address map exact neutral recipe identity mismatch".into());
    }
    let (mesh, source) = source_mesh(recipe, &recipe_bytes)?;
    if map.source != source {
        return Err("source-address map exact neutral source identity mismatch".into());
    }
    let proof = validate_layout(&mesh, &map)?;
    let receipt = json!({
        "schema":"reachin-source-address-receipt.v1",
        "source":source,"retained_map_sha256":sha(map_bytes),"proof":proof,
    });
    let receipt_bytes = serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?;
    fs::create_dir(out)
        .map_err(|e| format!("source-address requires a new output directory: {e}"))?;
    for (name, bytes) in [
        ("recipe.rsk.json", recipe_bytes.as_slice()),
        ("address-map.json", map_bytes),
        ("address-receipt.json", receipt_bytes.as_slice()),
    ] {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out.join(name))
            .and_then(|mut f| f.write_all(bytes))
            .map_err(|e| format!("source-address write {name}: {e}"))?;
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> GeneratedMesh {
        GeneratedMesh {
            name: "synthetic address patch".into(),
            vertices: [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
                .into_iter()
                .map(|uv| GarmentVertex {
                    position: [uv[0], uv[1], 0.],
                    uv,
                    normal: [0., 0., 1.],
                    tangent: [1., 0., 0., 1.],
                    stretch: 1.2,
                    s_param: uv[1],
                    joints: [2, 0, 0, 0],
                    weights: [1., 0., 0., 0.],
                })
                .collect(),
            quads: vec![],
            indices: vec![0, 1, 2, 0, 2, 3],
            squish_morph_deltas: vec![],
        }
    }
    fn source() -> Source {
        Source {
            body: "fixture".into(),
            resolved_recipe_sha256: String::new(),
            raw_vertex_sha256: String::new(),
            raw_index_sha256: String::new(),
            body_vertices_sha256: String::new(),
            body_indices_sha256: String::new(),
        }
    }
    fn single_chart() -> Map {
        Map {
            schema: "reachin-source-address-map.v1".into(),
            source: source(),
            seams: vec![],
            charts: vec![Chart {
                id: "fixture".into(),
                resolution: 256,
                uv_q24: vec![[0, 0], [Q, 0], [Q, Q], [0, Q]],
                faces: vec![[0, 0, 1, 2, 0, 1, 2], [1, 0, 2, 3, 0, 2, 3]],
            }],
        }
    }
    #[test]
    fn validates_unique_integer_address_and_replays_original_uv() {
        let mesh = square();
        let map = single_chart();
        let p = validate_layout(&mesh, &map).unwrap();
        assert_eq!(p["raw_source_faces"], 2);
        assert_eq!(p["covered_texels"], 65536);
        assert_eq!(p["charts"][0]["exact_rational_centroid_inverse_count"], 2);
        assert_eq!(
            p["charts"][0]["geometric_condition_neutral_to_address"]["max"],
            1.0
        );
        assert_eq!(p["physical_rest_chart_validated"], false);
        assert_eq!(
            p["source_pattern_uv_by_raw_vertex"],
            json!([[0., 0.], [1., 0.], [1., 1.], [0., 1.]])
        );
        assert_eq!(p, validate_layout(&mesh, &map).unwrap());
    }
    #[test]
    fn overlapping_foreign_contact_and_exact_edge_controls() {
        let a = [[0, 0], [100, 0], [0, 100]];
        assert!(!pair_legal(a, a, [0, 1, 2], [3, 4, 5]));
        assert!(!pair_legal(
            a,
            [[25, 25], [110, 25], [25, 110]],
            [0, 1, 2],
            [3, 4, 5]
        ));
        assert!(!pair_legal(
            a,
            [[100, 0], [140, 0], [100, 40]],
            [0, 1, 2],
            [3, 4, 5]
        ));
        assert!(pair_legal(
            a,
            [[100, 0], [100, 100], [0, 100]],
            [0, 1, 2],
            [1, 3, 2]
        ));
        assert!(!pair_legal(
            a,
            [[100, 0], [100, 100], [0, 100]],
            [0, 1, 2],
            [1, 3, 4]
        ));
        assert!(
            certify_uv(
                &[[0, 0], [1, 1], [2, 2]],
                &[[0, 1, 2]],
                &mut Work::default()
            )
            .is_err()
        );
    }
    #[test]
    fn indexed_disk_vertex_fans_must_be_connected_single_path_or_cycle() {
        let path = [[1, 2], [2, 3], [3, 4]];
        let cycle = [[1, 2], [2, 3], [3, 1]];
        assert!(single_vertex_fan(&path, true));
        assert!(single_vertex_fan(&cycle, false));
        assert!(!single_vertex_fan(&path, false));
        assert!(!single_vertex_fan(&cycle, true));
        assert!(!single_vertex_fan(
            &[[1, 2], [2, 3], [3, 1], [4, 5], [5, 6], [6, 4]],
            false
        ));
        assert!(!single_vertex_fan(&[[1, 2], [2, 3], [3, 1], [4, 5]], true));
        assert!(!single_vertex_fan(&[[1, 2], [1, 3], [1, 4]], true));
        assert!(!single_vertex_fan(&[[1, 2], [2, 1]], false));
        assert!(disk_topology(&[[0, 1, 2], [0, 2, 3]], 4).is_ok());
        assert!(disk_topology(&[[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]], 5).is_ok());
        assert!(disk_topology(&[[0, 1, 2], [0, 3, 4]], 5).is_err());
    }
    #[test]
    fn typed_map_parser_refuses_unknown_duplicate_or_non_integer_values() {
        let map = serde_json::to_string(&single_chart()).unwrap();
        assert!(serde_json::from_str::<Map>(&map).is_ok());
        for bad in [
            map.replacen('{', "{\"extra\":0,", 1),
            map.replacen('{', "{\"schema\":\"duplicate\",", 1),
            map.replacen("\"body\":", "\"extra\":0,\"body\":", 1),
            map.replacen("\"body\":", "\"body\":\"duplicate\",\"body\":", 1),
            map.replacen(
                "\"resolution\":256",
                "\"resolution\":256,\"resolution\":256",
                1,
            ),
            map.replacen("\"resolution\":256", "\"resolution\":256.0", 1),
            map.replacen("\"uv_q24\":[[0,0]", "\"uv_q24\":[[NaN,0]", 1),
            map.replacen("\"uv_q24\":[[0,0]", "\"uv_q24\":[[1e999,0]", 1),
            map.replacen("\"uv_q24\":[[0,0]", "\"uv_q24\":[[-1,0]", 1),
            map.replacen("\"uv_q24\":[[0,0]", "\"uv_q24\":[[4294967296,0]", 1),
        ] {
            assert_ne!(bad, map);
            assert!(
                serde_json::from_str::<Map>(&bad).is_err(),
                "accepted malformed map: {bad}"
            );
        }
    }
    #[test]
    fn declared_seams_and_source_corner_identity_are_strict() {
        let mesh = square();
        let mut map = single_chart();
        map.charts = vec![
            Chart {
                id: "a".into(),
                resolution: 256,
                uv_q24: vec![[0, 0], [Q, 0], [0, Q]],
                faces: vec![[0, 0, 1, 2, 0, 1, 2]],
            },
            Chart {
                id: "b".into(),
                resolution: 256,
                uv_q24: vec![[0, 0], [Q, 0], [0, Q]],
                faces: vec![[1, 0, 2, 3, 0, 1, 2]],
            },
        ];
        assert!(matches!(validate_layout(&mesh,&map),Err(e) if e.contains("declared seams")));
        map.seams = vec![[0, 2]];
        assert!(validate_layout(&mesh, &map).is_ok());
        map.charts[1].faces[0][2] = 1;
        assert!(matches!(validate_layout(&mesh,&map),Err(e) if e.contains("reordered source")));
        let mut map = single_chart();
        map.charts[0].faces[1][6] = 1; // chart corner 1 already bound to distinct raw vertex
        assert!(matches!(validate_layout(&mesh,&map),Err(e) if e.contains("aliases distinct")));
        let mut map = single_chart();
        map.charts[0].faces[1][0] = 0;
        assert!(validate_layout(&mesh, &map).is_err());
        let mut map = single_chart();
        map.charts[0].faces.pop();
        assert!(validate_layout(&mesh, &map).is_err());
        let mut map = single_chart();
        map.charts[0].uv_q24[1][0] = Q + 1;
        assert!(validate_layout(&mesh, &map).is_err());
    }
    #[test]
    fn copy_groups_require_exact_source_not_proximity() {
        let mut mesh = square();
        let mut v = mesh.vertices[0];
        v.uv[0] += 1.;
        mesh.vertices.push(v);
        let (rep, copy) = copy_groups(&mesh).unwrap();
        assert_eq!(rep[4], 0);
        assert_eq!(copy, vec![vec![0, 4]]);
        mesh.vertices[4].weights = [0.9, 0.1, 0., 0.];
        assert!(copy_groups(&mesh).is_err());
        mesh.vertices[4] = v;
        mesh.vertices[4].position[0] = 1e-8;
        let (rep, copy) = copy_groups(&mesh).unwrap();
        assert_eq!(rep[4], 4);
        assert!(copy.is_empty());
    }
    #[test]
    fn zero_sample_and_hard_work_budgets_fail_closed() {
        let tiny = [[1, 1], [2, 1], [1, 2]];
        assert!(
            matches!(raster(&[tiny],&[0],256,&mut Work::default()),Err(e) if e.contains("no sample"))
        );
        let mut work = Work {
            raster_visits: MAX_RASTER_WORK,
            ..Default::default()
        };
        assert!(
            matches!(raster(&[[[0,0],[Q,0],[0,Q]]],&[0],256,&mut work),Err(e) if e.contains("work budget"))
        );
        let uv = [[0, 0], [Q, 0], [Q, Q], [0, Q]];
        let mut work = Work {
            pair_visits: MAX_PAIR_WORK,
            ..Default::default()
        };
        assert!(
            matches!(certify_uv(&uv,&[[0,1,2],[0,2,3]],&mut work),Err(e) if e.contains("work budget"))
        );
        let mut map = single_chart();
        map.charts = (0..9)
            .map(|i| Chart {
                id: format!("c{i}"),
                resolution: 1024,
                uv_q24: vec![[0, 0], [Q, 0], [0, Q]],
                faces: vec![[i, 0, 1, 2, 0, 1, 2]],
            })
            .collect();
        assert!(matches!(preflight(&map),Err(e) if e.contains("total texel budget")));
    }
}
