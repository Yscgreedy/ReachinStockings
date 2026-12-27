//! Source-backed, welded periodic worn-incremental shell. No new force
//! integration, collision certificate, or identification of relaxed prestress.

use super::*;
use crate::dynamics::guarded::frozen_replay::{
    FrozenRimReplay, NominalMaterialReference, NominalNodeMass, PhysicalMaterialFace,
};
use std::collections::{BTreeMap, VecDeque};

const LIFT_REL_TOL: f64 = 1e-10;
const LEDGER_REL_TOL: f64 = 1e-8;

#[derive(Clone, Debug, PartialEq)]
pub enum PeriodicShellError {
    SourceReceipt(&'static str),
    SourceIdentity,
    InvalidPeriod,
    InvalidMass,
    InvalidFaceIdentity(usize),
    InvalidTransition(usize),
    AmbiguousHalfTurn(usize),
    DuplicatePeriodicVertex(usize, usize),
    MixedChartWinding(usize),
    WornMetricMismatch(usize),
    NonCylindricalTopology,
    LocalLiftConflict(usize),
    Shell(ShellError),
}

impl From<ShellError> for PeriodicShellError {
    fn from(value: ShellError) -> Self {
        Self::Shell(value)
    }
}

impl fmt::Display for PeriodicShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid periodic source shell: {self:?}")
    }
}

impl std::error::Error for PeriodicShellError {}

/// This is the **worn-incremental** reference: C*=C0 and b*=b0 in the
/// existing shell model. The nominal relaxed chart metric is independently
/// identity, not asserted to be the equilibrated worn geometry.
#[derive(Debug)]
pub struct PeriodicSourceShell {
    ledger: NominalMaterialReference,
    shell: ReferenceShell,
    chart_winding: i8,
}

impl PeriodicSourceShell {
    /// Only accept the immutable, certified neutral replay topology and its
    /// source material receipt. Never use the current moving frame as rest.
    pub fn from_replay(
        replay: &FrozenRimReplay,
        material: ShellMaterial,
    ) -> Result<Self, PeriodicShellError> {
        let ledger = replay
            .nominal_material_reference()
            .map_err(PeriodicShellError::SourceReceipt)?;
        let frozen = replay.frozen();
        if ledger.source_identity() != replay.source_identity()
            || ledger.nodes().len() != frozen.retained_ids.len()
            || ledger
                .nodes()
                .iter()
                .zip(&frozen.retained_ids)
                .any(|(n, &id)| n.stable_id != id)
            || ledger.physical_faces().len() != frozen.envelope.faces().len()
            || ledger
                .physical_faces()
                .iter()
                .zip(frozen.envelope.faces())
                .any(|(f, &face)| f.dense_vertices != face)
        {
            return Err(PeriodicShellError::SourceIdentity);
        }
        let mut support_area = vec![0.0; ledger.nodes().len()];
        for contribution in ledger.contributions() {
            let n = contribution.dense_node as usize;
            if ledger.nodes().get(n).map(|node| node.stable_id) != Some(contribution.stable_node)
                || !positive(contribution.supported_area_m2)
            {
                return Err(PeriodicShellError::InvalidMass);
            }
            support_area[n] += contribution.supported_area_m2;
        }
        let (shell, chart_winding) = build_shell(
            PeriodicInput {
                period_m: ledger.relaxed_scale_m()[0],
                expected_area_m2: ledger.original_area_m2(),
                density_kg_m2: ledger.estimated_areal_density_kg_m2(),
                expected_mass_kg: ledger.nominal_mass_kg(),
                masses: ledger.nodes(),
                support_area_m2: &support_area,
                faces: ledger.physical_faces(),
                bind_positions_m: frozen.envelope.middle(),
            },
            material,
        )?;
        Ok(Self {
            ledger,
            shell,
            chart_winding,
        })
    }

    pub fn material_reference(&self) -> &NominalMaterialReference {
        &self.ledger
    }

    /// Exact A overlay masses in dense physical order; fixed nodes are not
    /// removed or assigned zero mass. Inverse mass remains a future policy.
    pub fn node_masses(&self) -> &[NominalNodeMass] {
        self.ledger.nodes()
    }

    /// [C_uu,C_vv,2 C_uv] of the nominal (relaxed-chart) identity.
    pub fn nominal_relaxed_metric(&self) -> DVec3 {
        DVec3::new(1.0, 1.0, 0.0)
    }

    /// Material chart orientation relative to the unchanged physical face
    /// winding. Curvature normals always use r_u × r_v, not mesh-face normals.
    pub fn chart_winding(&self) -> i8 {
        self.chart_winding
    }

