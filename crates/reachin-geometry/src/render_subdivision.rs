//! Experimental linear refinement of an already fitted render mesh.
//!
//! The source stays authoritative for contact, physics, and baking. This does
//! not reconstruct a curved surface. The source indices must already separate
//! UV charts and other attribute seams; coincident vertices are never welded.

use crate::{GarmentVertex, GeneratedMesh};

mod contact_surface;
mod curved_static;
pub use curved_static::{CurvedRenderReport, CurvedRenderSurface, GapStats};
pub use contact_surface::{ContactSurface, SurfaceReport, build_fitted_surface_mask};
pub(crate) use contact_surface::reconstruct_contact_from_refined;

const MAX_LEVELS: u8 = 3;
const MAX_DIVISIONS: usize = 1 << MAX_LEVELS;
const MAX_FACE_POINTS: usize = (MAX_DIVISIONS + 1) * (MAX_DIVISIONS + 2) / 2;

#[derive(Debug, Clone, Copy)]
pub struct SubdivisionLimits {
    pub max_triangles: usize,
    pub max_vertices: usize,
    /// Helper allocations, including its retained plan and up to two refined
    /// meshes. Downstream tangent-domain splitting, export and FFI copies
    /// require separate budgets.
    pub max_bytes: usize,
}

impl Default for SubdivisionLimits {
    fn default() -> Self {
        Self {
            max_triangles: 500_000,
            max_vertices: 500_000,
            max_bytes: 256 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubdivisionStats {
    pub triangles: usize,
    pub vertices: usize,
    pub estimated_bytes: usize,
}

/// Each corner is an exact dyadic barycentric coordinate on the source
/// triangle. Divide by the plan's shared denominator. The source triangle
/// also identifies any caller-owned material or region label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReferenceTriangle {
    pub source_triangle: u32,
    pub corners: [[u8; 3]; 3],
}

/// Exact dyadic barycentric reference for one refined render vertex onto its
/// source triangle in the same UV chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexSourceRef {
    pub source_triangle: u32,
    pub barycentric_num: [u8; 3],
    pub denominator: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubdivisionError {
    UnsupportedLevel { requested: u8, maximum: u8 },
    InvalidIndices,
    RepeatedCorner { triangle: usize },
    IncompatibleSource,
    IncompatiblePair,
    InvalidVertex { vertex: usize },
    InvalidMorphDeltas,
    InvalidInterpolatedNormal { vertex: usize },
    InvalidGeometry { triangle: usize },
    CollapsedUv { triangle: usize },
    Budget { resource: &'static str, required: usize, limit: usize },
    Overflow,
    Allocation,
}

impl std::fmt::Display for SubdivisionError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedLevel { requested, maximum } =>
                write!(out, "linear refinement level {requested} exceeds {maximum}"),
            Self::InvalidIndices => out.write_str("invalid source triangle indices"),
            Self::RepeatedCorner { triangle } =>
                write!(out, "source triangle {triangle} repeats a corner index"),
            Self::IncompatibleSource =>
                out.write_str("mesh does not match the refinement plan's source topology"),
            Self::IncompatiblePair =>
                out.write_str("shape endpoints must share index, UV and skin data"),
            Self::InvalidVertex { vertex } =>
                write!(out, "non-finite or invalid render attribute at source vertex {vertex}"),
            Self::InvalidMorphDeltas =>
                out.write_str("morph deltas must be absent or finite and match vertex count"),
            Self::InvalidInterpolatedNormal { vertex } =>
                write!(out, "interpolated normal cancels at render vertex {vertex}"),
            Self::InvalidGeometry { triangle } =>
                write!(out, "source triangle {triangle} is degenerate or its refined geometry collapsed or flipped"),
            Self::CollapsedUv { triangle } =>
                write!(out, "refinement of source triangle {triangle} collapsed or flipped a nondegenerate UV chart"),
            Self::Budget { resource, required, limit } =>
                write!(out, "linear refinement requires {required} {resource}, limit is {limit}"),
            Self::Overflow => out.write_str("linear refinement count or byte-size overflow"),
            Self::Allocation => out.write_str("could not reserve memory for linear refinement"),
        }
    }
}

