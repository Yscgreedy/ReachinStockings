use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{DVec3, Vec3};
use reachin_core::{CutType, StockingSilhouette};

use crate::{
    GeneratedMesh,
    render_subdivision::{LinearSubdivisionPlan, ReferenceTriangle},
};

/// Weld UV seam copies for the diagnostic only; never modify exported geometry.
/// Coordinates are in the mesh's position units.
pub const STYLE_WELD_TOLERANCE: f32 = 1e-6;
const BOUND_TOLERANCE: f32 = 1e-5;

#[derive(Debug, Clone, Default)]
pub struct PieceTopology {
    pub triangles: usize,
    pub upper_loops: usize,
    pub lower_loops: usize,
    pub other_loops: usize,
    pub malformed_boundaries: usize,
}

#[derive(Debug, Clone)]
pub struct StyleTopology {
    pub expected_pieces: usize,
    pub expected_lower_loops_per_piece: usize,
    pub pieces: Vec<PieceTopology>,
    pub invalid_faces: usize,
    pub collapsed_faces: usize,
    pub duplicate_faces: usize,
    pub ambiguous_weld_vertices: usize,
    pub nonmanifold_edges: usize,
}

impl StyleTopology {
    pub fn matches_style(&self) -> bool {
        self.pieces.len() == self.expected_pieces
            && self.invalid_faces == 0
            && self.collapsed_faces == 0
            && self.duplicate_faces == 0
            && self.ambiguous_weld_vertices == 0
            && self.nonmanifold_edges == 0
            && self.pieces.iter().all(|piece| {
                piece.upper_loops == 1
                    && piece.lower_loops == self.expected_lower_loops_per_piece
                    && piece.other_loops == 0
                    && piece.malformed_boundaries == 0
            })
    }
}

#[derive(Clone, Copy)]
struct WeldPoint {
    position: Vec3,
    min_s: f32,
    max_s: f32,
}

type Cell = (i64, i64, i64);

#[derive(Default)]
struct Weld {
    points: Vec<WeldPoint>,
    cells: HashMap<Cell, Vec<usize>>,
    ambiguous_vertices: usize,
}

impl Weld {
    fn vertex(&mut self, position: Vec3, s: f32) -> usize {
        fn coord(x: f32) -> i64 {
            (f64::from(x) / f64::from(STYLE_WELD_TOLERANCE)).floor() as i64
        }

        let (x, y, z) = (coord(position.x), coord(position.y), coord(position.z));
        let eps2 = STYLE_WELD_TOLERANCE.powi(2);
        // Neighbor cells, not rounded-coordinate equality: seam copies can straddle a cell.
        let mut found: Option<usize> = None;
        let mut matches = 0;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let (Some(ix), Some(iy), Some(iz)) =
                        (x.checked_add(dx), y.checked_add(dy), z.checked_add(dz))
                    else {
                        continue;
                    };
                    if let Some(candidates) = self.cells.get(&(ix, iy, iz)) {
                        for &i in candidates {
                            if self.points[i].position.distance_squared(position) <= eps2 {
                                matches += 1;
                                found = Some(found.map_or(i, |old| old.min(i)));
                            }
                        }
                    }
                }
            }
        }
        if matches > 1 {
            // Representative-based welding is not a unique classification here.
            // Keep the counts for inspection, but never certify them in strict mode.
            self.ambiguous_vertices += 1;
        }
        if let Some(i) = found {
            self.points[i].min_s = self.points[i].min_s.min(s);
            self.points[i].max_s = self.points[i].max_s.max(s);
            i
        } else {
            let i = self.points.len();
            self.points.push(WeldPoint {
                position,
                min_s: s,
                max_s: s,
            });
            self.cells.entry((x, y, z)).or_default().push(i);
            i
        }
    }
}

#[derive(Default)]
struct FaceSets(Vec<usize>);

