//! Issue #113 adaptive render refinement: error field, 2:1 Red-Green conforming
//! planner, and fixed-budget comparison benchmark.
//!
//! The planner never welds UV vertices. Adjacency used for grading is built in
//! the *physical* domain (positions welded at [`crate::style_topology::STYLE_WELD_TOLERANCE`]) so that
//! UV-seam copies are neighbours and receive equal edge subdivision, while the
//! emitted vertices stay in the original chart index domain. Output is a
//! linear dyadic refinement; contact reconstruction is a separate opt-in step.
//! Units: metres. Output meshes need the usual tangent-domain rebuild.

use std::collections::{BTreeMap, btree_map::Entry};

use crate::{GeneratedMesh, style_topology::physical_vertex_remap};

mod benchmark;
mod common_source;
mod error_field;
mod plan;
mod seam_witness;

pub use benchmark::{
    CrossFrameTopologyCheck, FixedBudgetComparisonReport, RegionMetrics, VariantMetrics,
    compare_fixed_budget,
};
pub use common_source::CommonSourceMetrics;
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
        let weld = physical_vertex_remap(mesh)?;
        let faces = mesh.indices.as_chunks::<3>().0;
        if u32::try_from(faces.len()).is_err() {
            return Err("adaptive source face count exceeds u32".into());
        }
        // Keep one first incidence per physical edge: a third face is not a
        // valid grading neighborhood, and must not allocate a neighbor clique.
        let mut edges: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new();
        let mut neighbors: Vec<[Vec<u32>; 3]> = vec![Default::default(); faces.len()];
        for (f, tri) in faces.iter().enumerate() {
            let [Some(a), Some(b), Some(c)] = tri.map(|i| weld.get(i as usize).copied().flatten())
            else {
                return Err(format!("source triangle {f} has an unmapped vertex"));
            };
            if a == b || b == c || c == a {
                return Err(format!("source triangle {f} collapses under the physical weld"));
            }
            for (k, (a, b)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
                let edge = (a.min(b), a.max(b));
                match edges.entry(edge) {
                    Entry::Vacant(entry) => {
                        entry.insert((f, k));
                    }
                    Entry::Occupied(entry) => {
                        let (previous, corner) = *entry.get();
                        if !neighbors[previous][corner].is_empty() {
                            return Err(format!(
                                "source triangle {f} shares a nonmanifold physical edge"
                            ));
                        }
                        neighbors[previous][corner].push(f as u32);
                        neighbors[f][k].push(previous as u32);
                    }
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