impl std::error::Error for SubdivisionError {}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    pub(crate) vertices: [u32; 3],
    pub(crate) numerator: [u8; 3],
}

#[derive(Debug)]
pub struct LinearSubdivisionPlan {
    coarse_indices: Vec<u32>,
    coarse_vertices: usize,
    denominator: u8,
    indices: Vec<u32>,
    samples: Vec<Sample>,
    references: Vec<ReferenceTriangle>,
    stats: SubdivisionStats,
    max_bytes: usize,
}

type Result<T> = std::result::Result<T, SubdivisionError>;

fn checked_product(a: usize, b: usize) -> Result<usize> {
    a.checked_mul(b).ok_or(SubdivisionError::Overflow)
}

fn checked_sum(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(SubdivisionError::Overflow)
}

fn bytes_of<T>(len: usize) -> Result<usize> {
    checked_product(size_of::<T>(), len)
}

fn check_budget(resource: &'static str, required: usize, limit: usize) -> Result<()> {
    if required > limit {
        Err(SubdivisionError::Budget { resource, required, limit })
    } else {
        Ok(())
    }
}

fn reserve<T>(capacity: usize) -> Result<Vec<T>> {
    let mut value = Vec::new();
    value
        .try_reserve_exact(capacity)
        .map_err(|_| SubdivisionError::Allocation)?;
    Ok(value)
}

fn copy_slice<T: Copy>(source: &[T]) -> Result<Vec<T>> {
    let mut result = reserve(source.len())?;
    result.extend_from_slice(source);
    Ok(result)
}