    /// [b_uu,b_vv,2 b_uv] in 1/m, dense physical node order.
    pub fn worn_reference_curvatures(&self) -> impl ExactSizeIterator<Item = DVec3> + '_ {
        self.shell.stencils.iter().map(|s| s.rest_curvature)
    }

    pub fn chart_area_m2(&self) -> f64 {
        self.shell.chart_area_m2()
    }

    pub fn energy(&self, positions_m: &[DVec3]) -> Result<ShellEnergy, ShellError> {
        self.shell.energy(positions_m)
    }

    pub fn evaluate(&self, positions_m: &[DVec3]) -> Result<ShellEvaluation, ShellError> {
        self.shell.evaluate(positions_m)
    }
}

struct PeriodicInput<'a> {
    period_m: f64,
    expected_area_m2: f64,
    density_kg_m2: f64,
    expected_mass_kg: f64,
    masses: &'a [NominalNodeMass],
    support_area_m2: &'a [f64],
    faces: &'a [PhysicalMaterialFace],
    bind_positions_m: &'a [DVec3],
}

type NeighborGraph = Vec<Vec<(usize, DVec2)>>;

struct SharedEdge {
    delta: DVec2,
    first_forward: bool,
    closed: bool,
}

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

fn relative_close(a: f64, b: f64) -> bool {
    positive(a) && positive(b) && (a - b).abs() <= LEDGER_REL_TOL * a.max(b)
}

fn periodic_eq(a: DVec2, b: DVec2, period: f64, tol: f64) -> bool {
    let d = a - b;
    (d.x - (d.x / period).round() * period).abs() <= tol && d.y.abs() <= tol
}

