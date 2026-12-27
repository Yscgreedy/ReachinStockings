//! Nominal shell energy on a fixed, metre-valued material chart.
//!
//! This is an opt-in reference evaluator, not a time integrator, contact
//! constraint, or a material calibration. See `docs/REFERENCE_SHELL.md`.

use std::collections::{BTreeSet, HashMap, HashSet, hash_map::Entry};
use std::fmt;

use glam::{DVec2, DVec3};

mod periodic_source;
pub use periodic_source::{PeriodicShellError, PeriodicSourceShell};

const CHART_RANK_TOLERANCE: f64 = 1e-10;
const STIFFNESS_PIVOT_TOLERANCE: f64 = 64.0 * f64::EPSILON;
const STENCIL_RADIUS_RINGS: usize = 3;
const FIT_TERMS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StiffnessKind {
    Membrane,
    Bending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceSite {
    Face(usize),
    Stencil(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellError {
    InvalidStiffness(StiffnessKind),
    EmptyMesh,
    PositionCount,
    NonFiniteChart(usize),
    NonFinitePosition(usize),
    InvalidFace(usize),
    DuplicateFace(usize),
    InconsistentEdge(usize),
    InvalidVertexFan(usize),
    DegenerateChartFace(usize),
    RankDeficientStencil(usize),
    DegenerateSurface(SurfaceSite),
    NonFiniteEvaluation,
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid reference shell: {self:?}")
    }
}

impl std::error::Error for ShellError {}

/// Ordered material components are hoop, axial, and engineering shear/twist.
/// Both matrices must be finite, symmetric and strictly positive definite.
/// Near-singular normalized Cholesky pivots are rejected rather than rounded up.
#[derive(Clone, Copy, Debug)]
pub struct ShellMaterial {
    membrane: Stiffness,
    bending: Stiffness,
}

impl ShellMaterial {
    pub fn new(
        membrane_n_per_m: [[f64; 3]; 3],
        bending_nm: [[f64; 3]; 3],
    ) -> Result<Self, ShellError> {
        Ok(Self {
            membrane: Stiffness::new(membrane_n_per_m)
                .ok_or(ShellError::InvalidStiffness(StiffnessKind::Membrane))?,
            bending: Stiffness::new(bending_nm)
                .ok_or(ShellError::InvalidStiffness(StiffnessKind::Bending))?,
        })
    }
}

#[derive(Clone, Copy, Debug)]
struct Stiffness {
    lower: [[f64; 3]; 3],
    scale: f64,
}

impl Stiffness {
    fn new(matrix: [[f64; 3]; 3]) -> Option<Self> {
        for i in 0..3 {
            for j in 0..3 {
                if !matrix[i][j].is_finite() || matrix[i][j] != matrix[j][i] {
                    return None;
                }
            }
        }
        let scale = matrix.iter().flatten().fold(0.0_f64, |a, b| a.max(b.abs()));
        if scale == 0.0 {
            return None;
        }
        let mut lower = [[0.0_f64; 3]; 3];
        for i in 0..3 {
            for j in 0..=i {
                let mut residual = matrix[i][j] / scale;
                for k in 0..j {
                    residual -= lower[i][k] * lower[j][k];
                }
                lower[i][j] = if i == j {
                    if !residual.is_finite() || residual <= STIFFNESS_PIVOT_TOLERANCE {
                        return None;
                    }
                    residual.sqrt()
                } else {
                    residual / lower[j][j]
                };
            }
        }
        lower
            .iter()
            .flatten()
            .all(|v| v.is_finite())
            .then_some(Self { lower, scale })
    }

    fn energy_and_resultant(self, deformation: DVec3) -> (f64, DVec3) {
        let l = self.lower;
        let elastic = DVec3::new(
            l[0][0] * deformation.x + l[1][0] * deformation.y + l[2][0] * deformation.z,
            l[1][1] * deformation.y + l[2][1] * deformation.z,
            l[2][2] * deformation.z,
        );
        let resultant = DVec3::new(
            l[0][0] * elastic.x,
            l[1][0] * elastic.x + l[1][1] * elastic.y,
            l[2][0] * elastic.x + l[2][1] * elastic.y + l[2][2] * elastic.z,
        ) * self.scale;
        (0.5 * elastic.length_squared() * self.scale, resultant)
    }
}

/// Energy and reference-area-weighted constitutive resultants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShellEnergy {
    pub membrane_j: f64,
    pub bending_j: f64,
    /// Conjugate to strain [E_hh, E_aa, 2 E_ha].
    pub mean_membrane_resultant_n_per_m: DVec3,
    /// Conjugate to curvature [b_hh, b_aa, 2 b_ha]. Moment per width: N·m/m.
    pub mean_bending_resultant_n: DVec3,
}

impl ShellEnergy {
    pub fn total_j(self) -> f64 {
        self.membrane_j + self.bending_j
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShellEvaluation {
    pub energy: ShellEnergy,
    /// Derivative of total energy with respect to each world-space vertex, in N.
    /// This is the energy gradient; elastic force would be its negation.
    pub gradient_n: Vec<DVec3>,
}

#[derive(Debug)]
pub struct ReferenceShell {
    material: ShellMaterial,
    faces: Vec<Face>,
    stencils: Vec<Stencil>,
    area_m2: f64,
}

#[derive(Debug)]
struct Face {
    nodes: [usize; 3],
    inverse_chart: [DVec2; 2],
    area_m2: f64,
    rest_metric: DVec3,
}

impl Face {
    fn tangents(&self, positions: &[DVec3]) -> (DVec3, DVec3) {
        let [a, b, c] = self.nodes.map(|i| positions[i]);
        let [h, w] = self.inverse_chart;
        (h.x * (b - a) + h.y * (c - a), w.x * (b - a) + w.y * (c - a))
    }

    fn scatter(&self, gradient: &mut [DVec3], h: DVec3, a: DVec3) {
        let [x, y, z] = self.nodes;
        let [h_weight, a_weight] = self.inverse_chart;
        let y_force = h_weight.x * h + a_weight.x * a;
        let z_force = h_weight.y * h + a_weight.y * a;
        gradient[x] -= y_force + z_force;
        gradient[y] += y_force;
        gradient[z] += z_force;
    }
}

#[derive(Debug)]
struct Stencil {
    center: usize,
    area_m2: f64,
    rest_curvature: DVec3,
    weights: Vec<(usize, [f64; FIT_TERMS])>,
}

impl Stencil {
    fn derivatives(&self, positions: &[DVec3]) -> [DVec3; FIT_TERMS] {
        let mut result = [DVec3::ZERO; FIT_TERMS];
        for (node, weights) in &self.weights {
            let displacement = positions[*node] - positions[self.center];
            for (derivative, weight) in result.iter_mut().zip(weights) {
                *derivative += displacement * *weight;
            }
        }
        result
    }

    fn scatter(&self, gradient: &mut [DVec3], derivatives: [DVec3; FIT_TERMS]) {
        for (node, weights) in &self.weights {
            let contribution = derivatives
                .iter()
                .zip(weights)
                .fold(DVec3::ZERO, |sum, (derivative, weight)| {
                    sum + *derivative * *weight
                });
            gradient[*node] += contribution;
            gradient[self.center] -= contribution;
        }
    }
}

impl ReferenceShell {
    /// Construct the frozen discretization. Faces must be distinct and
    /// counterclockwise in the unwrapped chart (hoop, axial), using all vertices.
    /// Physical adjacency must be supplied by the caller; this evaluator does not
    /// infer seams, test global injectivity, or generate material coordinates.
    pub fn new(
        chart_m: &[DVec2],
        triangles: &[[usize; 3]],
        rest_positions_m: &[DVec3],
        material: ShellMaterial,
    ) -> Result<Self, ShellError> {
        if chart_m.is_empty() || triangles.is_empty() {
            return Err(ShellError::EmptyMesh);
        }
        validate_positions(chart_m.len(), rest_positions_m)?;
        for (index, uv) in chart_m.iter().enumerate() {
            if !uv.is_finite() {
                return Err(ShellError::NonFiniteChart(index));
            }
        }

        let mut neighbors = vec![Vec::new(); chart_m.len()];
        let mut vertex_links = vec![Vec::new(); chart_m.len()];
        let mut areas = vec![0.0; chart_m.len()];
        let mut seen_faces = HashSet::new();
        let mut edge_directions = HashMap::new();
        let mut faces = Vec::with_capacity(triangles.len());
        let mut area_m2 = 0.0;
        for (index, nodes) in triangles.iter().copied().enumerate() {
            let [a, b, c] = nodes;
            if nodes.iter().any(|&i| i >= chart_m.len()) || a == b || b == c || c == a {
                return Err(ShellError::InvalidFace(index));
            }
            let mut identity = nodes;
            identity.sort_unstable();
            if !seen_faces.insert(identity) {
                return Err(ShellError::DuplicateFace(index));
            }

            let edge_b = chart_m[b] - chart_m[a];
            let edge_c = chart_m[c] - chart_m[a];
            let det = edge_b.perp_dot(edge_c);
            let scale2 = edge_b.length_squared() + edge_c.length_squared();
            let area = 0.5 * det;
            if !scale2.is_finite() || !det.is_finite() || det <= CHART_RANK_TOLERANCE * scale2 {
                return Err(ShellError::DegenerateChartFace(index));
            }
            let mut face = Face {
                nodes,
                inverse_chart: [
                    DVec2::new(edge_c.y, -edge_b.y) / det,
                    DVec2::new(-edge_c.x, edge_b.x) / det,
                ],
                area_m2: area,
                rest_metric: DVec3::ZERO,
            };
            let (h, w) = face.tangents(rest_positions_m);
            oriented_normal(h, w, SurfaceSite::Face(index))?;
            face.rest_metric = metric(h, w);
            faces.push(face);
            area_m2 += area;

            for (node, left, right) in [(a, b, c), (b, c, a), (c, a, b)] {
                areas[node] += area / 3.0;
                vertex_links[node].push([left, right]);
            }
            for (i, j) in [(a, b), (b, c), (c, a)] {
                let key = (i.min(j), i.max(j));
                let forward = i < j;
                match edge_directions.entry(key) {
                    Entry::Vacant(entry) => {
                        entry.insert(Some(forward));
                        neighbors[i].push(j);
                        neighbors[j].push(i);
                    }
                    Entry::Occupied(mut entry) => {
                        if *entry.get() != Some(!forward) {
                            return Err(ShellError::InconsistentEdge(index));
                        }
                        entry.insert(None);
                    }
                }
            }
        }
        if !area_m2.is_finite() || area_m2 <= 0.0 {
            return Err(ShellError::NonFiniteEvaluation);
        }

        for (vertex, links) in vertex_links.iter().enumerate() {
            if !is_single_face_fan(links) {
                return Err(ShellError::InvalidVertexFan(vertex));
            }
        }

        let mut stencils = Vec::with_capacity(chart_m.len());
        for (center, area) in areas.into_iter().enumerate() {
            let weights = if area > 0.0 {
                fit_stencil(center, chart_m, &neighbors)
            } else {
                None
            }
            .ok_or(ShellError::RankDeficientStencil(center))?;
            let mut stencil = Stencil {
                center,
                area_m2: area,
                rest_curvature: DVec3::ZERO,
                weights,
            };
            let derivatives = stencil.derivatives(rest_positions_m);
            let (normal, _) =
                oriented_normal(derivatives[0], derivatives[1], SurfaceSite::Stencil(center))?;
            stencil.rest_curvature = curvature(normal, derivatives);
            if !stencil.rest_curvature.is_finite() {
                return Err(ShellError::NonFiniteEvaluation);
            }
            stencils.push(stencil);
        }

        Ok(Self {
            material,
            faces,
            stencils,
            area_m2,
        })
    }

    pub fn chart_area_m2(&self) -> f64 {
        self.area_m2
    }

    /// Evaluate without allocating the nodal gradient.
    pub fn energy(&self, positions_m: &[DVec3]) -> Result<ShellEnergy, ShellError> {
        self.integrate(positions_m, None)
    }

    pub fn evaluate(&self, positions_m: &[DVec3]) -> Result<ShellEvaluation, ShellError> {
        if positions_m.len() != self.stencils.len() {
            return Err(ShellError::PositionCount);
        }
        let mut gradient_n = vec![DVec3::ZERO; positions_m.len()];
        let energy = self.integrate(positions_m, Some(&mut gradient_n))?;
        Ok(ShellEvaluation { energy, gradient_n })
    }

    fn integrate(
        &self,
        positions: &[DVec3],
        mut gradient: Option<&mut [DVec3]>,
    ) -> Result<ShellEnergy, ShellError> {
        validate_positions(self.stencils.len(), positions)?;
        let mut result = ShellEnergy::default();
        for (index, face) in self.faces.iter().enumerate() {
            let (h, a) = face.tangents(positions);
            oriented_normal(h, a, SurfaceSite::Face(index))?;
            let strain = (metric(h, a) - face.rest_metric) * 0.5;
            let (density, membrane) = self.material.membrane.energy_and_resultant(strain);
            let resultant = membrane * face.area_m2;
            result.membrane_j += density * face.area_m2;
            result.mean_membrane_resultant_n_per_m += resultant;
            if let Some(gradient) = gradient.as_deref_mut() {
                face.scatter(
                    gradient,
                    resultant.x * h + resultant.z * a,
                    resultant.y * a + resultant.z * h,
                );
            }
        }
        for stencil in &self.stencils {
            let derivatives @ [r_h, r_a, r_hh, r_aa, r_ha] = stencil.derivatives(positions);
            let (normal, area_factor) =
                oriented_normal(r_h, r_a, SurfaceSite::Stencil(stencil.center))?;
            let bend = curvature(normal, derivatives) - stencil.rest_curvature;
            let (density, bending) = self.material.bending.energy_and_resultant(bend);
            let resultant = bending * stencil.area_m2;
            result.bending_j += density * stencil.area_m2;
            result.mean_bending_resultant_n += resultant;
            if let Some(gradient) = gradient.as_deref_mut() {
                let twist = 2.0 * resultant.z;
                let normal_gradient = resultant.x * r_hh + resultant.y * r_aa + twist * r_ha;
                let cross_gradient =
                    (normal_gradient - normal * normal.dot(normal_gradient)) / area_factor;
                stencil.scatter(
                    gradient,
                    [
                        r_a.cross(cross_gradient),
                        cross_gradient.cross(r_h),
                        resultant.x * normal,
                        resultant.y * normal,
                        twist * normal,
                    ],
                );
            }
        }

        result.mean_membrane_resultant_n_per_m /= self.area_m2;
        result.mean_bending_resultant_n /= self.area_m2;
        if !result.total_j().is_finite()
            || !result.mean_membrane_resultant_n_per_m.is_finite()
            || !result.mean_bending_resultant_n.is_finite()
            || gradient.is_some_and(|g| g.iter().any(|v| !v.is_finite()))
        {
            return Err(ShellError::NonFiniteEvaluation);
        }
        Ok(result)
    }
}

// The link of a material vertex is formed by the opposite edges of its
// incident triangles. A valid fan is one directed cycle (interior) or
// one directed path (boundary), not merely a collection of valid edges.
fn is_single_face_fan(links: &[[usize; 2]]) -> bool {
    let Some(&[first, _]) = links.first() else {
        return false;
    };
    let mut successor = HashMap::with_capacity(links.len());
    let mut incoming = HashSet::with_capacity(links.len());
    for &[from, to] in links {
        if successor.insert(from, to).is_some() || !incoming.insert(to) {
            return false;
        }
    }
    let mut roots = links
        .iter()
        .map(|edge| edge[0])
        .filter(|from| !incoming.contains(from));
    let root = roots.next();
    if roots.next().is_some() {
        return false;
    }

    let start = root.unwrap_or(first);
    let mut current = start;
    for traversed in 1..=links.len() {
        let Some(&next) = successor.get(&current) else {
            return false;
        };
        if next == start {
            return root.is_none() && traversed == links.len();
        }
        current = next;
    }
    root.is_some() && !successor.contains_key(&current)
}

fn validate_positions(expected: usize, positions: &[DVec3]) -> Result<(), ShellError> {
    if positions.len() != expected {
        return Err(ShellError::PositionCount);
    }
    if let Some(index) = positions.iter().position(|p| !p.is_finite()) {
        return Err(ShellError::NonFinitePosition(index));
    }
    Ok(())
}

fn oriented_normal(h: DVec3, a: DVec3, site: SurfaceSite) -> Result<(DVec3, f64), ShellError> {
    let cross = h.cross(a);
    let norm = cross.length();
    let scale2 = h.length_squared() + a.length_squared();
    if !norm.is_finite() || !scale2.is_finite() || norm <= CHART_RANK_TOLERANCE * scale2 {
        return Err(ShellError::DegenerateSurface(site));
    }
    Ok((cross / norm, norm))
}

// Twice the off-diagonal metric component is used here so that 0.5 times
// the metric difference yields engineering shear strain.
fn metric(h: DVec3, a: DVec3) -> DVec3 {
    DVec3::new(h.length_squared(), a.length_squared(), 2.0 * h.dot(a))
}

fn curvature(normal: DVec3, [_, _, hh, aa, ha]: [DVec3; FIT_TERMS]) -> DVec3 {
    DVec3::new(normal.dot(hh), normal.dot(aa), 2.0 * normal.dot(ha))
}

fn fit_stencil(
    center: usize,
    chart: &[DVec2],
    neighbors: &[Vec<usize>],
) -> Option<Vec<(usize, [f64; FIT_TERMS])>> {
    let mut included = BTreeSet::from([center]);
    let mut frontier = vec![center];
    for radius in 1..=STENCIL_RADIUS_RINGS {
        let mut next = Vec::new();
        for &node in &frontier {
            for &neighbor in &neighbors[node] {
                if included.insert(neighbor) {
                    next.push(neighbor);
                }
            }
        }
        // Prefer at least eight samples to avoid an exactly determined fit at a
        // boundary, but permit a full-rank small patch at the maximum radius.
        if included.len() >= 9 || next.is_empty() || radius == STENCIL_RADIUS_RINGS {
            let indices: Vec<_> = included.iter().copied().filter(|&i| i != center).collect();
            if let Some(weights) = quadratic_weights(center, chart, &indices) {
                return Some(weights);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    None
}

fn quadratic_weights(
    center: usize,
    chart: &[DVec2],
    indices: &[usize],
) -> Option<Vec<(usize, [f64; FIT_TERMS])>> {
    if indices.len() < FIT_TERMS {
        return None;
    }
    let offsets: Vec<_> = indices.iter().map(|&i| chart[i] - chart[center]).collect();
    quadratic_weights_from_offsets(indices, offsets)
}

fn quadratic_weights_from_offsets(
    indices: &[usize],
    offsets: Vec<DVec2>,
) -> Option<Vec<(usize, [f64; FIT_TERMS])>> {
    if indices.len() < FIT_TERMS || offsets.len() != indices.len() {
        return None;
    }
    let scale = offsets
        .iter()
        .fold(0.0_f64, |a, p| a.max(p.abs().max_element()));
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }

    // QR with a second orthogonalization pass (five normalized columns, never
    // normal equations). Anchoring the constant at the central sample leaves
    // only the five free derivative coefficients.
    let mut q: [Vec<f64>; FIT_TERMS] = std::array::from_fn(|_| Vec::with_capacity(indices.len()));
    for offset in offsets {
        let DVec2 { x, y } = offset / scale;
        for (column, value) in q.iter_mut().zip([x, y, 0.5 * x * x, 0.5 * y * y, x * y]) {
            column.push(value);
        }
    }
    let mut r = [[0.0; FIT_TERMS]; FIT_TERMS];
    for column in 0..FIT_TERMS {
        let (previous, remaining) = q.split_at_mut(column);
        let v = &mut remaining[0];
        for _ in 0..2 {
            for (i, basis) in previous.iter().enumerate() {
                let projection: f64 = basis.iter().zip(v.iter()).map(|(a, b)| a * b).sum();
                r[i][column] += projection;
                for (value, weight) in v.iter_mut().zip(basis) {
                    *value -= projection * weight;
                }
            }
        }
        let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if !norm.is_finite() || norm <= CHART_RANK_TOLERANCE * (indices.len() as f64).sqrt() {
            return None;
        }
        r[column][column] = norm;
        v.iter_mut().for_each(|x| *x /= norm);
    }

    let mut weights = Vec::with_capacity(indices.len());
    for (sample, &node) in indices.iter().enumerate() {
        let mut w = [0.0; FIT_TERMS];
        for j in (0..FIT_TERMS).rev() {
            let known: f64 = r[j][(j + 1)..]
                .iter()
                .zip(&w[(j + 1)..])
                .map(|(a, b)| a * b)
                .sum();
            w[j] = (q[j][sample] - known) / r[j][j];
        }
        for (j, weight) in w.iter_mut().enumerate() {
            *weight /= scale;
            if j >= 2 {
                *weight /= scale;
            }
        }
        if w.iter().any(|value| !value.is_finite()) {
            return None;
        }
        weights.push((node, w));
    }
    Some(weights)
}
