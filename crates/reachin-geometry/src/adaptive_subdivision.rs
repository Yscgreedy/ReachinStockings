//! Issue #113 adaptive render refinement: error field, 2:1 Red-Green conforming
//! planner, and fixed-budget comparison benchmark.
//!
//! The planner never welds UV vertices. Adjacency used for grading is built in
//! the *physical* domain (positions welded at [`STYLE_WELD_TOLERANCE`]) so that
//! UV-seam copies are neighbours and receive equal edge subdivision, while the
//! emitted vertices stay in the original chart index domain. Output is a
//! linear dyadic refinement; contact reconstruction is a separate opt-in step.
//! Units: metres. Output meshes need the usual tangent-domain rebuild.

use std::collections::{BTreeMap, HashMap};

use crate::{GeneratedMesh, style_topology::STYLE_WELD_TOLERANCE};

mod benchmark;
mod error_field;
mod plan;

pub use benchmark::{
    CrossFrameTopologyCheck, FixedBudgetComparisonReport, RegionMetrics, VariantMetrics,
    compare_fixed_budget,
};
pub use error_field::{
    AdaptiveErrorMap, AdaptiveSignalInputs, FaceErrorSample, partition_name,
};
pub use plan::AdaptiveSubdivisionPlan;

/// Edge-adjacent faces in the welded physical domain.
///
/// `neighbors[f][k]` lists faces other than `f` sharing the physical edge
/// between corner `k` and corner `(k + 1) % 3`. A UV seam copy counts as a
/// neighbour; an empty list marks a true open boundary edge.
pub(crate) struct PhysicalAdjacency {
    pub neighbors: Vec<[Vec<u32>; 3]>,
}

impl PhysicalAdjacency {
    pub(crate) fn build(mesh: &GeneratedMesh) -> Result<Self, String> {
        if mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3) {
            return Err("adaptive subdivision requires a non-empty triangle index buffer".into());
        }
        let tolerance = f64::from(STYLE_WELD_TOLERANCE);
        let mut keys: HashMap<[i64; 3], u32> = HashMap::new();
        let mut weld = Vec::with_capacity(mesh.vertices.len());
        for (i, v) in mesh.vertices.iter().enumerate() {
            if v.position.iter().any(|x| !x.is_finite()) {
                return Err(format!("source vertex {i} has a non-finite position"));
            }
            let key = v.position.map(|x| (f64::from(x) / tolerance).round() as i64);
            let next = keys.len() as u32;
            weld.push(*keys.entry(key).or_insert(next));
        }
        let faces = mesh.indices.as_chunks::<3>().0;
        let mut edges: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
        for (f, tri) in faces.iter().enumerate() {
            let ids = tri.map(|i| weld.get(i as usize).copied());
            if ids.iter().any(Option::is_none) {
                return Err(format!("source triangle {f} references a missing vertex"));
            }
            for k in 0..3 {
                let (a, b) = (ids[k].unwrap_or(0), ids[(k + 1) % 3].unwrap_or(0));
                if a != b {
                    edges.entry((a.min(b), a.max(b))).or_default().push(f as u32);
                }
            }
        }
        let mut neighbors: Vec<[Vec<u32>; 3]> = vec![Default::default(); faces.len()];
        for (f, tri) in faces.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (weld[tri[k] as usize], weld[tri[(k + 1) % 3] as usize]);
                if a != b
                    && let Some(list) = edges.get(&(a.min(b), a.max(b)))
                {
                    neighbors[f][k] = list.iter().copied().filter(|&g| g as usize != f).collect();
                }
            }
        }
        Ok(Self { neighbors })
    }

    pub(crate) fn all(&self, face: usize) -> impl Iterator<Item = u32> + '_ {
        self.neighbors[face].iter().flatten().copied()
    }
}

/// Nearest-rank percentile of finite values (`q` in `0..=1`); `0.0` if empty.
pub(crate) fn percentile(values: &[f32], q: f32) -> f32 {
    let mut sorted: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return 0.0;
    }
    sorted.sort_by(f32::total_cmp);
    let rank = (q.clamp(0.0, 1.0) * (sorted.len() - 1) as f32).ceil() as usize;
    sorted[rank.min(sorted.len() - 1)]
}
