//! 2:1 graded Red-Green conforming planner with an exact triangle budget.
//!
//! Faces carry a level `L` (`2^L x 2^L` Red lattice). Across every physical
//! edge levels differ by at most one, and each face has at most one Green
//! edge (an edge whose neighbour is finer); that edge's Red sub-triangles are
//! split at the exact midpoint, so the mesh has no T-junctions.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, VecDeque};

use reachin_core::adaptive_refinement::{
    AdaptiveBudgetReport, AdaptiveBudgetShortfall, AdaptiveRefinementConfig,
    MAX_ADAPTIVE_SUBDIVISION_LEVEL,
};

use super::{
    AdaptiveErrorMap, AdaptiveSignalInputs, FaceErrorSample, PhysicalAdjacency,
    error_field::validate_triangle_mesh,
};
use crate::{
    GarmentVertex, GeneratedMesh,
    render_subdivision::{
        ContactSurface, ReferenceTriangle, Sample, SubdivisionError, SubdivisionLimits,
        SubdivisionStats, VertexSourceRef, blend, check_refined_faces, check_source_mesh,
        reconstruct_contact_from_refined, skin, unit,
    },
};

type Adj = [Vec<u32>; 3];

fn has_finer_neighbor(levels: &[u8], adj: &[Adj], f: usize) -> bool {
    adj[f].iter().flatten().any(|&g| levels[g as usize] > levels[f])
}

/// Exact triangle count of one face: Red lattice plus its Green splits.
fn face_cost(level_of: &dyn Fn(usize) -> u8, adj: &[Adj], f: usize) -> usize {
    let l = level_of(f);
    let green = adj[f].iter().flatten().any(|&g| level_of(g as usize) > l);
    (1usize << (2 * l)) + if green { 1usize << l } else { 0 }
}

fn total_cost(levels: &[u8], adj: &[Adj]) -> usize {
    (0..levels.len()).map(|f| face_cost(&|i| levels[i], adj, f)).sum()
}

/// Incremental 2:1 grading and single-Green-edge closure over `levels`.
struct Closure<'a> {
    adj: &'a [Adj],
    max_level: u8,
    levels: Vec<u8>,
}

impl Closure<'_> {
    fn raise(&mut self, f: usize, to: u8, log: &mut Vec<(usize, u8)>, queue: &mut VecDeque<usize>) {
        log.push((f, self.levels[f]));
        self.levels[f] = to;
        queue.push_back(f);
        queue.extend(self.adj[f].iter().flatten().map(|&g| g as usize));
    }

    /// Raise `seed` to `level` and restore the fixed point, logging old values.
    fn bump(&mut self, seed: usize, level: u8, log: &mut Vec<(usize, u8)>) {
        let mut queue = VecDeque::new();
        self.raise(seed, level, log, &mut queue);
        let adj = self.adj;
        while let Some(x) = queue.pop_front() {
            for edge in &adj[x] {
                for &g in edge {
                    let g = g as usize;
                    if self.levels[g] + 1 < self.levels[x] {
                        let to = self.levels[x] - 1;
                        self.raise(g, to, log, &mut queue);
                    }
                }
            }
            let finer_max = self.adj[x].iter().flatten().map(|&g| self.levels[g as usize]).max();
            if let Some(m) = finer_max
                && m > self.levels[x] + 1
            {
                self.raise(x, m - 1, log, &mut queue);
            }
            let green_edges = self.adj[x]
                .iter()
                .filter(|edge| edge.iter().any(|&g| self.levels[g as usize] > self.levels[x]))
                .count();
            if green_edges >= 2 && self.levels[x] < self.max_level {
                let to = self.levels[x] + 1;
                self.raise(x, to, log, &mut queue);
            }
        }
    }

    /// Cost change of the logged edit (levels already applied).
    fn delta(&self, log: &[(usize, u8)]) -> isize {
        let mut old: HashMap<usize, u8> = HashMap::new();
        for &(f, l) in log {
            old.entry(f).or_insert(l);
        }
        let mut touched: Vec<usize> = old.keys().copied().collect();
        for &f in old.keys() {
            touched.extend(self.adj[f].iter().flatten().map(|&g| g as usize));
        }
        touched.sort_unstable();
        touched.dedup();
        let before = |i: usize| old.get(&i).copied().unwrap_or(self.levels[i]);
        let after = |i: usize| self.levels[i];
        touched
            .iter()
            .map(|&f| face_cost(&after, self.adj, f) as isize - face_cost(&before, self.adj, f) as isize)
            .sum()
    }

    fn rollback(&mut self, log: &[(usize, u8)]) {
        for &(f, l) in log.iter().rev() {
            self.levels[f] = l;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct HeapEntry {
    score: f32,
    face: usize,
    target_level: u8,
}

impl PartialEq for HeapEntry {
    fn eq(&self, other: &Self) -> bool {
        self.score.to_bits() == other.score.to_bits()
            && self.face == other.face
            && self.target_level == other.target_level
    }
}

impl Eq for HeapEntry {}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| other.face.cmp(&self.face))
            .then_with(|| other.target_level.cmp(&self.target_level))
    }
}