fn build_shell(
    input: PeriodicInput<'_>,
    material: ShellMaterial,
) -> Result<(ReferenceShell, i8), PeriodicShellError> {
    let PeriodicInput {
        period_m: period,
        expected_area_m2,
        density_kg_m2: density,
        expected_mass_kg,
        masses,
        support_area_m2: support,
        faces: source_faces,
        bind_positions_m: bind,
    } = input;
    if !positive(period) || !positive(period * LIFT_REL_TOL) {
        return Err(PeriodicShellError::InvalidPeriod);
    }
    let tol = period * LIFT_REL_TOL;
    let n = masses.len();
    validate_positions(n, bind)?;
    if n == 0 || source_faces.is_empty() {
        return Err(ShellError::EmptyMesh.into());
    }
    if !positive(density)
        || support.len() != n
        || masses
            .iter()
            .zip(support)
            .any(|(m, &a)| !relative_close(m.mass_kg, density * a))
        || !relative_close(masses.iter().map(|m| m.mass_kg).sum(), expected_mass_kg)
        || !relative_close(support.iter().sum(), expected_area_m2)
        || masses
            .iter()
            .map(|m| m.stable_id)
            .collect::<HashSet<_>>()
            .len()
            != n
    {
        return Err(PeriodicShellError::InvalidMass);
    }

    let mut edges = BTreeMap::<(usize, usize), SharedEdge>::new();
    let mut vertex_links = vec![Vec::new(); n];
    let mut canonical = vec![None::<DVec2>; n];
    let mut seen_faces = HashSet::new();
    let mut seen_ids = HashSet::new();
    let mut mechanical_faces = Vec::with_capacity(source_faces.len());
    let mut area_m2 = 0.0;
    let mut winding = None;

    for (index, source) in source_faces.iter().enumerate() {
        let nodes = source.dense_vertices.map(|i| i as usize);
        let [a, b, c] = nodes;
        let q = source.triangle.relaxed_corners_m;
        if a == b
            || b == c
            || c == a
            || nodes
                .iter()
                .zip(source.triangle.stable_vertices)
                .any(|(&i, id)| masses.get(i).map(|m| m.stable_id) != Some(id))
            || !seen_ids.insert(source.stable_id)
        {
            return Err(PeriodicShellError::InvalidFaceIdentity(index));
        }
        let mut identity = nodes;
        identity.sort_unstable();
        if !seen_faces.insert(identity) {
            return Err(ShellError::DuplicateFace(index).into());
        }
        if q.iter().any(|v| !v.is_finite()) {
            return Err(ShellError::NonFiniteChart(index).into());
        }
        for (&i, &value) in nodes.iter().zip(&q) {
            if let Some(prev) = canonical[i] {
                if !periodic_eq(prev, value, period, tol) {
                    return Err(PeriodicShellError::InvalidTransition(index));
                }
            } else {
                canonical[i] = Some(value);
            }
        }

        let e1 = q[1] - q[0];
        let e2 = q[2] - q[0];
        let det = e1.perp_dot(e2);
        let scale2 = e1.length_squared() + e2.length_squared();
        if !det.is_finite() || !scale2.is_finite() || det.abs() <= CHART_RANK_TOLERANCE * scale2 {
            return Err(ShellError::DegenerateChartFace(index).into());
        }
        let sign = if det > 0.0 { 1 } else { -1 };
        if winding.is_some_and(|previous| previous != sign) {
            return Err(PeriodicShellError::MixedChartWinding(index));
        }
        winding = Some(sign);
        let area = 0.5 * det.abs();
        if !relative_close(area, source.triangle.relaxed_area_m2) {
            return Err(PeriodicShellError::InvalidTransition(index));
        }

        let mut face = Face {
            nodes,
            inverse_chart: [DVec2::new(e2.y, -e1.y) / det, DVec2::new(-e2.x, e1.x) / det],
            area_m2: source.triangle.relaxed_area_m2,
            rest_metric: DVec3::ZERO,
        };
        let (u, v) = face.tangents(bind);
        oriented_normal(u, v, SurfaceSite::Face(index))?;
        let worn = metric(u, v);
        let [uu, uv, vv] = source.triangle.worn_bind.c0;
        let received = DVec3::new(uu, vv, 2.0 * uv);
        if !received.is_finite()
            || (worn - received).abs().max_element() > LEDGER_REL_TOL * worn.abs().max_element()
        {
            return Err(PeriodicShellError::WornMetricMismatch(index));
        }
        // Use the same evaluation arithmetic at the reference embedding so
        // that E(r_bind) and its gradient are exactly zero. The independently
        // received C0 remains intact in the ledger.
        face.rest_metric = worn;
        mechanical_faces.push(face);
        area_m2 += source.triangle.relaxed_area_m2;

        for (node, left, right) in [(a, b, c), (b, c, a), (c, a, b)] {
            vertex_links[node].push([left, right]);
        }
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let d = q[j] - q[i];
            if d.x.abs() >= 0.5 * period - tol {
                return Err(PeriodicShellError::AmbiguousHalfTurn(index));
            }
            let (from, to) = (nodes[i], nodes[j]);
            let forward = from < to;
            let key = (from.min(to), from.max(to));
            let delta = if forward { d } else { -d };
            match edges.entry(key) {
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(SharedEdge {
                        delta,
                        first_forward: forward,
                        closed: false,
                    });
                }
                std::collections::btree_map::Entry::Occupied(mut e) => {
                    let shared = e.get_mut();
                    if shared.closed || shared.first_forward == forward {
                        return Err(ShellError::InconsistentEdge(index).into());
                    }
                    // A common integer circumference shift of a face must
                    // leave the *directed edge delta* unchanged.
                    if (shared.delta - delta).abs().max_element() > tol {
                        return Err(PeriodicShellError::InvalidTransition(index));
                    }
                    shared.closed = true;
                }
            }
        }
    }
    if !relative_close(area_m2, expected_area_m2) {
        return Err(PeriodicShellError::InvalidMass);
    }

    for (i, links) in vertex_links.iter().enumerate() {
        if !is_single_face_fan(links) {
            return Err(ShellError::InvalidVertexFan(i).into());
        }
    }
    for (i, first) in canonical.iter().enumerate() {
        let first = first.ok_or(PeriodicShellError::NonCylindricalTopology)?;
        for (j, second) in canonical.iter().enumerate().skip(i + 1) {
            let second = second.ok_or(PeriodicShellError::NonCylindricalTopology)?;
            if periodic_eq(first, second, period, tol) {
                return Err(PeriodicShellError::DuplicatePeriodicVertex(i, j));
            }
        }
    }

    let mut graph: NeighborGraph = vec![Vec::new(); n];
    for (&(i, j), edge) in &edges {
        graph[i].push((j, edge.delta));
        graph[j].push((i, -edge.delta));
    }
    for neighbors in &mut graph {
        neighbors.sort_unstable_by_key(|(i, _)| masses[*i].stable_id);
    }
    validate_tube(n, source_faces.len(), &edges, &graph, period, tol)?;

    // Use A's exact integrated supported material area, never reconstruct
    // mass or nodal bending area from a destination triangle count.
    let mut stencils = Vec::with_capacity(n);
    for (center, &area) in support.iter().enumerate() {
        let weights = local_stencil(center, &graph, masses, tol)?
            .ok_or(ShellError::RankDeficientStencil(center))?;
        let mut stencil = Stencil {
            center,
            area_m2: area,
            rest_curvature: DVec3::ZERO,
            weights,
        };
        let derivatives = stencil.derivatives(bind);
        let (normal, _) =
            oriented_normal(derivatives[0], derivatives[1], SurfaceSite::Stencil(center))?;
        stencil.rest_curvature = curvature(normal, derivatives);
        if !stencil.rest_curvature.is_finite() {
            return Err(ShellError::NonFiniteEvaluation.into());
        }
        stencils.push(stencil);
    }

    Ok((
        ReferenceShell {
            material,
            faces: mechanical_faces,
            stencils,
            area_m2,
        },
        winding.ok_or(PeriodicShellError::NonCylindricalTopology)?,
    ))
}