pub(crate) fn edge(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

fn barycentric(n: usize, b: usize, c: usize) -> [u8; 3] {
    [(n - b - c) as u8, b as u8, c as u8]
}

fn grid_offset(n: usize, b: usize, c: usize) -> usize {
    // The rows have n+1, n, ..., 1 elements.
    b * (2 * n + 3 - b) / 2 + c
}

impl LinearSubdivisionPlan {
    pub fn new(
        indices: &[u32],
        vertex_count: usize,
        levels: u8,
        limits: SubdivisionLimits,
    ) -> Result<Self> {
        if levels > MAX_LEVELS {
            return Err(SubdivisionError::UnsupportedLevel {
                requested: levels,
                maximum: MAX_LEVELS,
            });
        }
        let ceiling = SubdivisionLimits::default();
        let max_bytes = limits.max_bytes.min(ceiling.max_bytes);
        let max_vertices = limits.max_vertices.min(ceiling.max_vertices);
        check_budget("vertices", vertex_count, max_vertices)?;
        if indices.is_empty() || !indices.len().is_multiple_of(3) {
            return Err(SubdivisionError::InvalidIndices);
        }
        let coarse_triangles = indices.len() / 3;
        let n = 1usize << levels;
        let triangles = checked_product(coarse_triangles, n * n)?;
        check_budget("triangles", triangles, limits.max_triangles.min(ceiling.max_triangles))?;
        if indices.iter().any(|&index| index as usize >= vertex_count) {
            return Err(SubdivisionError::InvalidIndices);
        }
        let output_indices = checked_product(triangles, 3)?;
        let index_bytes = bytes_of::<u32>(output_indices)?;
        let edge_capacity = if levels == 0 { 0 } else { indices.len() };
        let edges_bytes = bytes_of::<[u32; 2]>(edge_capacity)?;
        check_budget("helper bytes", edges_bytes, max_bytes)?;

        // Sort in the original index domain. An edge shared by two faces has
        // one row of new vertices; a chart seam uses two separate rows.
        let mut edges = reserve(edge_capacity)?;
        for (triangle, &[a, b, c]) in indices.as_chunks::<3>().0.iter().enumerate() {
            if a == b || b == c || c == a {
                return Err(SubdivisionError::RepeatedCorner { triangle });
            }
            if levels != 0 {
                edges.extend([edge(a, b), edge(b, c), edge(c, a)]);
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let edge_samples = checked_product(edges.len(), n - 1)?;
        let interior_per_face = (n - 1) * n.saturating_sub(2) / 2;
        let interior_samples = checked_product(coarse_triangles, interior_per_face)?;
        let sample_count = checked_sum(edge_samples, interior_samples)?;
        let vertices = checked_sum(vertex_count, sample_count)?;
        check_budget("vertices", vertices, max_vertices)?;
        // Count the phase overlap conservatively (edge capacity plus retained
        // plan plus both output endpoints), including optional morph arrays.
        let vertex_bytes = bytes_of::<GarmentVertex>(vertices)?;
        let morph_bytes = bytes_of::<[f32; 3]>(vertices)?;
        let mesh_bytes = checked_sum(checked_sum(vertex_bytes, morph_bytes)?, index_bytes)?;
        let plan_bytes = [
            edges_bytes,
            bytes_of::<u32>(indices.len())?,
            index_bytes,
            bytes_of::<Sample>(sample_count)?,
            bytes_of::<ReferenceTriangle>(triangles)?,
        ]
        .into_iter()
        .try_fold(0, checked_sum)?;
        let estimated_bytes = checked_sum(plan_bytes, checked_product(2, mesh_bytes)?)?;
        check_budget("helper bytes", estimated_bytes, max_bytes)?;

        let mut plan = Self {
            coarse_indices: copy_slice(indices)?,
            coarse_vertices: vertex_count,
            denominator: n as u8,
            indices: reserve(output_indices)?,
            samples: reserve(sample_count)?,
            references: reserve(triangles)?,
            stats: SubdivisionStats { triangles, vertices, estimated_bytes },
            max_bytes,
        };
        for &[lo, hi] in &edges {
            for step in 1..n {
                plan.samples.push(Sample {
                    vertices: [lo, hi, lo],
                    numerator: [(n - step) as u8, step as u8, 0],
                });
            }
        }
        for (face, &corners) in indices.as_chunks::<3>().0.iter().enumerate() {
            let mut grid = [0u32; MAX_FACE_POINTS];
            for b in 0..=n {
                for c in 0..=n-b {
                    let bary = barycentric(n, b, c);
                    let idx = if let Some(corner) = bary.iter().position(|&w| w as usize == n) {
                        corners[corner]
                    } else if let Some(zero) = bary.iter().position(|&w| w == 0) {
                        let a = (zero + 1) % 3;
                        let b = (zero + 2) % 3;
                        let pair = edge(corners[a], corners[b]);
                        let row = edges.binary_search(&pair).expect("source edge was collected");
                        let step = if corners[a] == pair[1] { bary[a] } else { bary[b] };
                        (vertex_count + row * (n - 1) + step as usize - 1) as u32
                    } else {
                        let index = (vertex_count + plan.samples.len()) as u32;
                        plan.samples.push(Sample { vertices: corners, numerator: bary });
                        index
                    };
                    grid[grid_offset(n, b, c)] = idx;
                }
            }
            let mut emit = |coords: [(usize, usize); 3]| {
                plan.indices.extend(coords.map(|(b, c)| grid[grid_offset(n, b, c)]));
                plan.references.push(ReferenceTriangle {
                    source_triangle: face as u32,
                    corners: coords.map(|(b, c)| barycentric(n, b, c)),
                });
            };
            for b in 0..n {
                for c in 0..n-b {
                    emit([(b,c), (b+1,c), (b,c+1)]);
                    if c + 1 < n - b {
                        emit([(b+1,c), (b+1,c+1), (b,c+1)]);
                    }
                }
            }
        }
        debug_assert_eq!(plan.indices.len(), output_indices);
        debug_assert_eq!(plan.samples.len(), sample_count);
        debug_assert_eq!(plan.references.len(), triangles);
        Ok(plan)
    }

    /// Returns `(source_vertex_ids, dyadic_numerator)` for a refined vertex.
    /// Divide each numerator by [`Self::denominator`] for barycentric weights.
    pub fn vertex_sample(&self, refined_vertex: usize) -> Option<([u32; 3], [u8; 3])> {
        if refined_vertex < self.coarse_vertices {
            let v = refined_vertex as u32;
            Some(([v, v, v], [self.denominator, 0, 0]))
        } else {
            self.samples
                .get(refined_vertex - self.coarse_vertices)
                .map(|s| (s.vertices, s.numerator))
        }
    }

    pub fn stats(&self) -> SubdivisionStats {
        self.stats
    }

    pub fn denominator(&self) -> u8 {
        self.denominator
    }

    pub fn coarse_vertex_count(&self) -> usize {
        self.coarse_vertices
    }

    pub fn coarse_indices(&self) -> &[u32] {
        &self.coarse_indices
    }

    pub fn refined_indices(&self) -> &[u32] {
        &self.indices
    }

    pub fn reference_triangles(&self) -> &[ReferenceTriangle] {
        &self.references
    }

    /// Return one deterministic exact dyadic source-triangle reference for each
    /// vertex in the refined output domain.
    pub fn vertex_references(&self) -> Vec<VertexSourceRef> {
        let mut refs: Vec<Option<VertexSourceRef>> = vec![None; self.stats.vertices];
        for (tri, reference) in self.indices.as_chunks::<3>().0.iter().zip(&self.references) {
            for (corner, &vertex) in tri.iter().enumerate() {
                let slot = &mut refs[vertex as usize];
                if slot.is_none() {
                    *slot = Some(VertexSourceRef {
                        source_triangle: reference.source_triangle,
                        barycentric_num: reference.corners[corner],
                        denominator: self.denominator,
                    });
                }
            }
        }
        refs.into_iter()
            
            .map(|entry| {
                entry.unwrap_or(VertexSourceRef {
                    source_triangle: 0,
                    barycentric_num: [self.denominator, 0, 0],
                    denominator: self.denominator,
                })
            })
            .collect()
    }

    pub fn apply_pair(
        &self,
        basis: &GeneratedMesh,
        released: Option<&GeneratedMesh>,
    ) -> Result<(GeneratedMesh, Option<GeneratedMesh>)> {
        self.check_source(basis)?;
        if let Some(other) = released {
            self.check_source(other)?;
            if basis.quads != other.quads
                || basis.vertices.iter().zip(&other.vertices).any(|(a, b)| {
                    a.uv.map(f32::to_bits) != b.uv.map(f32::to_bits)
                        || a.joints != b.joints
                        || a.weights.map(f32::to_bits) != b.weights.map(f32::to_bits)
                })
            {
                return Err(SubdivisionError::IncompatiblePair);
            }
        }
        // Original mode additionally copies the authored quad list, which is
        // omitted for any nonzero level (the refined surface is triangular).
        let extra = |mesh: &GeneratedMesh| {
            let quads = if self.denominator == 1 { mesh.quads.len() } else { 0 };
            checked_sum(bytes_of::<[u32; 4]>(quads)?, mesh.name.len())
        };
        let mut bytes = checked_sum(self.stats.estimated_bytes, extra(basis)?)?;
        if let Some(other) = released {
            bytes = checked_sum(bytes, extra(other)?)?;
        }
        check_budget("helper bytes", bytes, self.max_bytes)?;
        let basis = self.refine(basis)?;
        let release = released.map(|mesh| self.refine(mesh)).transpose()?;
        Ok((basis, release))
    }

    fn check_source(&self, mesh: &GeneratedMesh) -> Result<()> {
        check_source_mesh(mesh, self.coarse_vertices, &self.coarse_indices)
    }

    fn refine(&self, mesh: &GeneratedMesh) -> Result<GeneratedMesh> {
        let mut vertices = reserve(self.stats.vertices)?;
        vertices.extend_from_slice(&mesh.vertices);
        let has_morph = !mesh.squish_morph_deltas.is_empty();
        let mut morphs = reserve(if has_morph { self.stats.vertices } else { 0 })?;
        morphs.extend_from_slice(&mesh.squish_morph_deltas);
        for &sample in &self.samples {
            let source = sample.vertices.map(|v| mesh.vertices[v as usize]);
            let w = sample.numerator.map(|n| f64::from(n) / f64::from(self.denominator));
            let mut v = source[0];
            v.position = blend(source.map(|v| v.position), w);
            v.normal = unit(blend(source.map(|v| v.normal), w).map(f64::from))
                .ok_or(SubdivisionError::InvalidInterpolatedNormal { vertex: vertices.len() })?;
            v.uv = blend(source.map(|v| v.uv), w);
            [v.stretch, v.s_param] = blend(source.map(|v| [v.stretch, v.s_param]), w);
            (v.joints, v.weights) = skin(source, w);
            // New tangent frames need the final UV corner-domain pass. Do not
            // interpolate handedness, especially across mirrored charts.
            v.tangent = [0.0; 4];
            vertices.push(v);
            if has_morph {
                morphs.push(blend(
                    sample.vertices.map(|i| mesh.squish_morph_deltas[i as usize]),
                    w,
                ));
            }
        }
        if self.denominator != 1 {
            check_refined_faces(mesh, &vertices, &self.indices, &self.references)?;
        }
        let mut name = String::new();
        name.try_reserve_exact(mesh.name.len()).map_err(|_| SubdivisionError::Allocation)?;
        name.push_str(&mesh.name);
        Ok(GeneratedMesh {
            name,
            vertices,
            quads: if self.denominator == 1 { copy_slice(&mesh.quads)? } else { Vec::new() },
            indices: copy_slice(&self.indices)?,
            squish_morph_deltas: morphs,
        })
    }
}

pub(crate) fn check_source_mesh(
    mesh: &GeneratedMesh,
    expected_vertices: usize,
    expected_indices: &[u32],
) -> Result<()> {
    if mesh.vertices.len() != expected_vertices || mesh.indices != expected_indices {
        return Err(SubdivisionError::IncompatibleSource);
    }
    if (!mesh.squish_morph_deltas.is_empty()
        && mesh.squish_morph_deltas.len() != mesh.vertices.len())
        || mesh.squish_morph_deltas.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(SubdivisionError::InvalidMorphDeltas);
    }
    for (vertex, v) in mesh.vertices.iter().enumerate() {
        if v.position.iter().chain(&v.normal).chain(&v.tangent).chain(&v.uv).any(|x| !x.is_finite())
            || !v.stretch.is_finite()
            || !v.s_param.is_finite()
            || v.normal.iter().all(|&x| x == 0.0)
            || v.weights.iter().any(|&x| !x.is_finite() || x < 0.0)
            || (v.weights.into_iter().map(f64::from).sum::<f64>() - 1.0).abs() > 1e-4
        {
            return Err(SubdivisionError::InvalidVertex { vertex });
        }
    }
    Ok(())
}

pub(crate) fn blend<const N: usize>(values: [[f32; N]; 3], w: [f64; 3]) -> [f32; N] {
    std::array::from_fn(|i| {
        (f64::from(values[0][i]) * w[0]
            + f64::from(values[1][i]) * w[1]
            + f64::from(values[2][i]) * w[2]) as f32
    })
}

pub(crate) fn unit(x: [f64; 3]) -> Option<[f32; 3]> {
    let length = dot(x, x).sqrt();
    (length.is_finite() && length > 1e-8).then(|| x.map(|v| (v / length) as f32))
}

pub(crate) fn skin(source: [GarmentVertex; 3], bary: [f64; 3]) -> ([u16; 4], [f32; 4]) {
    let mut influences = [(0u16, 0f64); 12];
    let mut len = 0;
    for (vertex, corner_weight) in source.iter().zip(bary) {
        for (&joint, &weight) in vertex.joints.iter().zip(&vertex.weights) {
            let score = f64::from(weight) * corner_weight;
            if score == 0.0 {
                continue;
            }
            if let Some(entry) = influences[..len].iter_mut().find(|e| e.0 == joint) {
                entry.1 += score;
            } else {
                influences[len] = (joint, score);
                len += 1;
            }
        }
    }
    influences[..len].sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let ranked = &influences[..len.min(4)];
    let sum = ranked.iter().map(|entry| entry.1).sum::<f64>();
    let (mut joints, mut weights) = ([0; 4], [0.0; 4]);
    for (i, (joint, score)) in ranked.iter().enumerate() {
        joints[i] = *joint;
        weights[i] = (score / sum) as f32;
    }
    (joints, weights)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0]*b[0] + a[1]*b[1] + a[2]*b[2]
}

fn face_area([a, b, c]: [&GarmentVertex; 3]) -> [f64; 3] {
    let a = a.position.map(f64::from);
    let b = b.position.map(f64::from);
    let c = c.position.map(f64::from);
    let [x,y,z]: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let [s,t,u]: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
    [y*u - z*t, z*s - x*u, x*t - y*s]
}

fn uv_determinant(vertices: [&GarmentVertex; 3]) -> f64 {
    // The export tangent builder uses the glTF V round-trip.
    let [a,b,c] = vertices.map(|v| [f64::from(v.uv[0]), f64::from(1.0 - (1.0 - v.uv[1]))]);
    (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0])
}