/// Deterministic marginal-gain (error per added triangle proxy) fixed-budget
/// level assignment using a max-heap.
fn assign_levels(errors: &[f32], adj: &[Adj], max_level: u8, target: usize) -> Vec<u8> {
    let n = errors.len();
    let mut closure = Closure { adj, max_level, levels: vec![0; n] };
    let mut total = n;
    if max_level >= 1 && target > total {
        let mut heap: BinaryHeap<HeapEntry> = (0..n)
            .filter(|&f| errors[f] > 0.0)
            .map(|f| HeapEntry {
                score: errors[f],
                face: f,
                target_level: 1,
            })
            .collect();
        let mut touched: Vec<usize> = Vec::new();
        while let Some(HeapEntry { face, target_level, .. }) = heap.pop() {
            if total == target || target - total < 2 {
                break;
            }
            if closure.levels[face] >= target_level {
                continue;
            }
            let mut log = Vec::new();
            closure.bump(face, target_level, &mut log);
            let delta = closure.delta(&log);
            if total as isize + delta <= target as isize {
                total = (total as isize + delta) as usize;
                touched.clear();
                touched.extend(log.iter().map(|&(x, _)| x));
                touched.sort_unstable();
                touched.dedup();
                for &x in &touched {
                    let level = closure.levels[x];
                    if level < max_level && errors[x] > 0.0 {
                        heap.push(HeapEntry {
                            score: errors[x] / 4.0_f32.powi(i32::from(level)),
                            face: x,
                            target_level: level + 1,
                        });
                    }
                }
            } else {
                closure.rollback(&log);
            }
        }
    }
    debug_assert_eq!(total, total_cost(&closure.levels, adj));
    debug_assert!((0..n).all(|f| {
        let g = closure.adj[f]
            .iter()
            .filter(|e| e.iter().any(|&nb| closure.levels[nb as usize] > closure.levels[f]))
            .count();
        g <= 1
            && closure.adj[f]
                .iter()
                .flatten()
                .all(|&nb| closure.levels[f].abs_diff(closure.levels[nb as usize]) <= 1)
    }));
    closure.levels
}

/// Conforming adaptive dyadic refinement of one source mesh.
#[derive(Debug)]
pub struct AdaptiveSubdivisionPlan {
    coarse_indices: Vec<u32>,
    coarse_vertices: usize,
    denominator: u8,
    indices: Vec<u32>,
    samples: Vec<Sample>,
    references: Vec<ReferenceTriangle>,
    stats: SubdivisionStats,
    max_bytes: usize,
    levels: Vec<u8>,
    max_level_delta: u8,
}

type Result<T> = std::result::Result<T, SubdivisionError>;

fn bytes_of<T>(len: usize) -> Result<usize> {
    size_of::<T>().checked_mul(len).ok_or(SubdivisionError::Overflow)
}