/// A connected cylinder has Euler characteristic zero, two oriented boundary
/// cycles and one signed turn on each. This accepts the intended global
/// holonomy, but no duplicated seam or multiply-wrapped boundary.
fn validate_tube(
    n: usize,
    f: usize,
    edges: &BTreeMap<(usize, usize), SharedEdge>,
    graph: &NeighborGraph,
    period: f64,
    tol: f64,
) -> Result<(), PeriodicShellError> {
    let bad = PeriodicShellError::NonCylindricalTopology;
    if n.checked_add(f) != Some(edges.len()) {
        return Err(bad);
    }
    let mut seen = HashSet::from([0]);
    let mut queue = VecDeque::from([0]);
    while let Some(i) = queue.pop_front() {
        for &(j, _) in &graph[i] {
            if seen.insert(j) {
                queue.push_back(j);
            }
        }
    }
    if seen.len() != n {
        return Err(bad);
    }
    let mut successor = BTreeMap::new();
    let mut incoming = HashSet::new();
    for (&(i, j), e) in edges {
        if e.closed {
            continue;
        }
        let (from, to, d) = if e.first_forward {
            (i, j, e.delta)
        } else {
            (j, i, -e.delta)
        };
        if successor.insert(from, (to, d)).is_some() || !incoming.insert(to) {
            return Err(bad);
        }
    }
    if successor.keys().any(|i| !incoming.contains(i)) {
        return Err(bad);
    }
    let mut turns = Vec::new();
    while let Some((&start, _)) = successor.first_key_value() {
        let mut i = start;
        let mut delta = DVec2::ZERO;
        let mut count = 0;
        loop {
            let (j, d) = successor
                .remove(&i)
                .ok_or(PeriodicShellError::NonCylindricalTopology)?;
            delta += d;
            count += 1;
            i = j;
            if i == start {
                break;
            }
        }
        if count < 3
            || delta.y.abs() > tol * count as f64
            || (delta.x.abs() - period).abs() > tol * count as f64
        {
            return Err(bad);
        }
        turns.push(delta.x.signum());
    }
    if turns.len() != 2 || turns[0] + turns[1] != 0.0 {
        return Err(bad);
    }
    Ok(())
}

fn local_stencil(
    center: usize,
    graph: &NeighborGraph,
    masses: &[NominalNodeMass],
    tol: f64,
) -> Result<Option<Vec<(usize, [f64; FIT_TERMS])>>, PeriodicShellError> {
    let mut offsets = BTreeMap::from([(center, DVec2::ZERO)]);
    let mut frontier = vec![center];
    for radius in 1..=STENCIL_RADIUS_RINGS {
        let mut next = Vec::new();
        for &node in &frontier {
            for &(neighbor, delta) in &graph[node] {
                let proposed = offsets[&node] + delta;
                match offsets.entry(neighbor) {
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(proposed);
                        next.push(neighbor);
                    }
                    std::collections::btree_map::Entry::Occupied(e) => {
                        if (*e.get() - proposed).abs().max_element() > tol {
                            return Err(PeriodicShellError::LocalLiftConflict(center));
                        }
                    }
                }
            }
        }
        // Check all induced edges, including the outermost ring, before
        // attempting any fit. A local loop cannot carry global holonomy.
        for (&node, &offset) in &offsets {
            for &(neighbor, delta) in &graph[node] {
                if let Some(other) = offsets.get(&neighbor) {
                    if (*other - offset - delta).abs().max_element() > tol {
                        return Err(PeriodicShellError::LocalLiftConflict(center));
                    }
                }
            }
        }
        if offsets.len() >= 9 || next.is_empty() || radius == STENCIL_RADIUS_RINGS {
            let mut indices: Vec<_> = offsets.keys().copied().filter(|&i| i != center).collect();
            indices.sort_unstable_by_key(|&i| masses[i].stable_id);
            let local = indices.iter().map(|i| offsets[i]).collect();
            if let Some(weights) = quadratic_weights_from_offsets(&indices, local) {
                return Ok(Some(weights));
            }
        }
        if next.is_empty() {
            break;
        }
        next.sort_unstable_by_key(|&i| masses[i].stable_id);
        frontier = next;
    }
    Ok(None)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tube;