pub(crate) fn check_refined_faces(
    source: &GeneratedMesh,
    vertices: &[GarmentVertex],
    indices: &[u32],
    references: &[ReferenceTriangle],
) -> Result<()> {
    let mut last_parent = None;
    let mut coarse_area = [0.0; 3];
    let mut coarse_uv = 0.0;
    for (&corners, reference) in indices.as_chunks::<3>().0.iter().zip(references) {
        let triangle = reference.source_triangle as usize;
        if last_parent != Some(triangle) {
            let parent = &source.indices.as_chunks::<3>().0[triangle];
            let corners = parent.map(|v| &source.vertices[v as usize]);
            coarse_area = face_area(corners);
            coarse_uv = uv_determinant(corners);
            last_parent = Some(triangle);
        }
        let corners = corners.map(|v| &vertices[v as usize]);
        if dot(coarse_area, face_area(corners)) <= 0.0 {
            return Err(SubdivisionError::InvalidGeometry { triangle });
        }
        // Existing collapsed UVs are left to the exporter's established
        // missing-tangent policy; do not conceal a *new* collapse or flip.
        let child_uv = uv_determinant(corners);
        if coarse_uv != 0.0 && (child_uv == 0.0 || child_uv.signum() != coarse_uv.signum()) {
            return Err(SubdivisionError::CollapsedUv { triangle });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn v(position: [f32; 3], uv: [f32; 2]) -> GarmentVertex {
        GarmentVertex {
            position, uv, normal: [0.0, 0.0, 1.0], tangent: [1.0, 0.0, 0.0, 1.0],
            stretch: 1.0, s_param: uv[1], joints: [8, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0],
        }
    }

    fn mesh(vertices: Vec<GarmentVertex>, indices: Vec<u32>) -> GeneratedMesh {
        GeneratedMesh { name: "synthetic".into(), vertices, quads: vec![], indices, squish_morph_deltas: vec![] }
    }

    fn square() -> GeneratedMesh {
        mesh(vec![
            v([0.,0.,0.], [0.,0.]), v([1.,0.,0.], [1.,0.]),
            v([1.,1.,0.], [1.,1.]), v([0.,1.,0.], [0.,1.]),
        ], vec![0,1,2,0,2,3])
    }

    fn bytes(vertices: &[GarmentVertex]) -> Vec<[u32; 22]> {
        vertices.iter().map(|v| {
            let mut values = [0;22];
            values[..3].copy_from_slice(&v.position.map(f32::to_bits));
            values[3..6].copy_from_slice(&v.normal.map(f32::to_bits));
            values[6..10].copy_from_slice(&v.tangent.map(f32::to_bits));
            values[10..12].copy_from_slice(&v.uv.map(f32::to_bits));
            values[12] = v.stretch.to_bits();
            values[13] = v.s_param.to_bits();
            values[14..18].copy_from_slice(&v.weights.map(f32::to_bits));
            values[18..22].copy_from_slice(&v.joints.map(u32::from));
            values
        }).collect()
    }

    fn boundary_count(mesh: &GeneratedMesh) -> usize {
        let mut counts = BTreeMap::new();
        for &[a,b,c] in mesh.indices.as_chunks::<3>().0 {
            for e in [edge(a,b), edge(b,c), edge(c,a)] {
                *counts.entry(e).or_insert(0) += 1;
            }
        }
        assert!(counts.values().all(|&count| count <= 2));
        counts.values().filter(|&&count| count == 1).count()
    }

    #[test]
    fn chart_lattice_is_exact_barycentric_deterministic_and_conforming() {
        let source = square();
        for (level, n, count) in [(1, 2, 9), (2, 4, 25), (3, 8, 81)] {
            let plan = LinearSubdivisionPlan::new(&source.indices, 4, level, SubdivisionLimits::default()).unwrap();
            let (output, none) = plan.apply_pair(&source, None).unwrap();
            assert!(none.is_none());
            assert_eq!(plan.stats().triangles, 2*n*n);
            assert_eq!(plan.stats().vertices, count);
            assert_eq!(output.vertices.len(), count);
            assert_eq!(boundary_count(&output), 4*n);
            assert_eq!(bytes(&output.vertices[..4]), bytes(&source.vertices));
            assert_eq!(output.indices, plan.apply_pair(&source, None).unwrap().0.indices);
            for (indices, reference) in output.indices.as_chunks::<3>().0.iter().zip(plan.reference_triangles()) {
                let face = reference.source_triangle as usize;
                let source_face = source.indices.as_chunks::<3>().0[face].map(|i| source.vertices[i as usize]);
                for (corner, &index) in indices.iter().enumerate() {
                    let bary = reference.corners[corner];
                    assert_eq!(usize::from(bary[0])+usize::from(bary[1])+usize::from(bary[2]), n);
                    let weights = bary.map(|b| f64::from(b) / n as f64);
                    assert_eq!(output.vertices[index as usize].position, blend(source_face.map(|v| v.position), weights));
                }
            }
        }
    }

    #[test]
    fn duplicate_mirror_seam_has_equal_positions_and_separate_uv_charts() {
        let source = mesh(vec![
            v([0.,0.,0.], [0.95,0.1]), v([1.,0.,0.], [0.99,0.1]), v([1.,1.,0.], [0.99,0.4]),
            v([1.,1.,0.], [0.01,0.4]), v([0.,0.,0.], [0.05,0.1]), v([0.,1.,0.], [0.05,0.4]),
        ], vec![0,1,2,4,3,5]);
        let plan = LinearSubdivisionPlan::new(&source.indices, 6, 2, SubdivisionLimits::default()).unwrap();
        let (out, _) = plan.apply_pair(&source, None).unwrap();
        for &x in &[0.25, 0.5, 0.75] {
            let coincident: Vec<_> = out.vertices.iter().filter(|v| v.position == [x,x,0.]).collect();
            assert_eq!(coincident.len(), 2);
            assert!(coincident.iter().any(|v| v.uv[0] > 0.95));
            assert!(coincident.iter().any(|v| v.uv[0] < 0.05));
            assert_eq!(coincident[0].position.map(f32::to_bits), coincident[1].position.map(f32::to_bits));
        }
        assert_eq!(boundary_count(&out), 24);
    }

    #[test]
    fn closed_toe_and_open_cuff_stay_in_source_envelope() {
        let source = mesh(vec![
            v([ 1., 0., 1.], [1.,0.5]), v([0., 1., 1.], [0.5,1.]),
            v([-1., 0., 1.], [0.,0.5]), v([0.,-1., 1.], [0.5,0.]),
            v([ 0., 0., 0.], [0.5,0.5]),
        ], vec![4,0,1,4,1,2,4,2,3,4,3,0]);
        let plan = LinearSubdivisionPlan::new(&source.indices, 5, 2, SubdivisionLimits::default()).unwrap();
        let (out, _) = plan.apply_pair(&source, None).unwrap();
        assert_eq!(out.tri_count(), 64);
        assert_eq!(boundary_count(&out), 16);
        assert_eq!(out.vertices.iter().filter(|v| v.position[2] == 0.).count(), 1);
        assert!(out.vertices.iter().all(|v| v.position[0].abs()+v.position[1].abs() <= v.position[2]));
    }

    #[test]
    fn endpoint_pair_shares_topology_uv_and_ranked_weights() {
        let mut source = square();
        source.vertices[0].joints = [2, 4, 8, 10];
        source.vertices[0].weights = [0.25;4];
        source.vertices[1].joints = [2, 3, 5, 7];
        source.vertices[1].weights = [0.25;4];
        source.squish_morph_deltas = vec![[0.25,0.,0.];4];
        let mut release = source.clone();
        release.vertices[1].position[2] = 0.2;
        let plan = LinearSubdivisionPlan::new(&source.indices, 4, 2, SubdivisionLimits::default()).unwrap();
        let (basis, other) = plan.apply_pair(&source, Some(&release)).unwrap();
        let other = other.unwrap();
        let (i, midpoint) = basis.vertices.iter().enumerate().find(|(_,v)| v.position == [0.5,0.,0.]).unwrap();
        assert_eq!(midpoint.joints, [2,3,4,5]);
        assert_eq!(midpoint.weights, [0.4,0.2,0.2,0.2]);
        assert_eq!(other.vertices[i].position, [0.5,0.,0.1]);
        assert_eq!(basis.indices, other.indices);
        assert_eq!(basis.squish_morph_deltas[i], [0.25,0.,0.]);
        for (a, b) in basis.vertices.iter().zip(&other.vertices) {
            assert_eq!(a.uv, b.uv);
            assert_eq!(a.joints, b.joints);
            assert_eq!(a.weights, b.weights);
        }
        release.vertices[1].uv[0] = 0.8;
        assert_eq!(plan.apply_pair(&source, Some(&release)).unwrap_err(), SubdivisionError::IncompatiblePair);
    }

    #[test]
    fn identity_preserves_quads_and_existing_vertex_bytes() {
        let mut source = square();
        source.quads = vec![[0,1,2,3]];
        let plan = LinearSubdivisionPlan::new(&source.indices, 4, 0, SubdivisionLimits::default()).unwrap();
        let (out, _) = plan.apply_pair(&source, None).unwrap();
        assert_eq!(out.indices, source.indices);
        assert_eq!(out.quads, source.quads);
        assert_eq!(bytes(&out.vertices), bytes(&source.vertices));
    }

    #[test]
    fn rejects_bad_budget_topology_and_new_degenerate_faces() {
        let source = square();
        let limits = SubdivisionLimits { max_triangles: 7, ..SubdivisionLimits::default() };
        assert!(matches!(LinearSubdivisionPlan::new(&source.indices, 4, 1, limits),
            Err(SubdivisionError::Budget { resource: "triangles", required: 8, limit: 7 })));
        let limits = SubdivisionLimits { max_vertices: 8, ..SubdivisionLimits::default() };
        assert!(matches!(LinearSubdivisionPlan::new(&source.indices, 4, 1, limits),
            Err(SubdivisionError::Budget { resource: "vertices", required: 9, limit: 8 })));
        let limits = SubdivisionLimits { max_bytes: 64, ..SubdivisionLimits::default() };
        assert!(matches!(LinearSubdivisionPlan::new(&source.indices, 4, 1, limits),
            Err(SubdivisionError::Budget { resource: "helper bytes", .. })));
        assert!(matches!(LinearSubdivisionPlan::new(&[0,0,1], 2, 1, SubdivisionLimits::default()),
            Err(SubdivisionError::RepeatedCorner { triangle: 0 })));
        assert!(matches!(LinearSubdivisionPlan::new(&[0,1,8], 2, 1, SubdivisionLimits::default()),
            Err(SubdivisionError::InvalidIndices)));
        let mut source = mesh(vec![
            v([0.,0.,0.], [1.,0.]), v([1.,0.,0.], [1.+f32::EPSILON,0.]),
            v([0.,1.,0.], [1.,1.]),
        ], vec![0,1,2]);
        let plan = LinearSubdivisionPlan::new(&source.indices, 3, 1, SubdivisionLimits::default()).unwrap();
        assert_eq!(plan.apply_pair(&source,None).unwrap_err(), SubdivisionError::CollapsedUv { triangle: 0 });
        source.vertices[1].position = source.vertices[0].position;
        assert_eq!(plan.apply_pair(&source,None).unwrap_err(), SubdivisionError::InvalidGeometry { triangle: 0 });
        source.vertices[0].normal[0] = f32::NAN;
        assert_eq!(plan.apply_pair(&source,None).unwrap_err(), SubdivisionError::InvalidVertex { vertex: 0 });
    }
}