fn add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(SubdivisionError::Overflow)
}

fn check_budget(resource: &'static str, required: usize, limit: usize) -> Result<()> {
    if required > limit {
        Err(SubdivisionError::Budget { resource, required, limit })
    } else {
        Ok(())
    }
}

fn multiply(a: usize, b: usize) -> Result<usize> {
    a.checked_mul(b).ok_or(SubdivisionError::Overflow)
}

fn reserve<T>(capacity: usize) -> Result<Vec<T>> {
    let mut output = Vec::new();
    output.try_reserve_exact(capacity).map_err(|_| SubdivisionError::Allocation)?;
    Ok(output)
}

/// Conservative helper estimate, not an allocator/RSS limit. Physical
/// adjacency admits at most one other face per edge. Include weld and edge
/// map storage, the optional collider BVH, signals/error map and temporary
/// level-closure log, queue, hash map and heap. Caller-owned inputs and other
/// concurrently held meshes are outside the helper budget.
pub(super) fn preflight_build(
    source: &GeneratedMesh,
    collider: Option<&GeneratedMesh>,
    max_level: u8,
    limits: SubdivisionLimits,
) -> Result<usize> {
    let ceiling = SubdivisionLimits::default();
    let faces = source.tri_count();
    check_budget("vertices", source.vertex_count(), limits.max_vertices.min(ceiling.max_vertices))?;
    check_budget("triangles", faces, limits.max_triangles.min(ceiling.max_triangles))?;
    // Per-level growth: retained heap entries, speculative raises and each
    // raise's queued face and at most three neighbours. Allow spare capacity.
    let growth = multiply(
        2,
        size_of::<HeapEntry>() + size_of::<(usize, u8)>() + 4 * size_of::<usize>(),
    )?;
    let per_face = add(
        768 + size_of::<Adj>() + size_of::<FaceErrorSample>(),
        multiply(usize::from(max_level) + 1, growth)?,
    )?;
    let mut scratch = add(multiply(source.vertex_count(), 256)?, multiply(faces, per_face)?)?;
    if let Some(body) = collider {
        // The BVH stores promoted positions, bounds, indices and split nodes.
        scratch = add(scratch, multiply(body.tri_count(), 512)?)?;
    }
    check_budget("helper bytes", scratch, limits.max_bytes.min(ceiling.max_bytes))?;
    Ok(scratch)
}

const MAX_DIVISIONS: usize = 1 << MAX_ADAPTIVE_SUBDIVISION_LEVEL;
const GRID_WIDTH: usize = MAX_DIVISIONS + 1;

struct ChartEdgeSamples {
    corners: [u32; 2],
    // Bit s requests step s along the lower-to-higher index edge.
    steps: u8,
    ids: [Option<u32>; MAX_DIVISIONS - 1],
}

struct Emitter {
    indices: Vec<u32>,
    references: Vec<ReferenceTriangle>,
}

fn green_edge(levels: &[u8], adj: &[Adj], face: usize) -> Option<usize> {
    (0..3).find(|&k| adj[face][k].iter().any(|&g| levels[g as usize] > levels[face]))
}