impl FaceSets {
    fn insert(&mut self) -> usize {
        let i = self.0.len();
        self.0.push(i);
        i
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

#[derive(Clone, Copy)]
struct Edge {
    first_face: usize,
    incidence: usize,
}

#[derive(Default)]
struct Piece {
    topology: PieceTopology,
    boundary: HashMap<usize, Vec<usize>>,
}

impl Piece {
    fn classify_boundaries(&mut self, points: &[WeldPoint], bounds: [f32; 2]) {
        let mut visited = HashSet::new();
        let mut stack = Vec::new();
        for &start in self.boundary.keys() {
            if !visited.insert(start) {
                continue;
            }
            stack.push(start);
            let mut closed = true;
            let mut lower = true;
            let mut upper = true;
            while let Some(v) = stack.pop() {
                let point = points[v];
                let neighbors = &self.boundary[&v];
                closed &= neighbors.len() == 2;
                lower &= (point.min_s - bounds[0]).abs() <= BOUND_TOLERANCE
                    && (point.max_s - bounds[0]).abs() <= BOUND_TOLERANCE;
                upper &= (point.min_s - bounds[1]).abs() <= BOUND_TOLERANCE
                    && (point.max_s - bounds[1]).abs() <= BOUND_TOLERANCE;
                for &next in neighbors {
                    if visited.insert(next) {
                        stack.push(next);
                    }
                }
            }
            if !closed {
                self.topology.malformed_boundaries += 1;
            } else if upper && !lower {
                self.topology.upper_loops += 1;
            } else if lower && !upper {
                self.topology.lower_loops += 1;
            } else {
                self.topology.other_loops += 1;
            }
        }
    }
}

/// Diagnose edge-connected surface pieces and cut-boundary loops without repairing them.
/// This checks the requested opening topology, not anatomical fit or collision clearance.
pub fn inspect_style_topology(
    mesh: &GeneratedMesh,
    silhouette: &StockingSilhouette,
) -> StyleTopology {
    let (welded, remap) = source_weld(mesh);
    inspect_welded_style_topology(mesh, silhouette, &welded, &remap)
}

/// A selected independent garment has one piece, not a bilateral pair. The
/// same welded boundary/face checks apply; a shared-waist cut is never admitted
/// by the single-leg producer.
pub fn inspect_single_leg_style_topology(mesh: &GeneratedMesh, silhouette: &StockingSilhouette) -> StyleTopology {
    let mut report = inspect_style_topology(mesh, silhouette);
    report.expected_pieces = 1;
    report
}

fn source_weld(mesh: &GeneratedMesh) -> (Weld, Vec<Option<usize>>) {
    let mut welded = Weld::default();
    let mut remap = vec![None; mesh.vertices.len()];
    // Preserve the legacy first-corner order and representative choice.
    for &index in mesh.indices.as_chunks::<3>().0.iter().flatten() {
        let i = index as usize;
        let Some(v) = mesh.vertices.get(i) else {
            continue;
        };
        let position = Vec3::from_array(v.position);
        if position.is_finite() && v.s_param.is_finite() {
            remap[i].get_or_insert_with(|| welded.vertex(position, v.s_param));
        }
    }
    (welded, remap)
}

/// Physical identities for adaptive grading/diagnostics, not exported vertex IDs.
pub(crate) fn physical_vertex_remap(mesh: &GeneratedMesh) -> Result<Vec<Option<usize>>, String> {
    let (weld, remap) = source_weld(mesh);
    if weld.ambiguous_vertices != 0 {
        return Err("source has ambiguous physical weld vertices".into());
    }
    if mesh
        .indices
        .iter()
        .any(|&index| remap.get(index as usize).copied().flatten().is_none())
    {
        return Err("source has an unmapped physical vertex".into());
    }
    Ok(remap)
}

type DyadicWeldKey = [(usize, u8); 3];

/// Inspect a refined mesh using its original seam-weld identities and exact
/// dyadic barycentric reference. Independently re-welding every refined point
/// would collapse genuine submicrometre sampling edges and can make previous
/// unambiguous seams ambiguous. Keep the coarse legacy weld tolerance and
/// verify the physical witness of each inherited seam, then inspect actual
/// fine edge incidence and opening loops; this is not a collision test.
pub fn inspect_subdivision_style_topology(
    source: &GeneratedMesh,
    refined: &GeneratedMesh,
    plan: &LinearSubdivisionPlan,
    silhouette: &StockingSilhouette,
) -> Result<StyleTopology, String> {
    let (source_welded, source_remap) = source_weld(source);
    let (coarse, coarse_face_pieces) =
        inspect_welded_style_topology_with_pieces(source, silhouette, &source_welded, &source_remap);
    if !coarse.matches_style() {
        return Err("source seam topology cannot be certified for render subdivision".into());
    }
    let denom = plan.denominator();
    if denom <= 1
        || !refined.indices.len().is_multiple_of(3)
        || plan.reference_triangles().len() != refined.tri_count()
        || source.tri_count().checked_mul(usize::from(denom).pow(2)) != Some(refined.tri_count())
        || plan.stats().vertices != refined.vertices.len()
    {
        return Err("refined mesh does not match the dyadic reference dimensions".into());
    }
    inspect_refinement_style_topology_inner(
        source,
        refined,
        plan.reference_triangles(),
        denom,
        silhouette,
        &coarse,
        &coarse_face_pieces,
        &source_welded,
        &source_remap,
    )
}

/// Inspect a non-uniform (adaptive) dyadic refinement using the same coarse
/// seam-weld identities and exact dyadic barycentric witness checks as
/// [`inspect_subdivision_style_topology`], but computing expected per-piece
/// triangle counts from `references` instead of assuming uniform `denom^2`
/// multiplication on every coarse triangle.
pub fn inspect_refinement_style_topology(
    source: &GeneratedMesh,
    refined: &GeneratedMesh,
    references: &[ReferenceTriangle],
    denominator: u8,
    silhouette: &StockingSilhouette,
) -> Result<StyleTopology, String> {
    let (source_welded, source_remap) = source_weld(source);
    let (coarse, coarse_face_pieces) =
        inspect_welded_style_topology_with_pieces(source, silhouette, &source_welded, &source_remap);
    if !coarse.matches_style() {
        return Err("source seam topology cannot be certified for render subdivision".into());
    }
    if denominator <= 1
        || !refined.indices.len().is_multiple_of(3)
        || references.len() != refined.tri_count()
    {
        return Err("refined mesh does not match the dyadic reference dimensions".into());
    }
    inspect_refinement_style_topology_inner(
        source,
        refined,
        references,
        denominator,
        silhouette,
        &coarse,
        &coarse_face_pieces,
        &source_welded,
        &source_remap,
    )
}

#[allow(clippy::too_many_arguments)]
fn inspect_refinement_style_topology_inner(
    source: &GeneratedMesh,
    refined: &GeneratedMesh,
    references: &[ReferenceTriangle],
    denom: u8,
    silhouette: &StockingSilhouette,
    coarse: &StyleTopology,
    coarse_face_pieces: &[Option<usize>],
    source_welded: &Weld,
    source_remap: &[Option<usize>],
) -> Result<StyleTopology, String> {
    let mut fine_welded = Weld::default();
    let mut fine_remap = vec![None; refined.vertices.len()];
    let mut identities = HashMap::<DyadicWeldKey, usize>::new();
    let mut expected_piece_sizes = vec![0usize; coarse.pieces.len()];
    let source_faces = source.indices.as_chunks::<3>().0;
    for (face, reference) in refined.indices.as_chunks::<3>().0.iter().zip(references) {
        let source_tri = reference.source_triangle as usize;
        let source_face = source_faces
            .get(source_tri)
            .ok_or("invalid subdivision source face")?;
        let piece_id = coarse_face_pieces
            .get(source_tri)
            .copied()
            .flatten()
            .ok_or("unmapped subdivision source face piece")?;
        expected_piece_sizes[piece_id] += 1;
        let source_ids = source_face.map(|i| source_remap[i as usize]);
        let [Some(a), Some(b), Some(c)] = source_ids else {
            return Err("unmapped subdivision source corner".into());
        };
        let ids = [a, b, c];
        for (&vertex, bary) in face.iter().zip(reference.corners) {
            if bary.iter().map(|&w| u16::from(w)).sum::<u16>() != u16::from(denom) {
                return Err("invalid subdivision reference weights".into());
            }
            let mut key = [(usize::MAX, 0u8); 3];
            let mut expected = DVec3::ZERO;
            for (corner, &w) in bary.iter().enumerate() {
                let weight = f64::from(w) / f64::from(denom);
                expected += source_welded.points[ids[corner]].position.as_dvec3() * weight;
                if w != 0 {
                    key[corner] = (ids[corner], w);
                }
            }
            key.sort_unstable();
            let i = vertex as usize;
            let v = refined.vertices.get(i).ok_or("invalid refined vertex ID")?;
            let position = Vec3::from_array(v.position);
            // A convex blend of source seam representatives stays within the
            // old weld tolerance, apart from the f32 component rounding of
            // the refined point. This conservative rounding bound is not a
            // new proximity weld and cannot merge different dyadic identities.
            let rounding = expected.abs().max_element() * f64::from(f32::EPSILON) * 2.0;
            if !position.is_finite() || !v.s_param.is_finite()
                || position.as_dvec3().distance(expected) > f64::from(STYLE_WELD_TOLERANCE) + rounding
            {
                return Err(format!("refined vertex {i} does not match its inherited seam witness"));
            }
            let id = *identities.entry(key).or_insert_with(|| {
                let id = fine_welded.points.len();
                fine_welded.points.push(WeldPoint {
                    position,
                    min_s: v.s_param,
                    max_s: v.s_param,
                });
                id
            });
            if fine_remap[i].is_some_and(|previous| previous != id) {
                return Err(format!("refined vertex {i} has inconsistent source identities"));
            }
            fine_remap[i] = Some(id);
            let point = &mut fine_welded.points[id];
            point.min_s = point.min_s.min(v.s_param);
            point.max_s = point.max_s.max(v.s_param);
        }
        let [a,b,c] = face.map(|id| DVec3::from_array(refined.vertices[id as usize].position.map(f64::from)));
        if (b-a).cross(c-a).length_squared() == 0.0 {
            return Err("refined source topology contains an actual collapsed face".into());
        }
    }
    let fine = inspect_welded_style_topology(refined, silhouette, &fine_welded, &fine_remap);
    // Actual pieces are measured from the refined face graph. In particular
    // no faces, boundary loops or pieces may disappear through the inherited weld.
    let mut actual_piece_sizes: Vec<_> = fine.pieces.iter().map(|piece| piece.triangles).collect();
    expected_piece_sizes.sort_unstable();
    actual_piece_sizes.sort_unstable();
    if !fine.matches_style() || expected_piece_sizes != actual_piece_sizes {
        return Err(format!("refined source topology mismatch: {fine:?}"));
    }
    Ok(fine)
}

fn inspect_welded_style_topology(
    mesh: &GeneratedMesh,
    silhouette: &StockingSilhouette,
    welded: &Weld,
    remap: &[Option<usize>],
) -> StyleTopology {
    inspect_welded_style_topology_with_pieces(mesh, silhouette, welded, remap).0
}

fn inspect_welded_style_topology_with_pieces(
    mesh: &GeneratedMesh,
    silhouette: &StockingSilhouette,
    welded: &Weld,
    remap: &[Option<usize>],
) -> (StyleTopology, Vec<Option<usize>>) {
    let bounds = silhouette.coverage_bounds();
    let pantyhose = silhouette.cut_type == CutType::Pantyhose;
    let expected_pieces = if pantyhose { 1 } else { 2 };
    let expected_lower_loops_per_piece = if bounds[0] > 0.0 {
        if pantyhose { 2 } else { 1 }
    } else {
        0
    };
    let mut invalid_faces = usize::from(!mesh.indices.len().is_multiple_of(3));
    let mut collapsed_faces = 0;
    let mut duplicate_faces = 0;
    let mut faces = FaceSets::default();
    let mut seen_faces = HashSet::new();
    let mut edges: HashMap<(usize, usize), Edge> = HashMap::new();
    let mut face_set_ids: Vec<Option<usize>> = Vec::with_capacity(mesh.indices.len() / 3);

    for tri in mesh.indices.as_chunks::<3>().0 {
        let resolved = tri.map(|index| remap.get(index as usize).copied().flatten());
        let [Some(a), Some(b), Some(c)] = resolved else {
            invalid_faces += 1;
            face_set_ids.push(None);
            continue;
        };
        let [pa, pb, pc] = [a, b, c].map(|i| welded.points[i].position);
        let area = (pb - pa).cross(pc - pa);
        if !area.is_finite() {
            invalid_faces += 1;
            face_set_ids.push(None);
            continue;
        }
        if a == b || b == c || c == a || area.length_squared() == 0.0 {
            collapsed_faces += 1;
            face_set_ids.push(None);
            continue;
        }

        let mut key = [a, b, c];
        key.sort_unstable();
        if !seen_faces.insert(key) {
            duplicate_faces += 1;
        }
        let face = faces.insert();
        face_set_ids.push(Some(face));
        for (i, j) in [(a, b), (b, c), (c, a)] {
            let edge = edges.entry((i.min(j), i.max(j))).or_insert(Edge {
                first_face: face,
                incidence: 0,
            });
            faces.join(edge.first_face, face);
            edge.incidence += 1;
        }
    }

    let mut pieces: BTreeMap<usize, Piece> = BTreeMap::new();
    for i in 0..faces.0.len() {
        pieces.entry(faces.root(i)).or_default().topology.triangles += 1;
    }
    let root_to_piece: HashMap<usize, usize> = pieces
        .keys()
        .enumerate()
        .map(|(piece_idx, &root)| (root, piece_idx))
        .collect();
    let face_pieces = face_set_ids
        .into_iter()
        .map(|opt| opt.map(|f| root_to_piece[&faces.root(f)]))
        .collect();

    let mut nonmanifold_edges = 0;
    for ((a, b), edge) in edges {
        if edge.incidence > 2 {
            nonmanifold_edges += 1;
        } else if edge.incidence == 1 {
            let piece = pieces.get_mut(&faces.root(edge.first_face)).unwrap();
            piece.boundary.entry(a).or_default().push(b);
            piece.boundary.entry(b).or_default().push(a);
        }
    }

    let pieces = pieces
        .into_values()
        .map(|mut piece| {
            piece.classify_boundaries(&welded.points, bounds);
            piece.topology
        })
        .collect();
    (
        StyleTopology {
            expected_pieces,
            expected_lower_loops_per_piece,
            pieces,
            invalid_faces,
            collapsed_faces,
            duplicate_faces,
            ambiguous_weld_vertices: welded.ambiguous_vertices,
            nonmanifold_edges,
        },
        face_pieces,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GarmentVertex;
    use reachin_body::BodySource;
    use reachin_core::{PRESETS, Recipe, find_preset};

    fn twin_tubes(open_bottom: bool) -> (GeneratedMesh, StockingSilhouette) {
        let silhouette = StockingSilhouette {
            s_start: if open_bottom { 0.1 } else { 0.0 },
            s_end: 0.9,
            ..StockingSilhouette::default()
        };
        let [lo, hi] = silhouette.coverage_bounds();
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let point = |position: [f32; 3], s: f32, u: f32| GarmentVertex {
            position,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [u, s],
            s_param: s,
            stretch: 1.0,
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        for center in [-0.15, 0.15] {
            let base = vertices.len() as u32;
            for s in [lo, hi] {
                for i in 0..=8 {
                    let a = i as f32 / 8.0 * std::f32::consts::TAU;
                    vertices.push(point(
                        [center + 0.05 * a.cos(), s, 0.05 * a.sin()],
                        s,
                        i as f32 / 8.0,
                    ));
                }
            }
            for i in 0..8 {
                let a = base + i;
                let b = a + 1;
                indices.extend_from_slice(&[a, a + 9, b + 9, a, b + 9, b]);
            }
            if !open_bottom {
                let cap = vertices.len() as u32;
                vertices.push(point([center, lo, 0.0], lo, 0.5));
                for i in 0..8 {
                    indices.extend_from_slice(&[cap, base + i, base + i + 1]);
                }
            }
        }
        (
            GeneratedMesh {
                name: "Two independent tubes".into(),
                squish_morph_deltas: vec![[0.0; 3]; vertices.len()],
                vertices,
                indices,
                quads: Vec::new(),
            },
            silhouette,
        )
    }

    #[test]
    fn twin_tubes_weld_uv_seams_without_merging_pieces() {
        for open_bottom in [false, true] {
            let (mesh, silhouette) = twin_tubes(open_bottom);
            let diagnostic = inspect_style_topology(&mesh, &silhouette);
            assert!(diagnostic.matches_style(), "{diagnostic:?}");
            assert_eq!(diagnostic.pieces.len(), 2);
            assert_eq!(diagnostic.pieces[0].upper_loops, 1);
            assert_eq!(diagnostic.pieces[1].upper_loops, 1);
            assert_eq!(diagnostic.pieces[0].lower_loops, usize::from(open_bottom));
        }
    }

    #[test]
    fn inherited_subdivision_topology_preserves_submicrometre_edges_and_checks_witnesses() {
        use crate::render_subdivision::SubdivisionLimits;
        let (mut mesh, silhouette) = twin_tubes(true);
        // Move one tube's neighboring ring vertices close enough that the
        // legacy proximity weld is well-defined at LOD0, but not at 16x.
        for (a, b) in [(0,1), (9,10)] {
            let p = Vec3::from_array(mesh.vertices[a].position);
            let q = Vec3::from_array(mesh.vertices[b].position);
            mesh.vertices[b].position = (p + (q-p).normalize() * 2.5e-6).to_array();
        }
        assert!(inspect_style_topology(&mesh, &silhouette).matches_style());
        let plan = LinearSubdivisionPlan::new(&mesh.indices, mesh.vertices.len(), 2, SubdivisionLimits::default()).unwrap();
        let (mut refined, _) = plan.apply_pair(&mesh, None).unwrap();
        let raw = inspect_style_topology(&refined, &silhouette);
        assert!(!raw.matches_style());
        let inherited = inspect_subdivision_style_topology(&mesh, &refined, &plan, &silhouette).unwrap();
        assert!(inherited.matches_style());
        assert_eq!(inherited.pieces.iter().map(|p| p.triangles).sum::<usize>(), refined.tri_count());

        let first = refined.indices[0] as usize;
        refined.vertices[first].position[0] += 1e-4;
        assert!(inspect_subdivision_style_topology(&mesh, &refined, &plan, &silhouette).is_err());
    }

    #[test]
    fn ambiguous_weld_is_inconclusive_in_strict_mode() {
        let (mut mesh, silhouette) = twin_tubes(false);
        // Three very close points: the last matches both distinct welded representatives.
        let start = mesh.vertices.len() as u32;
        let mut base = mesh.vertices[0];
        for x in [0.0, 1.5, 0.75] {
            base.position = [x * STYLE_WELD_TOLERANCE, 0.4, 0.5];
            base.s_param = 0.4;
            mesh.vertices.push(base);
        }
        mesh.indices
            .extend_from_slice(&[start, start + 1, start + 2]);
        let status = inspect_style_topology(&mesh, &silhouette);
        assert_eq!(status.ambiguous_weld_vertices, 1);
        assert!(!status.matches_style());

        let (mesh, silhouette) = twin_tubes(false);
        let mut otherwise_valid = inspect_style_topology(&mesh, &silhouette);
        assert!(otherwise_valid.matches_style());
        otherwise_valid.ambiguous_weld_vertices = 1;
        assert!(!otherwise_valid.matches_style());
    }

    #[test]
    fn detects_duplicate_nonmanifold_and_invalid_faces() {
        let (mut mesh, silhouette) = twin_tubes(false);
        let repeated: [u32; 3] = mesh.indices[..3].try_into().unwrap();
        mesh.indices.extend_from_slice(&repeated);
        mesh.indices.extend_from_slice(&[0, 0, 1]);
        mesh.indices.extend_from_slice(&[u32::MAX, 0, 1]);
        let diagnostic = inspect_style_topology(&mesh, &silhouette);
        assert!(!diagnostic.matches_style());
        assert_eq!(diagnostic.invalid_faces, 1);
        assert_eq!(diagnostic.collapsed_faces, 1);
        assert_eq!(diagnostic.duplicate_faces, 1);
        assert!(diagnostic.nonmanifold_edges > 0);
    }

    #[test]
    fn detects_unexpected_interior_boundary() {
        let (mut mesh, silhouette) = twin_tubes(false);
        mesh.indices.drain(0..3);
        let diagnostic = inspect_style_topology(&mesh, &silhouette);
        assert!(!diagnostic.matches_style());
        assert!(
            diagnostic
                .pieces
                .iter()
                .any(|p| p.other_loops > 0 || p.malformed_boundaries > 0)
        );
    }

    fn cached_bundled_body(
        mannequin: reachin_core::BuiltinMannequin,
    ) -> &'static dyn reachin_body::BodyProfile {
        use std::sync::OnceLock;
        static DEFAULT: OnceLock<reachin_body::SharedBodyProfile> = OnceLock::new();
        static ATHLETIC: OnceLock<reachin_body::SharedBodyProfile> = OnceLock::new();
        static GENERIC: OnceLock<reachin_body::SharedBodyProfile> = OnceLock::new();
        let slot = match mannequin {
            reachin_core::BuiltinMannequin::Cc0FemaleStandard => &DEFAULT,
            reachin_core::BuiltinMannequin::Cc0FemaleAthletic => &ATHLETIC,
            reachin_core::BuiltinMannequin::Cc0FemaleGeneric => &GENERIC,
        };
        slot.get_or_init(|| BodySource::Bundled(mannequin).load().unwrap())
            .as_ref()
    }

    #[test]
    fn actual_bundled_body_discriminates_styles_and_waist_opening() {
        let body = cached_bundled_body(reachin_core::BuiltinMannequin::Cc0FemaleStandard);
        let mut recipe = Recipe::default();
        for (cut, hi, expected_match, expected_pieces, expected_upper) in [
            (CutType::ThighHigh, 0.62, true, 2, 2),
            (CutType::ThighHigh, 0.66, true, 2, 2),
            (CutType::ThighHigh, 0.68, true, 2, 2),
            (CutType::ThighHigh, 0.69, false, 1, 1),
            (CutType::ThighHigh, 0.78, false, 1, 1),
            (CutType::Pantyhose, 0.66, false, 2, 2),
            (CutType::Pantyhose, 0.90, true, 1, 1),
            (CutType::Pantyhose, 1.0, false, 1, 0),
        ] {
            recipe.silhouette.cut_type = cut;
            recipe.silhouette.s_end = hi;
            for strength in [0.0, 0.35, 0.58, 1.0] {
                recipe.silhouette.thigh_squish = strength;
                let assets = crate::generate_stocking_assets_for_body(&recipe, body);
                for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
                    let status = inspect_style_topology(mesh, &recipe.silhouette);
                    assert_eq!(
                        status.matches_style(),
                        expected_match,
                        "{cut:?} {hi}, {strength}, {}: {status:?}",
                        mesh.name
                    );
                    assert_eq!(status.pieces.len(), expected_pieces);
                    assert_eq!(
                        status.pieces.iter().map(|p| p.upper_loops).sum::<usize>(),
                        expected_upper
                    );
                }
            }
        }
    }

    #[test]
    fn fresh_bundled_presets_and_default_match_their_label_at_every_lod() {
        let body = cached_bundled_body(reachin_core::BuiltinMannequin::Cc0FemaleStandard);
        let recipes = std::iter::once(Recipe::default())
            .chain(PRESETS.map(|preset| find_preset(preset.id).unwrap()));
        for recipe in recipes {
            assert_eq!(BodySource::from_recipe(&recipe), Ok(BodySource::BUNDLED_DEFAULT));
            let assets = crate::generate_stocking_assets_for_body(&recipe, body);
            let expected = if recipe.silhouette.cut_type == CutType::Pantyhose {
                1
            } else {
                2
            };
            for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
                let status = inspect_style_topology(mesh, &recipe.silhouette);
                assert!(
                    status.matches_style(),
                    "{:?}, {}: {status:?}",
                    recipe.silhouette.cut_type,
                    mesh.name,
                );
                assert_eq!(status.pieces.len(), expected);
                assert!(status.pieces.iter().all(|piece| piece.upper_loops == 1));
            }
        }
    }

    #[test]
    fn all_builtin_cc0_mannequins_match_style_topology_for_all_cuts() {
        for mannequin in reachin_core::BuiltinMannequin::ALL {
            let body = cached_bundled_body(mannequin);
            for cut in CutType::ALL {
                let mut recipe = Recipe::default();
                recipe.pose.mannequin = mannequin;
                recipe.silhouette.cut_type = cut;
                recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
                let assets = crate::generate_stocking_assets_for_body(&recipe, body);
                let expected_pieces = if cut == CutType::Pantyhose { 1 } else { 2 };
                for mesh in [&assets.lod0, &assets.lod1, &assets.lod2] {
                    let status = inspect_style_topology(mesh, &recipe.silhouette);
                    assert!(
                        status.matches_style(),
                        "{mannequin:?} {cut:?} {}: {status:?}",
                        mesh.name
                    );
                    assert_eq!(status.pieces.len(), expected_pieces);
                }
            }
        }
    }
}
