//! Optional source-index provenance for the existing conformal toe-cap ridge.
//! Not an anatomical seam, manufacturing path, or geometry modification.

use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Default)]
pub(crate) struct CapMap {
    #[cfg(test)]
    pub(crate) clip_origins: Vec<ClipOrigin>,
    // (constructor id, side index) per retained cap vertex. Cut loop excluded.
    pub(crate) levels: [BTreeMap<u32, (u32, usize)>; 3],
}
impl CapMap {
    pub(crate) fn capture(&mut self, trace: &BuildTrace, maps: [&[Option<LodDestination>]; 2]) {
        #[cfg(test)]
        self.clip_origins.clone_from(&trace.clip_origins);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstructorSide {
    PositiveX,
    NegativeX,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosureStatus {
    /// Procedural apex path has no conformal transverse ridge.
    UnsupportedProceduralApex,
    /// Existing conformal cap invocation skipped due to effective cut coverage.
    SkippedCoverage,
    /// Cap construction did not return a ridge on either side.
    NoCapturedRidge,
    /// At least one constructor ridge captured; individual LODs may be incomplete.
    ObservedRidge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToeClosureDiagnostic {
    pub status: ClosureStatus,
    pub ridges: Vec<ToeClosureRidge>,
    /// Attempted constructor sides with no seamed cap provenance.
    pub missing_constructor_sides: Vec<ConstructorSide>,
}

impl Default for ToeClosureDiagnostic {
    fn default() -> Self {
        Self {
            status: ClosureStatus::UnsupportedProceduralApex,
            ridges: Vec::new(),
            missing_constructor_sides: Vec::new(),
        }
    }
}

/// One actual ordered chain emitted by the legacy toe-box constructor, from
/// its medial corner to lateral corner in global X, including both endpoints.
/// IDs are only meaningful in this invocation's pre-cut wrapped mesh domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToeClosureRidge {
    pub side: ConstructorSide,
    pub source_vertices: Vec<u32>,
    pub source_chain_edges_present: bool,
    /// Reports in raw, generated LOD0/1/2 vertex domains before tangent splitting.
    pub lods: [RidgeLod; 3],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RidgePoint {
    /// Pre-cut wrapped source ID, not a persistent global mesh ID.
    pub source_vertex: u32,
    /// Surviving destination vertices with that exact source identity;
    /// UV wrap copies are not merged by position.
    pub exact_vertices: Vec<u32>,
    /// If an LOD collapse dropped a copy, its surviving root destination.
    /// This is ancestry, not a valid replacement for a seam point.
    pub collapsed_to: Vec<u32>,
    pub missing_copy_count: usize,
    /// Number of direct original copies made by the clipping pass. Zero
    /// means the source was clipped out or unused, not a successful mapping.
    pub lod0_copy_count: usize,
    pub lod0_uv_wrapped_copy_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RidgeLod {
    pub points: Vec<RidgePoint>,
    /// Each consecutive original pair has at least one exact destination edge.
    /// UV chart copies can make this true without a single index-domain path.
    pub exact_edge_pairs: usize,
    /// True only if one connected ordered path of exact copies exists.
    pub continuous_exact_index_chain: bool,
}

/// Internal, invocation-bound evidence for closed-cap faces. Not a material or
/// anatomical identity and never inferred from the final vertex positions.
#[derive(Debug, Clone)]
pub(crate) struct CapSourceWitness {
    pub(crate) sides: Vec<Option<ConstructorSide>>,
    pub(crate) source_snapshot: [u8; 32],
}
impl CapSourceWitness {
    pub(crate) fn snapshot(source: &crate::GeneratedMesh) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(source.vertex_count().to_le_bytes());
        h.update(bytemuck::cast_slice::<_, u8>(&source.vertices));
        h.update(source.indices.len().to_le_bytes());
        h.update(bytemuck::cast_slice::<_, u8>(&source.indices));
        h.finalize().into()
    }
}

#[derive(Debug)]
pub(crate) struct SourceRidge {
    pub last_ring: Vec<u32>,
    pub cap_vertices: std::ops::Range<u32>,
    pub side: ConstructorSide,
    pub vertices: Vec<u32>,
    pub source_chain_edges_present: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ClipOrigin {
    Original { source_vertex: u32, wraps_u: bool },
    BoundaryIntersection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LodDestination {
    pub vertex: u32,
    pub exact: bool,
}

#[derive(Default)]
pub(crate) struct BuildTrace {
    pub attempted_wrap: bool,
    pub ridges: Vec<SourceRidge>,
    pub clip_origins: Vec<ClipOrigin>,
}

impl BuildTrace {
    // Preserve the closure and four adjacent forefoot rings for close-up
    // highlight continuity. Include every seam copy, never weld by distance.
    pub(crate) fn toe_pins(&self, mesh: &crate::GeneratedMesh) -> Vec<bool> {
        let mut core = vec![false; mesh.vertices.len()];
        for (pin, origin) in core.iter_mut().zip(&self.clip_origins) {
            if let ClipOrigin::Original { source_vertex, .. } = origin {
                *pin = self.ridges.iter().any(|r| {
                    r.vertices.contains(source_vertex) || r.last_ring.contains(source_vertex)
                });
            }
        }
        if !core.iter().any(|&pin| pin) {
            return core;
        }
        for _ in 0..4 {
            let previous = core.clone();
            for tri in mesh.indices.as_chunks::<3>().0 {
                if tri.iter().any(|&i| previous[i as usize]) {
                    for &i in tri {
                        core[i as usize] = true;
                    }
                }
            }
        }
        core
    }
}

fn undirected(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

fn edges(indices: &[u32]) -> HashSet<(u32, u32)> {
    indices
        .as_chunks::<3>().0.iter()
        .flat_map(|t| {
            [
                undirected(t[0], t[1]),
                undirected(t[1], t[2]),
                undirected(t[2], t[0]),
            ]
        })
        .filter(|(a, b)| a != b)
        .collect()
}

pub(crate) fn source_chain_present(chain: &[u32], indices: &[u32]) -> bool {
    let unique: BTreeSet<_> = chain.iter().copied().collect();
    if chain.len() < 3 || unique.len() != chain.len() {
        return false;
    }
    let e = edges(indices);
    chain
        .windows(2)
        .all(|p| e.contains(&undirected(p[0], p[1])))
}

fn exact_connectivity(points: &[RidgePoint], indices: &[u32]) -> (usize, bool) {
    if points.len() < 2 {
        return (0, false);
    }
    let e = edges(indices);
    let mut reachable = points[0].exact_vertices.clone();
    let mut pairs = 0usize;
    for window in points.windows(2) {
        let a = &window[0].exact_vertices;
        let b = &window[1].exact_vertices;
        if a.iter()
            .any(|&x| b.iter().any(|&y| e.contains(&undirected(x, y))))
        {
            pairs += 1;
        }
        reachable = b
            .iter()
            .copied()
            .filter(|&y| reachable.iter().any(|&x| e.contains(&undirected(x, y))))
            .collect();
    }
    (pairs, !reachable.is_empty())
}

fn map_lod(
    copies: &[(u32, Vec<u32>, usize)],
    destinations: Option<&[Option<LodDestination>]>,
    indices: &[u32],
) -> RidgeLod {
    let points = copies
        .iter()
        .map(|(source, originals, wrapped)| {
            let mut exact_vertices = BTreeSet::new();
            let mut collapsed_to = BTreeSet::new();
            let mut missing_copy_count = 0;
            for &id in originals {
                let dest = destinations.map_or(
                    Some(LodDestination {
                        vertex: id,
                        exact: true,
                    }),
                    |d| d.get(id as usize).copied().flatten(),
                );
                match dest {
                    Some(d) if d.exact => {
                        exact_vertices.insert(d.vertex);
                    }
                    Some(d) => {
                        collapsed_to.insert(d.vertex);
                    }
                    None => missing_copy_count += 1,
                }
            }
            RidgePoint {
                source_vertex: *source,
                exact_vertices: exact_vertices.into_iter().collect(),
                collapsed_to: collapsed_to.into_iter().collect(),
                missing_copy_count,
                lod0_copy_count: originals.len(),
                lod0_uv_wrapped_copy_count: *wrapped,
            }
        })
        .collect::<Vec<_>>();
    let (exact_edge_pairs, continuous_exact_index_chain) = exact_connectivity(&points, indices);
    RidgeLod {
        points,
        exact_edge_pairs,
        continuous_exact_index_chain,
    }
}

pub(crate) fn observe(
    trace: BuildTrace,
    lod_indices: [&[u32]; 3],
    lod_maps: [&[Option<LodDestination>]; 2],
) -> ToeClosureDiagnostic {
    let status = if !trace.attempted_wrap {
        ClosureStatus::SkippedCoverage
    } else if trace.ridges.is_empty() {
        ClosureStatus::NoCapturedRidge
    } else {
        ClosureStatus::ObservedRidge
    };
    let missing_constructor_sides = if trace.attempted_wrap {
        [ConstructorSide::PositiveX, ConstructorSide::NegativeX]
            .into_iter()
            .filter(|side| !trace.ridges.iter().any(|ridge| ridge.side == *side))
            .collect()
    } else {
        Vec::new()
    };
    let ridges = trace
        .ridges
        .into_iter()
        .map(|ridge| {
            let copies = ridge
                .vertices
                .iter()
                .map(|&id| {
                    let mut wrapped = 0;
                    let destinations = trace
                        .clip_origins
                        .iter()
                        .enumerate()
                        .filter_map(|(i, origin)| {
                            // Both UV copies retain exact source identity; intersections
                            // are not silently treated as one endpoint.
                            match origin {
                                ClipOrigin::Original {
                                    source_vertex,
                                    wraps_u,
                                } if *source_vertex == id => {
                                    wrapped += usize::from(*wraps_u);
                                    Some(i as u32)
                                }
                                _ => None,
                            }
                        })
                        .collect::<Vec<_>>();
                    (id, destinations, wrapped)
                })
                .collect::<Vec<_>>();
            let lods = [
                map_lod(&copies, None, lod_indices[0]),
                map_lod(&copies, Some(lod_maps[0]), lod_indices[1]),
                map_lod(&copies, Some(lod_maps[1]), lod_indices[2]),
            ];
            ToeClosureRidge {
                side: ridge.side,
                source_vertices: ridge.vertices,
                source_chain_edges_present: ridge.source_chain_edges_present,
                lods,
            }
        })
        .collect();
    ToeClosureDiagnostic {
        status,
        ridges,
        missing_constructor_sides,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerCopyError {
    InvalidDomain,
    ConflictingDestinationSource,
}

/// Map exact source IDs to destination copies when a caller has established
/// identical triangle-corner order (as in Mikk tangent-domain splitting).
/// Unlike matching positions, coincident distinct source IDs stay distinct;
/// a destination reused for different source IDs is rejected. No inference
/// for reordered faces, decimation or barycentric subdivision. Unreferenced
/// destinations are not assigned a source. Caller must verify corner-order
/// provenance, which indices alone cannot establish.
pub fn copies_from_preserved_corner_order(
    source_indices: &[u32],
    destination_indices: &[u32],
    source_count: usize,
    destination_count: usize,
) -> Result<Vec<Vec<u32>>, CornerCopyError> {
    if source_indices.len() != destination_indices.len()
        || !source_indices.len().is_multiple_of(3)
        || source_count > 1_000_000
        || destination_count > 1_000_000
        || source_indices.iter().any(|&i| i as usize >= source_count)
        || destination_indices
            .iter()
            .any(|&i| i as usize >= destination_count)
    {
        return Err(CornerCopyError::InvalidDomain);
    }
    let mut origin = vec![None; destination_count];
    for (&s, &d) in source_indices.iter().zip(destination_indices) {
        let slot = &mut origin[d as usize];
        if slot.is_some_and(|v| v != s) {
            return Err(CornerCopyError::ConflictingDestinationSource);
        }
        *slot = Some(s);
    }
    let mut copies = vec![Vec::new(); source_count];
    for (d, s) in origin.into_iter().enumerate() {
        if let Some(s) = s {
            copies[s as usize].push(d as u32);
        }
    }
    Ok(copies)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn true_original_copies_and_missing_intersection_ancestry() {
        let trace = BuildTrace {
            attempted_wrap: true,
            ridges: vec![SourceRidge {
                last_ring: vec![],
                side: ConstructorSide::PositiveX,
                vertices: vec![10, 11, 12, 13],
                cap_vertices: 10..14,
                source_chain_edges_present: true,
            }],
            clip_origins: vec![
                ClipOrigin::Original {
                    source_vertex: 10,
                    wraps_u: false,
                },
                ClipOrigin::Original {
                    source_vertex: 11,
                    wraps_u: false,
                },
                ClipOrigin::Original {
                    source_vertex: 11,
                    wraps_u: true,
                },
                ClipOrigin::Original {
                    source_vertex: 12,
                    wraps_u: false,
                },
                ClipOrigin::BoundaryIntersection,
                ClipOrigin::Original {
                    source_vertex: 99,
                    wraps_u: false,
                },
            ],
        };
        let indices = [0, 1, 4, 2, 3, 5];
        let lodmap = [
            Some(LodDestination {
                vertex: 0,
                exact: true,
            }),
            Some(LodDestination {
                vertex: 1,
                exact: true,
            }),
            Some(LodDestination {
                vertex: 1,
                exact: false,
            }),
            None,
            Some(LodDestination {
                vertex: 2,
                exact: true,
            }),
            Some(LodDestination {
                vertex: 3,
                exact: true,
            }),
        ];
        let reduced = [0, 1, 2];
        let r = observe(trace, [&indices, &reduced, &reduced], [&lodmap, &lodmap]);
        assert_eq!(r.status, ClosureStatus::ObservedRidge);
        assert_eq!(r.missing_constructor_sides, [ConstructorSide::NegativeX]);
        let ridge = &r.ridges[0];
        assert_eq!(ridge.lods[0].points[1].exact_vertices, [1, 2]);
        assert_eq!(ridge.lods[0].points[1].lod0_uv_wrapped_copy_count, 1);
        assert!(ridge.lods[0].points[3].exact_vertices.is_empty()); // clipped/unused
        assert_eq!(ridge.lods[0].exact_edge_pairs, 2);
        assert!(!ridge.lods[0].continuous_exact_index_chain); // copies not connected
        assert_eq!(ridge.lods[1].points[1].collapsed_to, [1]);
        assert_eq!(ridge.lods[1].points[2].missing_copy_count, 1);
        assert!(!ridge.lods[1].continuous_exact_index_chain);
    }

    #[test]
    fn corner_copies_reject_conflicting_or_reordered_domain_claim() {
        let a = [0, 1, 2, 0, 2, 3];
        let b = [0, 1, 2, 4, 2, 3];
        assert_eq!(
            copies_from_preserved_corner_order(&a, &b, 4, 6).unwrap(),
            [vec![0, 4], vec![1], vec![2], vec![3]]
        );
        assert_eq!(
            copies_from_preserved_corner_order(&a, &[0, 1, 2, 1, 2, 3], 4, 4),
            Err(CornerCopyError::ConflictingDestinationSource)
        );
        assert_eq!(
            copies_from_preserved_corner_order(&a, &b[..3], 4, 6),
            Err(CornerCopyError::InvalidDomain)
        );
    }

    #[test]
    fn source_chain_requires_unique_ids_and_real_edges() {
        assert!(source_chain_present(&[0, 1, 2], &[0, 1, 3, 1, 2, 3]));
        assert!(!source_chain_present(&[0, 1, 0], &[0, 1, 3, 1, 2, 3]));
        assert!(!source_chain_present(&[0, 1, 2], &[0, 1, 3, 0, 2, 3]));
    }
}