impl AdaptiveSubdivisionPlan {
    /// Signals -> levels under `config.target_triangles` -> conforming mesh plan.
    pub fn build(
        source: &GeneratedMesh,
        config: &AdaptiveRefinementConfig,
        inputs: &AdaptiveSignalInputs<'_>,
        limits: SubdivisionLimits,
    ) -> std::result::Result<(Self, AdaptiveErrorMap, AdaptiveBudgetReport), String> {
        let original = source.tri_count();
        config.validate(original)?;
        let scratch = preflight_build(source, inputs.body_collider, config.max_level, limits)
            .map_err(|e| e.to_string())?;
        validate_triangle_mesh(source, "source")?;
        check_source_mesh(source, source.vertices.len(), &source.indices).map_err(|e| e.to_string())?;
        let adj = PhysicalAdjacency::build(source)?;
        let mut map = AdaptiveErrorMap::compute_with(source, config, inputs, &adj)?;
        let target = u32::from(config.target_triangles) as usize;
        let errors: Vec<f32> = map.faces.iter().map(|s| s.combined_error).collect();
        let levels = assign_levels(&errors, &adj.neighbors, config.max_level, target);
        for (sample, &level) in map.faces.iter_mut().zip(&levels) {
            sample.assigned_level = level;
        }
        let plan = Self::emit(source, levels, &adj.neighbors, scratch, limits)
            .map_err(|e| e.to_string())?;
        let actual = plan.stats.triangles;
        let mut level_face_counts = [0usize; 4];
        for &l in &plan.levels {
            level_face_counts[usize::from(l)] += 1;
        }
        let green = (0..original)
            .filter(|&f| has_finer_neighbor(&plan.levels, &adj.neighbors, f))
            .count();
        let max_used = plan.levels.iter().copied().max().unwrap_or(0);
        let shortfall = (actual < target).then(|| {
            if !errors.iter().any(|&e| e > 0.0) {
                AdaptiveBudgetShortfall::ZeroSignal
            } else if errors.iter().zip(&plan.levels).all(|(&e, &l)| e <= 0.0 || l >= config.max_level) {
                AdaptiveBudgetShortfall::MaxLevelLimit
            } else {
                AdaptiveBudgetShortfall::GradingClosureLimit
            }
        });
        let report = AdaptiveBudgetReport {
            original_triangles: original,
            target_triangles: target,
            actual_triangles: actual,
            budget_utilization: actual as f32 / target as f32,
            max_level_requested: config.max_level,
            max_level_used: max_used,
            level_face_counts,
            green_transition_faces: green,
            shortfall,
        };
        Ok((plan, map, report))
    }

    fn emit(
        source: &GeneratedMesh,
        levels: Vec<u8>,
        adj: &[Adj],
        planner_scratch: usize,
        limits: SubdivisionLimits,
    ) -> Result<Self> {
        let ceiling = SubdivisionLimits::default();
        let max_bytes = limits.max_bytes.min(ceiling.max_bytes);
        let vertex_count = source.vertex_count();
        let faces = source.indices.as_chunks::<3>().0;
        let triangles = total_cost(&levels, adj);
        check_budget("triangles", triangles, limits.max_triangles.min(ceiling.max_triangles))?;
        let output_indices = multiply(triangles, 3)?;
        let max_used = levels.iter().copied().max().unwrap_or(0);
        let d = 1u8 << max_used;

        // Count and deduplicate only coarse chart edges here. No refined
        // indices, references, or samples are allocated before their limits
        // pass; use chart indices, never welded physical vertex IDs.
        let edge_capacity = if max_used > 0 { source.indices.len() } else { 0 };
        let edge_bytes = bytes_of::<ChartEdgeSamples>(edge_capacity)?;
        let planning_and_edges = add(planner_scratch, edge_bytes)?;
        check_budget("helper bytes", planning_and_edges, max_bytes)?;
        let mut edges = reserve(edge_capacity)?;
        let mut interior_samples = 0;
        for (f, &corners) in faces.iter().enumerate() {
            let n = 1usize << levels[f];
            interior_samples = add(interior_samples, (n - 1) * n.saturating_sub(2) / 2)?;
            let green = green_edge(&levels, adj, f);
            for k in 0..3 {
                let stride = (d >> levels[f]) >> u8::from(green == Some(k));
                if stride < d {
                    let a = corners[k];
                    let b = corners[(k + 1) % 3];
                    let steps = (stride..d).step_by(usize::from(stride)).fold(0u8, |mask, s| mask | (1 << s));
                    edges.push(ChartEdgeSamples {
                        corners: [a.min(b), a.max(b)], steps, ids: [None; MAX_DIVISIONS - 1],
                    });
                }
            }
        }
        edges.sort_unstable_by_key(|edge| edge.corners);
        edges.dedup_by(|next, previous| {
            if next.corners == previous.corners {
                previous.steps |= next.steps;
                true
            } else {
                false
            }
        });
        let sample_count = edges.iter().try_fold(interior_samples, |total, edge| {
            add(total, edge.steps.count_ones() as usize)
        })?;
        let vertices = add(vertex_count, sample_count)?;
        check_budget("vertices", vertices, limits.max_vertices.min(ceiling.max_vertices))?;
        let index_bytes = bytes_of::<u32>(output_indices)?;
        let mesh_bytes = add(
            add(bytes_of::<GarmentVertex>(vertices)?, bytes_of::<[f32; 3]>(vertices)?)?,
            index_bytes,
        )?;
        let estimated_bytes = [
            planning_and_edges,
            bytes_of::<u8>(levels.len())?,
            bytes_of::<u32>(source.indices.len())?,
            index_bytes,
            bytes_of::<Sample>(sample_count)?,
            bytes_of::<ReferenceTriangle>(triangles)?,
            multiply(2, mesh_bytes)?,
        ]
        .into_iter()
        .try_fold(0, add)?;
        check_budget("helper bytes", estimated_bytes, max_bytes)?;

        let mut em = Emitter { indices: reserve(output_indices)?, references: reserve(triangles)? };
        let mut samples = reserve(sample_count)?;
        for (f, &corners) in faces.iter().enumerate() {
            let green_count = (0..3)
                .filter(|&k| adj[f][k].iter().any(|&g| levels[g as usize] > levels[f]))
                .count();
            debug_assert!(
                green_count <= 1,
                "face {f} (level {}) has {green_count} green edges",
                levels[f]
            );
            let green = green_edge(&levels, adj, f);
            let mut interior = [[None; GRID_WIDTH]; GRID_WIDTH];
            let mut vid = |bary: [u8; 3]| -> u32 {
                if let Some(k) = bary.iter().position(|&w| w == d) {
                    return corners[k];
                }
                if let Some(z) = bary.iter().position(|&w| w == 0) {
                    let (a, b) = ((z + 1) % 3, (z + 2) % 3);
                    let (lo, hi, step) = if corners[a] < corners[b] {
                        (corners[a], corners[b], bary[b])
                    } else {
                        (corners[b], corners[a], bary[a])
                    };
                    let next = (vertex_count + samples.len()) as u32;
                    let edge = edges.binary_search_by_key(&[lo, hi], |edge| edge.corners)
                        .expect("chart edge counted before emission");
                    return *edges[edge].ids[usize::from(step - 1)].get_or_insert_with(|| {
                        samples.push(Sample { vertices: [lo, hi, lo], numerator: [d - step, step, 0] });
                        next
                    });
                }
                let next = (vertex_count + samples.len()) as u32;
                *interior[usize::from(bary[1])][usize::from(bary[2])].get_or_insert_with(|| {
                    samples.push(Sample { vertices: corners, numerator: bary });
                    next
                })
            };
            let n = 1usize << levels[f];
            let stride = usize::from(d) >> levels[f];
            let bary = |b: usize, c: usize| [((n - b - c) * stride) as u8, (b * stride) as u8, (c * stride) as u8];
            for b in 0..n {
                for c in 0..n - b {
                    em.push(f as u32, [bary(b, c), bary(b + 1, c), bary(b, c + 1)], green, &mut vid);
                    if c + 1 < n - b {
                        em.push(f as u32, [bary(b + 1, c), bary(b + 1, c + 1), bary(b, c + 1)], green, &mut vid);
                    }
                }
            }
        }
        debug_assert_eq!(em.references.len(), triangles);
        debug_assert_eq!(samples.len(), sample_count);
        let mut coarse_indices = reserve(source.indices.len())?;
        coarse_indices.extend_from_slice(&source.indices);
        let max_level_delta = (0..faces.len())
            .flat_map(|f| adj[f].iter().flatten().map(move |&g| (f, g as usize)))
            .map(|(f, g)| levels[f].abs_diff(levels[g]))
            .max()
            .unwrap_or(0);
        Ok(Self {
            coarse_indices,
            coarse_vertices: vertex_count,
            denominator: d,
            indices: em.indices,
            samples,
            references: em.references,
            stats: SubdivisionStats { triangles, vertices, estimated_bytes },
            max_bytes,
            levels,
            max_level_delta,
        })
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

    /// Per-coarse-face subdivision level.
    pub fn face_levels(&self) -> &[u8] {
        &self.levels
    }

    /// Largest level difference across any physical (seam-welded) edge.
    pub fn physical_adjacency_max_level_delta(&self) -> u8 {
        self.max_level_delta
    }

    /// One exact dyadic source-triangle reference per refined vertex.
    pub fn vertex_references(&self) -> Vec<VertexSourceRef> {
        let mut refs: Vec<Option<VertexSourceRef>> = vec![None; self.stats.vertices];
        for (tri, reference) in self.indices.as_chunks::<3>().0.iter().zip(&self.references) {
            for (corner, &vertex) in tri.iter().enumerate() {
                refs[vertex as usize].get_or_insert(VertexSourceRef {
                    source_triangle: reference.source_triangle,
                    barycentric_num: reference.corners[corner],
                    denominator: self.denominator,
                });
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
        let extra = |mesh: &GeneratedMesh| {
            let quads = if self.denominator == 1 { mesh.quads.len() } else { 0 };
            add(bytes_of::<[u32; 4]>(quads)?, mesh.name.len())
        };
        let mut bytes = add(self.stats.estimated_bytes, extra(basis)?)?;
        if let Some(other) = released {
            bytes = add(bytes, extra(other)?)?;
        }
        check_budget("helper bytes", bytes, self.max_bytes)?;
        let first = self.refine(basis)?;
        let second = released.map(|mesh| self.refine(mesh)).transpose()?;
        Ok((first, second))
    }

    /// Linear refinement followed by constrained contact reconstruction.
    pub fn reconstruct_contact(
        &self,
        source: &GeneratedMesh,
        body: &GeneratedMesh,
        fitted: &[bool],
    ) -> Result<ContactSurface> {
        self.check_source(source)?;
        if fitted.len() != source.tri_count() {
            return Err(SubdivisionError::IncompatibleSource);
        }
        // Contact reconstruction solves one static baked shape; strip morph
        // deltas from a working clone rather than rejecting authored meshes.
        let static_clone;
        let static_source = if source.squish_morph_deltas.is_empty() {
            source
        } else {
            static_clone = GeneratedMesh {
                squish_morph_deltas: Vec::new(),
                ..source.clone()
            };
            &static_clone
        };
        let (mesh, _) = self.apply_pair(static_source, None)?;
        reconstruct_contact_from_refined(
            static_source,
            body,
            fitted,
            mesh,
            self.denominator,
            &self.samples,
            &self.references,
        )
    }

    fn check_source(&self, mesh: &GeneratedMesh) -> Result<()> {
        check_source_mesh(mesh, self.coarse_vertices, &self.coarse_indices)
    }

    fn refine(&self, mesh: &GeneratedMesh) -> Result<GeneratedMesh> {
        let mut vertices = Vec::new();
        vertices.try_reserve_exact(self.stats.vertices).map_err(|_| SubdivisionError::Allocation)?;
        vertices.extend_from_slice(&mesh.vertices);
        let has_morph = !mesh.squish_morph_deltas.is_empty();
        let mut morphs: Vec<[f32; 3]> = Vec::new();
        if has_morph {
            morphs.try_reserve_exact(self.stats.vertices).map_err(|_| SubdivisionError::Allocation)?;
            morphs.extend_from_slice(&mesh.squish_morph_deltas);
        }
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
            v.tangent = [0.0; 4];
            vertices.push(v);
            if has_morph {
                morphs.push(blend(sample.vertices.map(|i| mesh.squish_morph_deltas[i as usize]), w));
            }
        }
        if self.denominator != 1 {
            check_refined_faces(mesh, &vertices, &self.indices, &self.references)?;
        }
        Ok(GeneratedMesh {
            name: mesh.name.clone(),
            vertices,
            quads: if self.denominator == 1 { mesh.quads.clone() } else { Vec::new() },
            indices: self.indices.clone(),
            squish_morph_deltas: morphs,
        })
    }
}

impl Emitter {
    /// Emit one Red triangle, or two Green triangles when it has two corners
    /// on the face's Green edge (`green` = edge between corner k and k+1).
    fn push(
        &mut self,
        face: u32,
        tri: [[u8; 3]; 3],
        green: Option<usize>,
        vid: &mut impl FnMut([u8; 3]) -> u32,
    ) {
        let mut emit = |t: [[u8; 3]; 3]| {
            self.indices.extend(t.map(&mut *vid));
            self.references.push(ReferenceTriangle { source_triangle: face, corners: t });
        };
        if let Some(k) = green {
            let opposite = (k + 2) % 3;
            let outside = tri.map(|corner| corner[opposite] != 0);
            if let [true, false, false] | [false, true, false] | [false, false, true] = outside {
                let third = outside.iter().position(|&corner| corner).unwrap_or(0);
                // Rotate so the two edge corners come first, keeping winding.
                let (a, b, c) = (tri[(third + 1) % 3], tri[(third + 2) % 3], tri[third]);
                let m: [u8; 3] = std::array::from_fn(|i| (a[i] + b[i]) / 2);
                emit([a, m, c]);
                emit([m, b, c]);
                return;
            }
        }
        emit(tri);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adaptive_subdivision::error_field::tests::{config, inputs, unit_triangle};
    use reachin_core::StockingSilhouette;

    #[test]
    fn adaptive_build_preflights_bytes_and_exact_vertex_count() {
        let source = unit_triangle();
        let silhouette = StockingSilhouette::default();
        let inputs = inputs(&silhouette);
        let limits = SubdivisionLimits { max_bytes: 0, ..SubdivisionLimits::default() };
        let error = AdaptiveSubdivisionPlan::build(&source, &config(), &inputs, limits).unwrap_err();
        assert!(error.contains("helper bytes, limit is 0"), "{error}");

        let limits = SubdivisionLimits { max_vertices: 5, ..SubdivisionLimits::default() };
        let error = AdaptiveSubdivisionPlan::build(&source, &config(), &inputs, limits).unwrap_err();
        assert!(error.contains("6 vertices, limit is 5"), "{error}");
        let limits = SubdivisionLimits { max_vertices: 6, ..limits };
        let (plan, _, _) = AdaptiveSubdivisionPlan::build(&source, &config(), &inputs, limits).unwrap();
        assert_eq!((plan.stats().vertices, plan.stats().triangles), (6, 4));
        let limits = SubdivisionLimits { max_bytes: plan.stats().estimated_bytes - 1, ..limits };
        let error = AdaptiveSubdivisionPlan::build(&source, &config(), &inputs, limits).unwrap_err();
        assert!(error.contains("helper bytes"), "{error}");
    }

    #[test]
    fn adaptive_emission_prepass_deduplicates_shared_chart_edge() {
        let mut source = unit_triangle();
        source.vertices.push(GarmentVertex {
            position: [0.0, -1.0, 0.0],
            uv: [0.0, -1.0],
            ..source.vertices[2]
        });
        source.indices.extend([1, 0, 3]);
        let adj = [[vec![1], vec![], vec![]], [vec![0], vec![], vec![]]];
        let limits = SubdivisionLimits { max_vertices: 7, ..SubdivisionLimits::default() };
        let plan = AdaptiveSubdivisionPlan::emit(&source, vec![1, 0], &adj, 0, limits).unwrap();
        assert_eq!((plan.stats().vertices, plan.stats().triangles), (7, 6));
        let sample = plan.samples.iter().position(|s| s.vertices == [0, 1, 0]).unwrap();
        let midpoint = (source.vertex_count() + sample) as u32;
        assert!(plan.indices[..12].contains(&midpoint));
        assert!(plan.indices[12..].contains(&midpoint));
    }
}
