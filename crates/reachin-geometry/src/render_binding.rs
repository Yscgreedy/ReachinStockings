//! Decoupled physical-to-render surface binding and per-frame transfer (#114).
//!
//! Stores each render vertex's rest-state physical triangle reference, exact
//! dyadic barycentric coordinates, and bounded local tangent/normal offsets so
//! multiple render budgets (1x / 4x / 16x) consume the same immutable physical
//! trajectory without altering simulation state or timestep.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use glam::{DMat3, DVec3, Vec3};
use reachin_body::BodySource;
use reachin_core::{
    Recipe,
    dynamics::{
        DecoupledDynamicsReport, DecoupledMotionScenario, DecoupledScenarioReport,
        DynamicConfig, RenderBudgetTransferMetrics, SurfaceContactSummary,
    },
};
use sha2::{Digest, Sha256};

use crate::{
    GeneratedMesh,
    conformal_clearance::BodySurface,
    dynamics::{LocalDynamicSolver, SEQUENCE_DURATION_SEC},
    generate_stocking_assets_with_provenance,
    render_subdivision::{
        LinearSubdivisionPlan, ReferenceTriangle, SubdivisionError, SubdivisionLimits,
    },
    style_topology::STYLE_WELD_TOLERANCE,
};

/// Maximum dimensionless tangential offset relative to a source triangle edge.
pub const MAX_LOCAL_TANGENT_OFFSET: f32 = 0.05;
/// Maximum absolute local normal offset in metres (2 mm).
pub const MAX_LOCAL_NORMAL_OFFSET_M: f32 = 0.002;

/// Ownership classification used to enforce seam, boundary, and toe-bridge
/// protection during rest-state binding and deformed-frame transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingZone {
    Standard,
    SeamBoundary,
    OpenBoundary,
    ClosedToeBridge,
}

/// Rest-state binding record for one render vertex onto the physical mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VertexBinding {
    pub source_triangle: u32,
    pub barycentric_num: [u8; 3],
    pub barycentric: [f32; 3],
    pub tangent_offset: [f32; 2],
    pub normal_offset_m: f32,
    pub zone: BindingZone,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BindingError {
    InvalidSourceTopology,
    Subdivision(SubdivisionError),
    DegeneratePhysicalTriangle { triangle: usize },
    InvalidBarycentric { vertex: usize },
    OutOfDomainTangentOffset { vertex: usize },
    OutOfRangeNormalOffset { vertex: usize, offset_m: f32 },
    SeamIncompatibility { vertices: [u32; 2], gap_m: f32 },
    ToeBridgeOffsetViolation { vertex: usize },
    IncompatibleFrameTopology,
    NonFiniteFrameState,
}

impl std::fmt::Display for BindingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSourceTopology => f.write_str("invalid physical source topology"),
            Self::Subdivision(err) => write!(f, "render binding subdivision error: {err}"),
            Self::DegeneratePhysicalTriangle { triangle } => {
                write!(f, "degenerate physical triangle {triangle}")
            }
            Self::InvalidBarycentric { vertex } => {
                write!(f, "invalid barycentric reference at render vertex {vertex}")
            }
            Self::OutOfDomainTangentOffset { vertex } => {
                write!(f, "tangent offset exits source triangle domain at render vertex {vertex}")
            }
            Self::OutOfRangeNormalOffset { vertex, offset_m } => {
                write!(f, "normal offset {offset_m} m exceeds limit at render vertex {vertex}")
            }
            Self::SeamIncompatibility { vertices, gap_m } => {
                write!(f, "incompatible seam binding between vertices {vertices:?} (gap {gap_m} m)")
            }
            Self::ToeBridgeOffsetViolation { vertex } => {
                write!(f, "nonzero local offset forbidden on closed-toe bridge vertex {vertex}")
            }
            Self::IncompatibleFrameTopology => {
                f.write_str("physical frame snapshot topology does not match binding")
            }
            Self::NonFiniteFrameState => {
                f.write_str("physical frame snapshot contains non-finite coordinates")
            }
        }
    }
}

impl std::error::Error for BindingError {}

impl From<SubdivisionError> for BindingError {
    fn from(err: SubdivisionError) -> Self {
        Self::Subdivision(err)
    }
}

/// Per-frame mapping health and failure diagnostics.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MappingDiagnostics {
    pub valid: bool,
    pub same_mesh_path: bool,
    pub fallback_to_same_mesh: bool,
    pub degenerate_physical_faces: usize,
    pub folded_render_faces: usize,
    pub seam_pairs_checked: usize,
    pub max_seam_gap_mm: f32,
    pub toe_bridge_protected_vertices: usize,
    pub seam_protected_vertices: usize,
    pub open_boundary_protected_vertices: usize,
    pub warnings: Vec<String>,
}

/// Immutable per-frame physical state captured from `LocalDynamicSolver`.
#[derive(Debug, Clone)]
pub struct PhysicalFrameSnapshot {
    pub time_sec: f32,
    pub total_substeps: u32,
    pub indices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
    pub gaps_m: Vec<f32>,
    pub penetrations_m: Vec<f32>,
    pub slips_m: Vec<f32>,
    pub strain_metrics: Vec<[f32; 4]>,
    pub free_mask: Vec<bool>,
    pub state_digest_sha256: String,
}

/// Per-frame output channels transferred from a `PhysicalFrameSnapshot`.
#[derive(Debug, Clone)]
pub struct TransferredRenderFrame {
    pub gaps_m: Vec<f32>,
    pub penetrations_m: Vec<f32>,
    pub strain_metrics: Vec<[f32; 4]>,
    pub transfer_time_ms: f64,
    pub diagnostics: MappingDiagnostics,
}

/// Reusable rest-state binding from a physical simulation mesh to a render surface.
#[derive(Debug, Clone)]
pub struct RenderSurfaceBinding {
    physical_vertex_count: usize,
    physical_indices: Vec<u32>,
    subdivision_levels: u8,
    denominator: u8,
    same_mesh_path: bool,
    rest_template: GeneratedMesh,
    bindings: Vec<VertexBinding>,
    reference_triangles: Vec<ReferenceTriangle>,
    seam_pairs: Vec<(u32, u32)>,
    binding_time_ms: f64,
    toe_bridge_protected_vertices: usize,
    seam_protected_vertices: usize,
    open_boundary_protected_vertices: usize,
}

fn weld_key(pos: [f32; 3]) -> [i64; 3] {
    pos.map(|x| (f64::from(x) / f64::from(STYLE_WELD_TOLERANCE)).round() as i64)
}

fn build_physical_weld_ids(mesh: &GeneratedMesh) -> (Vec<u32>, Vec<bool>, Vec<bool>) {
    let mut map: HashMap<[i64; 3], u32> = HashMap::new();
    let mut members: Vec<Vec<usize>> = Vec::new();
    let mut vert_weld = Vec::with_capacity(mesh.vertices.len());
    for (vi, v) in mesh.vertices.iter().enumerate() {
        let key = weld_key(v.position);
        let id = *map.entry(key).or_insert_with(|| {
            let id = members.len() as u32;
            members.push(Vec::new());
            id
        });
        members[id as usize].push(vi);
        vert_weld.push(id);
    }

    let mut is_seam = vec![false; mesh.vertices.len()];
    for group in &members {
        if group.len() < 2 {
            continue;
        }
        let uv0 = mesh.vertices[group[0]].uv;
        let has_split_uv = group[1..].iter().any(|&idx| {
            let uv = mesh.vertices[idx].uv;
            (uv[0] - uv0[0]).abs() > 1e-4 || (uv[1] - uv0[1]).abs() > 1e-4
        });
        if has_split_uv {
            for &idx in group {
                is_seam[idx] = true;
            }
        }
    }

    let mut edge_counts: HashMap<(u32, u32), usize> = HashMap::new();
    for tri in mesh.indices.as_chunks::<3>().0 {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let wa = vert_weld[a as usize];
            let wb = vert_weld[b as usize];
            if wa != wb {
                *edge_counts.entry((wa.min(wb), wa.max(wb))).or_insert(0) += 1;
            }
        }
    }
    let mut is_open_boundary_weld = vec![false; members.len()];
    for (&(wa, wb), &count) in &edge_counts {
        if count == 1 {
            is_open_boundary_weld[wa as usize] = true;
            is_open_boundary_weld[wb as usize] = true;
        }
    }
    let is_open_boundary = vert_weld
        .iter()
        .map(|&w| is_open_boundary_weld[w as usize])
        .collect();

    (vert_weld, is_seam, is_open_boundary)
}

fn validate_physical_rest(mesh: &GeneratedMesh) -> Result<(), BindingError> {
    if mesh.indices.is_empty()
        || !mesh.indices.len().is_multiple_of(3)
        || mesh.indices.iter().any(|&i| i as usize >= mesh.vertices.len())
    {
        return Err(BindingError::InvalidSourceTopology);
    }
    for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let [a, b, c] = tri.map(|i| DVec3::from_array(mesh.vertices[i as usize].position.map(f64::from)));
        if !a.is_finite() || !b.is_finite() || !c.is_finite() {
            return Err(BindingError::DegeneratePhysicalTriangle { triangle: ti });
        }
        let area2 = (b - a).cross(c - a).length();
        if !area2.is_finite() || area2 <= 1e-12 {
            return Err(BindingError::DegeneratePhysicalTriangle { triangle: ti });
        }
    }
    Ok(())
}

impl RenderSurfaceBinding {
    /// Zero-overhead 1x same-mesh fallback/baseline path.
    pub fn bind_same_mesh(
        physical_rest: &GeneratedMesh,
        toe_cap_faces: Option<&[bool]>,
    ) -> Result<Self, BindingError> {
        let started = Instant::now();
        validate_physical_rest(physical_rest)?;
        let (vert_weld, is_seam, is_open_boundary) = build_physical_weld_ids(physical_rest);
        let mut is_toe = vec![false; physical_rest.vertices.len()];
        if let Some(mask) = toe_cap_faces {
            for (fi, tri) in physical_rest.indices.as_chunks::<3>().0.iter().enumerate() {
                if mask.get(fi).copied().unwrap_or(false) {
                    for &v in tri {
                        is_toe[v as usize] = true;
                    }
                }
            }
        }
        let mut first_face: Vec<Option<(u32, usize)>> = vec![None; physical_rest.vertices.len()];
        for (fi, tri) in physical_rest.indices.as_chunks::<3>().0.iter().enumerate() {
            for (corner, &v) in tri.iter().enumerate() {
                if first_face[v as usize].is_none() {
                    first_face[v as usize] = Some((fi as u32, corner));
                }
            }
        }
        let mut bindings = Vec::with_capacity(physical_rest.vertices.len());
        let mut toe_bridge_protected_vertices = 0usize;
        let mut seam_protected_vertices = 0usize;
        let mut open_boundary_protected_vertices = 0usize;

        for vi in 0..physical_rest.vertices.len() {
            let (source_triangle, corner) = first_face[vi].unwrap_or((0, 0));
            let mut barycentric_num = [0u8; 3];
            barycentric_num[corner] = 1;
            let mut barycentric = [0.0_f32; 3];
            barycentric[corner] = 1.0;
            let zone = if is_toe[vi] {
                toe_bridge_protected_vertices += 1;
                BindingZone::ClosedToeBridge
            } else if is_seam[vi] {
                seam_protected_vertices += 1;
                BindingZone::SeamBoundary
            } else if is_open_boundary[vi] {
                open_boundary_protected_vertices += 1;
                BindingZone::OpenBoundary
            } else {
                BindingZone::Standard
            };
            bindings.push(VertexBinding {
                source_triangle,
                barycentric_num,
                barycentric,
                tangent_offset: [0.0, 0.0],
                normal_offset_m: 0.0,
                zone,
            });
        }

        let mut weld_groups: HashMap<u32, Vec<u32>> = HashMap::new();
        for (vi, &wid) in vert_weld.iter().enumerate() {
            if is_seam[vi] {
                weld_groups.entry(wid).or_default().push(vi as u32);
            }
        }
        let mut seam_pairs = Vec::new();
        for group in weld_groups.values() {
            if group.len() >= 2 {
                let first = group[0];
                for &other in &group[1..] {
                    seam_pairs.push((first, other));
                }
            }
        }

        let reference_triangles = (0..physical_rest.tri_count())
            .map(|i| ReferenceTriangle {
                source_triangle: i as u32,
                corners: [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
            })
            .collect();

        Ok(Self {
            physical_vertex_count: physical_rest.vertices.len(),
            physical_indices: physical_rest.indices.clone(),
            subdivision_levels: 0,
            denominator: 1,
            same_mesh_path: true,
            rest_template: physical_rest.clone(),
            bindings,
            reference_triangles,
            seam_pairs,
            binding_time_ms: started.elapsed().as_secs_f64() * 1000.0,
            toe_bridge_protected_vertices,
            seam_protected_vertices,
            open_boundary_protected_vertices,
        })
    }

    /// Bind a dyadically subdivided render surface (`levels` in `0..=2`) to
    /// `physical_rest` with optional bounded local detail offsets.
    pub fn bind_subdivision(
        physical_rest: &GeneratedMesh,
        levels: u8,
        toe_cap_faces: Option<&[bool]>,
        detail_rest_positions: Option<&[[f32; 3]]>,
    ) -> Result<Self, BindingError> {
        if levels == 0 && detail_rest_positions.is_none() {
            return Self::bind_same_mesh(physical_rest, toe_cap_faces);
        }
        let started = Instant::now();
        validate_physical_rest(physical_rest)?;
        let plan = LinearSubdivisionPlan::new(
            &physical_rest.indices,
            physical_rest.vertex_count(),
            levels,
            SubdivisionLimits::default(),
        )?;
        let (rest_template, _) = plan.apply_pair(physical_rest, None)?;
        let denom = plan.denominator();
        let vertex_refs = plan.vertex_references();
        let (vert_weld, is_seam_phys, is_open_boundary_phys) = build_physical_weld_ids(physical_rest);
        let coarse_tris = physical_rest.indices.as_chunks::<3>().0;

        let mut is_toe_face = vec![false; coarse_tris.len()];
        if let Some(mask) = toe_cap_faces {
            for (fi, dst) in is_toe_face.iter_mut().enumerate() {
                *dst = mask.get(fi).copied().unwrap_or(false);
            }
        }

        if let Some(details) = detail_rest_positions
            && details.len() != rest_template.vertices.len()
        {
            return Err(BindingError::IncompatibleFrameTopology);
        }

        let mut bindings = Vec::with_capacity(rest_template.vertices.len());
        let mut physical_key_groups: BTreeMap<[(u32, u8); 3], Vec<u32>> = BTreeMap::new();
        let mut toe_bridge_protected_vertices = 0usize;
        let mut seam_protected_vertices = 0usize;
        let mut open_boundary_protected_vertices = 0usize;

        for (vi, vref) in vertex_refs.iter().enumerate() {
            let tri_idx = vref.source_triangle as usize;
            let tri = *coarse_tris
                .get(tri_idx)
                .ok_or(BindingError::InvalidSourceTopology)?;
            let sum_num: u16 = vref.barycentric_num.iter().map(|&x| u16::from(x)).sum();
            if sum_num != u16::from(denom) {
                return Err(BindingError::InvalidBarycentric { vertex: vi });
            }
            let bary = vref.barycentric_num.map(|n| f32::from(n) / f32::from(denom));

            let touches_toe = is_toe_face[tri_idx];
            let touches_seam = tri
                .iter()
                .zip(&vref.barycentric_num)
                .any(|(&id, &w)| w > 0 && is_seam_phys[id as usize])
                && tri
                    .iter()
                    .zip(&vref.barycentric_num)
                    .filter(|(_, w)| **w > 0)
                    .all(|(&id, _)| is_seam_phys[id as usize]);
            let touches_open = tri
                .iter()
                .zip(&vref.barycentric_num)
                .filter(|(_, w)| **w > 0)
                .all(|(&id, _)| is_open_boundary_phys[id as usize]);

            let zone = if touches_toe {
                toe_bridge_protected_vertices += 1;
                BindingZone::ClosedToeBridge
            } else if touches_seam {
                seam_protected_vertices += 1;
                BindingZone::SeamBoundary
            } else if touches_open {
                open_boundary_protected_vertices += 1;
                BindingZone::OpenBoundary
            } else {
                BindingZone::Standard
            };

            let mut tangent_offset = [0.0_f32; 2];
            let mut normal_offset_m = 0.0_f32;
            if let Some(details) = detail_rest_positions {
                let [pa, pb, pc] = tri.map(|i| {
                    DVec3::from_array(physical_rest.vertices[i as usize].position.map(f64::from))
                });
                let e1 = pb - pa;
                let e2 = pc - pa;
                let n_raw = e1.cross(e2);
                let n_len = n_raw.length();
                if !n_len.is_finite() || n_len <= 1e-12 {
                    return Err(BindingError::DegeneratePhysicalTriangle { triangle: tri_idx });
                }
                let n_unit = n_raw / n_len;
                let base_p = pa + e1 * f64::from(bary[1]) + e2 * f64::from(bary[2]);
                let detail_p = DVec3::from_array(details[vi].map(f64::from));
                let delta = detail_p - base_p;
                if delta.length() > 1e-7 {
                    let frame = DMat3::from_cols(e1, e2, n_unit);
                    let det = frame.determinant();
                    if !det.is_finite() || det.abs() <= 1e-15 {
                        return Err(BindingError::DegeneratePhysicalTriangle { triangle: tri_idx });
                    }
                    let coeff = frame.inverse() * delta;
                    tangent_offset = [coeff.x as f32, coeff.y as f32];
                    normal_offset_m = coeff.z as f32;
                }
            }

            if !tangent_offset[0].is_finite()
                || !tangent_offset[1].is_finite()
                || !normal_offset_m.is_finite()
            {
                return Err(BindingError::NonFiniteFrameState);
            }
            if zone == BindingZone::ClosedToeBridge
                && (tangent_offset[0].abs() > 1e-6
                    || tangent_offset[1].abs() > 1e-6
                    || normal_offset_m.abs() > 1e-6)
            {
                return Err(BindingError::ToeBridgeOffsetViolation { vertex: vi });
            }
            if tangent_offset[0].abs() > MAX_LOCAL_TANGENT_OFFSET
                || tangent_offset[1].abs() > MAX_LOCAL_TANGENT_OFFSET
            {
                return Err(BindingError::OutOfDomainTangentOffset { vertex: vi });
            }
            let u1 = bary[1] + tangent_offset[0];
            let u2 = bary[2] + tangent_offset[1];
            let u0 = 1.0 - u1 - u2;
            if u0 < -1e-4 || u1 < -1e-4 || u2 < -1e-4 {
                return Err(BindingError::OutOfDomainTangentOffset { vertex: vi });
            }
            if normal_offset_m.abs() > MAX_LOCAL_NORMAL_OFFSET_M {
                return Err(BindingError::OutOfRangeNormalOffset {
                    vertex: vi,
                    offset_m: normal_offset_m,
                });
            }

            if zone == BindingZone::SeamBoundary {
                let mut key = [(u32::MAX, 0u8); 3];
                for (k, (&id, &w)) in tri.iter().zip(&vref.barycentric_num).enumerate() {
                    if w > 0 {
                        key[k] = (vert_weld[id as usize], w);
                    }
                }
                key.sort_unstable();
                physical_key_groups.entry(key).or_default().push(vi as u32);
            }

            bindings.push(VertexBinding {
                source_triangle: vref.source_triangle,
                barycentric_num: vref.barycentric_num,
                barycentric: bary,
                tangent_offset,
                normal_offset_m,
                zone,
            });
        }

        let mut seam_pairs = Vec::new();
        for group in physical_key_groups.values() {
            if group.len() < 2 {
                continue;
            }
            let first = group[0];
            for &other in &group[1..] {
                let ba = bindings[first as usize];
                let bb = bindings[other as usize];
                let pa = Self::eval_rest_pos(physical_rest, &ba);
                let pb = Self::eval_rest_pos(physical_rest, &bb);
                let gap = pa.distance(pb) as f32;
                if gap > 1e-5 {
                    return Err(BindingError::SeamIncompatibility {
                        vertices: [first, other],
                        gap_m: gap,
                    });
                }
                if (ba.normal_offset_m - bb.normal_offset_m).abs() > 1e-6 {
                    // Reject incompatible per-face normal offsets across a seam:
                    // they may appear coincident on a flat strip but split at a hinge.
                    let fa = coarse_tris[ba.source_triangle as usize];
                    let fb = coarse_tris[bb.source_triangle as usize];
                    let face_n = |t: [u32; 3]| {
                        let [p0, p1, p2] = t.map(|i| {
                            DVec3::from_array(physical_rest.vertices[i as usize].position.map(f64::from))
                        });
                        (p1 - p0).cross(p2 - p0).normalize_or_zero()
                    };
                    let na = face_n(fa);
                    let nb = face_n(fb);
                    let diff = (na * f64::from(ba.normal_offset_m)
                        - nb * f64::from(bb.normal_offset_m))
                    .length() as f32;
                    return Err(BindingError::SeamIncompatibility {
                        vertices: [first, other],
                        gap_m: diff.max(ba.normal_offset_m.abs() + bb.normal_offset_m.abs()),
                    });
                }
                seam_pairs.push((first, other));
            }
        }

        let binding = Self {
            physical_vertex_count: physical_rest.vertices.len(),
            physical_indices: physical_rest.indices.clone(),
            subdivision_levels: levels,
            denominator: denom,
            same_mesh_path: false,
            rest_template,
            bindings,
            reference_triangles: plan.reference_triangles().to_vec(),
            seam_pairs,
            binding_time_ms: started.elapsed().as_secs_f64() * 1000.0,
            toe_bridge_protected_vertices,
            seam_protected_vertices,
            open_boundary_protected_vertices,
        };
        binding.validate_binding()?;
        Ok(binding)
    }

    fn eval_rest_pos(physical_rest: &GeneratedMesh, binding: &VertexBinding) -> DVec3 {
        let tri = physical_rest.indices.as_chunks::<3>().0[binding.source_triangle as usize];
        let [pa, pb, pc] =
            tri.map(|i| DVec3::from_array(physical_rest.vertices[i as usize].position.map(f64::from)));
        let e1 = pb - pa;
        let e2 = pc - pa;
        let n = e1.cross(e2).normalize_or_zero();
        pa + e1 * f64::from(binding.barycentric[1] + binding.tangent_offset[0])
            + e2 * f64::from(binding.barycentric[2] + binding.tangent_offset[1])
            + n * f64::from(binding.normal_offset_m)
    }

    /// Fail-closed validation of all binding invariants.
    pub fn validate_binding(&self) -> Result<(), BindingError> {
        let tri_count = self.physical_indices.len() / 3;
        if tri_count == 0 || !self.physical_indices.len().is_multiple_of(3) {
            return Err(BindingError::InvalidSourceTopology);
        }
        if self.bindings.len() != self.rest_template.vertices.len() {
            return Err(BindingError::IncompatibleFrameTopology);
        }
        for (vi, b) in self.bindings.iter().enumerate() {
            if b.source_triangle as usize >= tri_count {
                return Err(BindingError::InvalidSourceTopology);
            }
            let sum_num: u16 = b.barycentric_num.iter().map(|&x| u16::from(x)).sum();
            if sum_num != u16::from(self.denominator) {
                return Err(BindingError::InvalidBarycentric { vertex: vi });
            }
            let sum_f: f32 = b.barycentric.iter().sum();
            if !sum_f.is_finite() || (sum_f - 1.0).abs() > 1e-4 {
                return Err(BindingError::InvalidBarycentric { vertex: vi });
            }
            if !b.tangent_offset[0].is_finite()
                || !b.tangent_offset[1].is_finite()
                || b.tangent_offset[0].abs() > MAX_LOCAL_TANGENT_OFFSET
                || b.tangent_offset[1].abs() > MAX_LOCAL_TANGENT_OFFSET
            {
                return Err(BindingError::OutOfDomainTangentOffset { vertex: vi });
            }
            if !b.normal_offset_m.is_finite() || b.normal_offset_m.abs() > MAX_LOCAL_NORMAL_OFFSET_M
            {
                return Err(BindingError::OutOfRangeNormalOffset {
                    vertex: vi,
                    offset_m: b.normal_offset_m,
                });
            }
            if b.zone == BindingZone::ClosedToeBridge
                && (b.tangent_offset[0].abs() > 1e-6
                    || b.tangent_offset[1].abs() > 1e-6
                    || b.normal_offset_m.abs() > 1e-6)
            {
                return Err(BindingError::ToeBridgeOffsetViolation { vertex: vi });
            }
        }
        Ok(())
    }

    pub fn rest_template(&self) -> &GeneratedMesh {
        &self.rest_template
    }

    pub fn binding_time_ms(&self) -> f64 {
        self.binding_time_ms
    }

    pub fn subdivision_levels(&self) -> u8 {
        self.subdivision_levels
    }

    pub fn is_same_mesh_path(&self) -> bool {
        self.same_mesh_path
    }

    pub fn bindings(&self) -> &[VertexBinding] {
        &self.bindings
    }

    pub fn bindings_mut_for_test(&mut self) -> &mut [VertexBinding] {
        &mut self.bindings
    }

    pub fn seam_pairs(&self) -> &[(u32, u32)] {
        &self.seam_pairs
    }

    pub fn memory_bytes(&self) -> usize {
        self.bindings.len() * size_of::<VertexBinding>()
            + self.reference_triangles.len() * size_of::<ReferenceTriangle>()
            + self.seam_pairs.len() * size_of::<(u32, u32)>()
            + self.physical_indices.len() * size_of::<u32>()
            + self.rest_template.vertices.len() * size_of::<crate::GarmentVertex>()
            + self.rest_template.indices.len() * size_of::<u32>()
            + self.rest_template.squish_morph_deltas.len() * size_of::<[f32; 3]>()
    }

    /// Return pairs `(self_vertex, other_vertex)` sharing the same exact dyadic
    /// physical sample across two render budgets (e.g. 1x vs 4x or 4x vs 16x).
    pub fn matched_vertex_pairs(&self, other: &Self) -> Vec<(u32, u32)> {
        let common_denom = self.denominator.max(other.denominator);
        let scale_a = common_denom / self.denominator;
        let scale_b = common_denom / other.denominator;
        let mut index_b: HashMap<(u32, [u8; 3]), u32> = HashMap::with_capacity(other.bindings.len());
        for (i, b) in other.bindings.iter().enumerate() {
            let key = (b.source_triangle, b.barycentric_num.map(|n| n * scale_b));
            index_b.entry(key).or_insert(i as u32);
        }
        let mut pairs = Vec::new();
        for (i, b) in self.bindings.iter().enumerate() {
            let key = (b.source_triangle, b.barycentric_num.map(|n| n * scale_a));
            if let Some(&j) = index_b.get(&key) {
                pairs.push((i as u32, j));
            }
        }
        pairs
    }

    /// One-way transfer of an immutable physical snapshot onto `out_mesh`.
    pub fn transfer_frame(
        &self,
        frame: &PhysicalFrameSnapshot,
        out_mesh: &mut GeneratedMesh,
    ) -> Result<TransferredRenderFrame, BindingError> {
        let started = Instant::now();
        if frame.positions.len() != self.physical_vertex_count
            || frame.indices != self.physical_indices
            || frame.gaps_m.len() != self.physical_vertex_count
            || frame.penetrations_m.len() != self.physical_vertex_count
            || frame.strain_metrics.len() != self.physical_vertex_count
        {
            return Err(BindingError::IncompatibleFrameTopology);
        }
        if frame.positions.iter().flatten().any(|v| !v.is_finite()) {
            return Err(BindingError::NonFiniteFrameState);
        }
        if out_mesh.vertices.len() != self.rest_template.vertices.len()
            || out_mesh.indices != self.rest_template.indices
        {
            *out_mesh = self.rest_template.clone();
        }

        let mut diagnostics = MappingDiagnostics {
            valid: true,
            same_mesh_path: self.same_mesh_path,
            fallback_to_same_mesh: false,
            degenerate_physical_faces: 0,
            folded_render_faces: 0,
            seam_pairs_checked: self.seam_pairs.len(),
            max_seam_gap_mm: 0.0,
            toe_bridge_protected_vertices: self.toe_bridge_protected_vertices,
            seam_protected_vertices: self.seam_protected_vertices,
            open_boundary_protected_vertices: self.open_boundary_protected_vertices,
            warnings: Vec::new(),
        };

        if self.same_mesh_path {
            for (v, &p) in out_mesh.vertices.iter_mut().zip(&frame.positions) {
                v.position = p;
            }
            crate::mesher::recompute_smooth_normals(out_mesh);
            for &(a, b) in &self.seam_pairs {
                let pa = Vec3::from_array(out_mesh.vertices[a as usize].position);
                let pb = Vec3::from_array(out_mesh.vertices[b as usize].position);
                diagnostics.max_seam_gap_mm =
                    diagnostics.max_seam_gap_mm.max(pa.distance(pb) * 1000.0);
            }
            return Ok(TransferredRenderFrame {
                gaps_m: frame.gaps_m.clone(),
                penetrations_m: frame.penetrations_m.clone(),
                strain_metrics: frame.strain_metrics.clone(),
                transfer_time_ms: started.elapsed().as_secs_f64() * 1000.0,
                diagnostics,
            });
        }

        let coarse_tris = self.physical_indices.as_chunks::<3>().0;
        let mut frames = Vec::with_capacity(coarse_tris.len());
        for tri in coarse_tris {
            let [pa, pb, pc] =
                tri.map(|i| DVec3::from_array(frame.positions[i as usize].map(f64::from)));
            let e1 = pb - pa;
            let e2 = pc - pa;
            let n_raw = e1.cross(e2);
            let n_len = n_raw.length();
            let valid = n_len.is_finite() && n_len > 1e-12;
            if !valid {
                diagnostics.degenerate_physical_faces += 1;
            }
            let n_unit = if valid { n_raw / n_len } else { DVec3::ZERO };
            frames.push((pa, e1, e2, n_unit, valid));
        }

        let rv_count = self.bindings.len();
        let mut gaps_m = Vec::with_capacity(rv_count);
        let mut penetrations_m = Vec::with_capacity(rv_count);
        let mut strain_metrics = Vec::with_capacity(rv_count);

        for (vi, b) in self.bindings.iter().enumerate() {
            let ti = b.source_triangle as usize;
            let tri = *coarse_tris
                .get(ti)
                .ok_or(BindingError::InvalidSourceTopology)?;
            let (pa, e1, e2, n_unit, valid) = frames[ti];
            let u1 = f64::from(b.barycentric[1] + b.tangent_offset[0]);
            let u2 = f64::from(b.barycentric[2] + b.tangent_offset[1]);
            let h = if valid {
                f64::from(b.normal_offset_m)
            } else {
                0.0
            };
            let pos = pa + e1 * u1 + e2 * u2 + n_unit * h;
            if !pos.is_finite() {
                return Err(BindingError::NonFiniteFrameState);
            }
            out_mesh.vertices[vi].position = pos.as_vec3().to_array();

            let w = b.barycentric;
            let g0 = frame.gaps_m[tri[0] as usize];
            let g1 = frame.gaps_m[tri[1] as usize];
            let g2 = frame.gaps_m[tri[2] as usize];
            let gap = if g0 >= 0.0 && g1 >= 0.0 && g2 >= 0.0 {
                g0 * w[0] + g1 * w[1] + g2 * w[2]
            } else {
                -1.0
            };
            gaps_m.push(gap);
            penetrations_m.push(
                frame.penetrations_m[tri[0] as usize] * w[0]
                    + frame.penetrations_m[tri[1] as usize] * w[1]
                    + frame.penetrations_m[tri[2] as usize] * w[2],
            );
            let mut sm = [0.0_f32; 4];
            for k in 0..4 {
                sm[k] = frame.strain_metrics[tri[0] as usize][k] * w[0]
                    + frame.strain_metrics[tri[1] as usize][k] * w[1]
                    + frame.strain_metrics[tri[2] as usize][k] * w[2];
            }
            strain_metrics.push(sm);
        }

        for &(a, b) in &self.seam_pairs {
            let pa = Vec3::from_array(out_mesh.vertices[a as usize].position);
            let pb = Vec3::from_array(out_mesh.vertices[b as usize].position);
            diagnostics.max_seam_gap_mm = diagnostics.max_seam_gap_mm.max(pa.distance(pb) * 1000.0);
        }

        for (tri, ref_tri) in out_mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .zip(&self.reference_triangles)
        {
            let (_, _, _, parent_n, valid) = frames[ref_tri.source_triangle as usize];
            if !valid {
                continue;
            }
            let [p0, p1, p2] =
                tri.map(|i| DVec3::from_array(out_mesh.vertices[i as usize].position.map(f64::from)));
            let child_n = (p1 - p0).cross(p2 - p0);
            if !child_n.is_finite() || child_n.dot(parent_n) <= 0.0 {
                diagnostics.folded_render_faces += 1;
            }
        }

        crate::mesher::recompute_smooth_normals(out_mesh);

        if diagnostics.degenerate_physical_faces > 0 {
            diagnostics.warnings.push(format!(
                "{} degenerate physical triangle(s) encountered during transfer",
                diagnostics.degenerate_physical_faces
            ));
        }
        if diagnostics.folded_render_faces > 0 {
            diagnostics.valid = false;
            diagnostics.warnings.push(format!(
                "{} folded render triangle(s) detected during transfer",
                diagnostics.folded_render_faces
            ));
        }

        Ok(TransferredRenderFrame {
            gaps_m,
            penetrations_m,
            strain_metrics,
            transfer_time_ms: started.elapsed().as_secs_f64() * 1000.0,
            diagnostics,
        })
    }

    /// Transfer a physical frame with fail-closed fallback to the 1x same-mesh
    /// physical surface if binding validation or refined transfer fails.
    pub fn transfer_frame_with_fallback(
        &self,
        frame: &PhysicalFrameSnapshot,
        physical_rest: &GeneratedMesh,
        out_mesh: &mut GeneratedMesh,
    ) -> TransferredRenderFrame {
        let started = Instant::now();
        let attempt = self.validate_binding().and_then(|()| {
            let result = self.transfer_frame(frame, out_mesh)?;
            if result.diagnostics.folded_render_faces > 0
                || result.diagnostics.degenerate_physical_faces > 0
            {
                return Err(BindingError::DegeneratePhysicalTriangle { triangle: 0 });
            }
            Ok(result)
        });
        match attempt {
            Ok(ok) => ok,
            Err(err) => {
                *out_mesh = physical_rest.clone();
                if frame.positions.len() == out_mesh.vertices.len() {
                    for (v, &p) in out_mesh.vertices.iter_mut().zip(&frame.positions) {
                        if p.iter().all(|c| c.is_finite()) {
                            v.position = p;
                        }
                    }
                    crate::mesher::recompute_smooth_normals(out_mesh);
                }
                TransferredRenderFrame {
                    gaps_m: frame.gaps_m.clone(),
                    penetrations_m: frame.penetrations_m.clone(),
                    strain_metrics: frame.strain_metrics.clone(),
                    transfer_time_ms: started.elapsed().as_secs_f64() * 1000.0,
                    diagnostics: MappingDiagnostics {
                        valid: false,
                        same_mesh_path: true,
                        fallback_to_same_mesh: true,
                        degenerate_physical_faces: usize::from(matches!(
                            err,
                            BindingError::DegeneratePhysicalTriangle { .. }
                        )),
                        folded_render_faces: 0,
                        seam_pairs_checked: 0,
                        max_seam_gap_mm: 0.0,
                        toe_bridge_protected_vertices: self.toe_bridge_protected_vertices,
                        seam_protected_vertices: self.seam_protected_vertices,
                        open_boundary_protected_vertices: self.open_boundary_protected_vertices,
                        warnings: vec![format!("fallback to same-mesh path: {err}")],
                    },
                }
            }
        }
    }
}

fn render_surface_contact(
    render_mesh: &GeneratedMesh,
    binding: &RenderSurfaceBinding,
    solver: &LocalDynamicSolver,
    body_surface: &BodySurface,
) -> SurfaceContactSummary {
    let coarse_tris = binding.physical_indices.as_chunks::<3>().0;
    let mut summary = SurfaceContactSummary::default();
    for (tri, ref_tri) in render_mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(&binding.reference_triangles)
    {
        let parent = coarse_tris[ref_tri.source_triangle as usize];
        let free_count = parent.iter().filter(|&&i| solver.node_is_free(i as usize)).count();
        let group = match free_count {
            0 => &mut summary.pinned,
            3 => &mut summary.active_band,
            _ => &mut summary.transition,
        };
        group.triangles += 1;
        let pts = tri.map(|i| Vec3::from_array(render_mesh.vertices[i as usize].position));
        group.body_surface_contacts += usize::from(body_surface.intersects_triangle(pts));
    }
    summary
}

fn merge_peak_contacts(dst: &mut SurfaceContactSummary, src: SurfaceContactSummary) {
    dst.active_band.triangles = src.active_band.triangles;
    dst.active_band.body_surface_contacts = dst
        .active_band
        .body_surface_contacts
        .max(src.active_band.body_surface_contacts);
    dst.transition.triangles = src.transition.triangles;
    dst.transition.body_surface_contacts = dst
        .transition
        .body_surface_contacts
        .max(src.transition.body_surface_contacts);
    dst.pinned.triangles = src.pinned.triangles;
    dst.pinned.body_surface_contacts = dst
        .pinned
        .body_surface_contacts
        .max(src.pinned.body_surface_contacts);
}

fn digest_sequence(digests: &[String]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"reachin-physical-sequence-v1\0");
    for d in digests {
        hasher.update(d.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Run the #114 decoupled dynamics verification across all four motion regimes
/// (`stationary`, `knee_flex`, `crossed_leg`, `ankle_flex`) and render budgets
/// (`1x`, `4x`, `16x` up to `max_level`).
pub fn run_decoupled_dynamics_audit(
    recipe: &Recipe,
    preset_label: &str,
    dt_sec: f32,
    max_level: u8,
) -> Result<DecoupledDynamicsReport, String> {
    if !dt_sec.is_finite() || !(1.0 / 960.0..=1.0 / 15.0).contains(&dt_sec) {
        return Err("dt must be finite and within [1/960, 1/15] seconds".into());
    }
    let max_level = max_level.min(2);
    let body = BodySource::from_recipe(recipe)?.load()?;
    let skeleton = body.skeleton().clone();
    let (assets, provenance) = generate_stocking_assets_with_provenance(recipe, body.as_ref());
    if assets.lod0.indices.is_empty() {
        return Err("No garment triangles generated for decoupled dynamics audit".into());
    }
    let base_cfg = recipe.industrial.dynamics.unwrap_or_default();
    let mut scenarios = Vec::with_capacity(DecoupledMotionScenario::ALL.len());

    for scenario in DecoupledMotionScenario::ALL {
        let cfg = DynamicConfig {
            enabled: true,
            region: scenario.region(),
            ..base_cfg
        };
        let mut bindings = Vec::with_capacity((max_level + 1) as usize);
        for level in 0..=max_level {
            let b = RenderSurfaceBinding::bind_subdivision(
                &assets.lod0,
                level,
                Some(&provenance.lod0_toe_cap_faces),
                None,
            )
            .map_err(|e| format!("bind level {level}: {e}"))?;
            bindings.push(b);
        }

        // Pass 1: run the canonical physical solver once, capture immutable
        // snapshots (and keyframe posed body surfaces), and transfer every
        // render budget 0..=max_level over those exact immutable frames.
        let mut solver = LocalDynamicSolver::new(&assets, &skeleton, recipe, cfg);
        let mut ref_digests = Vec::new();
        let mut ref_frames = Vec::new();
        let mut keyframe_surfaces: Vec<Option<BodySurface>> = Vec::new();
        let keyframe_times = [0.20_f32, 0.90_f32, 1.15_f32, SEQUENCE_DURATION_SEC];
        let mut captured_kf = [false; 4];
        while solver.time_sec() < SEQUENCE_DURATION_SEC {
            solver.step_scenario(dt_sec, scenario);
            let frame = solver.capture_physical_frame(&assets.lod0)?;
            ref_digests.push(frame.state_digest_sha256.clone());
            ref_frames.push(frame);
            let mut surface = None;
            for (ki, &kf_t) in keyframe_times.iter().enumerate() {
                if !captured_kf[ki]
                    && solver.time_sec()
                        >= kf_t - if kf_t == SEQUENCE_DURATION_SEC { 0.0 } else { 0.5 * dt_sec }
                {
                    captured_kf[ki] = true;
                    surface = solver.posed_body_surface();
                }
            }
            keyframe_surfaces.push(surface);
        }
        let reference_digest = digest_sequence(&ref_digests);
        let reference_substeps = solver.total_substeps();
        let budget_frames_count = ref_frames.len();

        let mut budget_reports = Vec::with_capacity(bindings.len());
        let mut prev_binding_and_positions: Option<(usize, Vec<Vec<[f32; 3]>>)> = None;

        for (bi, binding) in bindings.iter().enumerate() {
            let mut out_mesh = binding.rest_template().clone();
            let mut prev_positions: Option<Vec<[f32; 3]>> = None;
            let mut all_positions = Vec::with_capacity(ref_frames.len());
            let mut transfer_sum_ms = 0.0_f64;
            let mut transfer_max_ms = 0.0_f64;
            let mut max_offset_mm = 0.0_f32;
            let mut max_seam_gap_mm = 0.0_f32;
            let mut worst_pen_mm = 0.0_f32;
            let mut max_adj_mm = 0.0_f32;
            let mut adj_sq_sum = 0.0_f64;
            let mut adj_samples = 0usize;
            let mut degenerate_faces = 0usize;
            let mut folded_faces = 0usize;
            let mut fallback_triggered = false;
            let mut warnings = Vec::new();
            let mut peak_contacts = SurfaceContactSummary::default();

            for (frame, surface) in ref_frames.iter().zip(&keyframe_surfaces) {
                let transferred =
                    binding.transfer_frame_with_fallback(frame, &assets.lod0, &mut out_mesh);
                transfer_sum_ms += transferred.transfer_time_ms;
                transfer_max_ms = transfer_max_ms.max(transferred.transfer_time_ms);
                max_seam_gap_mm = max_seam_gap_mm.max(transferred.diagnostics.max_seam_gap_mm);
                degenerate_faces += transferred.diagnostics.degenerate_physical_faces;
                folded_faces += transferred.diagnostics.folded_render_faces;
                if transferred.diagnostics.fallback_to_same_mesh {
                    fallback_triggered = true;
                }
                for w in transferred.diagnostics.warnings {
                    if warnings.len() < 8 && !warnings.contains(&w) {
                        warnings.push(w);
                    }
                }
                for &p in &frame.penetrations_m {
                    worst_pen_mm = worst_pen_mm.max(p * 1000.0);
                }
                if !binding.is_same_mesh_path() {
                    let coarse_tris = binding.physical_indices.as_chunks::<3>().0;
                    for (vi, b) in binding.bindings().iter().enumerate() {
                        let tri = coarse_tris[b.source_triangle as usize];
                        let w = b.barycentric;
                        let expected = Vec3::from_array(frame.positions[tri[0] as usize]) * w[0]
                            + Vec3::from_array(frame.positions[tri[1] as usize]) * w[1]
                            + Vec3::from_array(frame.positions[tri[2] as usize]) * w[2];
                        let actual = Vec3::from_array(out_mesh.vertices[vi].position);
                        max_offset_mm = max_offset_mm.max(actual.distance(expected) * 1000.0);
                    }
                }

                let cur_positions: Vec<[f32; 3]> =
                    out_mesh.vertices.iter().map(|v| v.position).collect();
                if let Some(prev) = &prev_positions {
                    for (&a, &b) in prev.iter().zip(&cur_positions) {
                        let d = Vec3::from_array(a).distance(Vec3::from_array(b)) * 1000.0;
                        max_adj_mm = max_adj_mm.max(d);
                        adj_sq_sum += f64::from(d) * f64::from(d);
                        adj_samples += 1;
                    }
                }
                prev_positions = Some(cur_positions.clone());
                all_positions.push(cur_positions);

                if let Some(surface) = surface {
                    let c = render_surface_contact(&out_mesh, binding, &solver, surface);
                    merge_peak_contacts(&mut peak_contacts, c);
                }
            }

            let mut max_matched_budget_diff_mm = 0.0_f32;
            if let Some((prev_bi, prev_all)) = &prev_binding_and_positions {
                let pairs = bindings[*prev_bi].matched_vertex_pairs(binding);
                for (f_idx, cur_pos) in all_positions.iter().enumerate() {
                    let prev_pos = &prev_all[f_idx];
                    for &(ia, ib) in &pairs {
                        let d = Vec3::from_array(prev_pos[ia as usize])
                            .distance(Vec3::from_array(cur_pos[ib as usize]))
                            * 1000.0;
                        max_matched_budget_diff_mm = max_matched_budget_diff_mm.max(d);
                    }
                }
            }
            prev_binding_and_positions = Some((bi, all_positions));

            let scale = 1u32 << (2 * bi);
            let rms_adj_mm = if adj_samples > 0 {
                (adj_sq_sum / adj_samples as f64).sqrt() as f32
            } else {
                0.0
            };
            budget_reports.push(RenderBudgetTransferMetrics {
                budget_label: format!("{scale}x"),
                subdivision_levels: bi as u8,
                same_mesh_path: binding.is_same_mesh_path(),
                render_vertices: binding.rest_template().vertices.len(),
                render_triangles: binding.rest_template().tri_count(),
                binding_time_ms: binding.binding_time_ms(),
                mean_transfer_time_ms: transfer_sum_ms / budget_frames_count.max(1) as f64,
                max_transfer_time_ms: transfer_max_ms,
                binding_memory_bytes: binding.memory_bytes(),
                max_offset_from_physical_mm: max_offset_mm,
                max_matched_budget_diff_mm,
                max_seam_gap_mm,
                worst_physical_penetration_mm: worst_pen_mm,
                peak_render_surface_contacts: peak_contacts,
                max_adjacent_frame_displacement_mm: max_adj_mm,
                rms_adjacent_frame_displacement_mm: rms_adj_mm,
                degenerate_physical_faces: degenerate_faces,
                folded_render_faces: folded_faces,
                toe_bridge_protected_vertices: binding.toe_bridge_protected_vertices,
                seam_protected_vertices: binding.seam_protected_vertices,
                fallback_triggered,
                warnings,
            });
        }

        // Pass 2: independent mid-sequence budget switching run (0 -> 1 -> max -> 1 -> 0)
        // proving the physical trajectory & total substeps remain bit-identical.
        let mut switch_solver = LocalDynamicSolver::new(&assets, &skeleton, recipe, cfg);
        let mut switch_digests = Vec::new();
        let mut switch_scratches: Vec<GeneratedMesh> =
            bindings.iter().map(|b| b.rest_template().clone()).collect();
        let mut frame_i = 0usize;
        while switch_solver.time_sec() < SEQUENCE_DURATION_SEC {
            switch_solver.step_scenario(dt_sec, scenario);
            let frame = switch_solver.capture_physical_frame(&assets.lod0)?;
            switch_digests.push(frame.state_digest_sha256.clone());
            let active = (frame_i / 4) % bindings.len();
            let _ = bindings[active].transfer_frame_with_fallback(
                &frame,
                &assets.lod0,
                &mut switch_scratches[active],
            );
            frame_i += 1;
        }
        let switch_digest = digest_sequence(&switch_digests);
        let switch_ok = switch_digest == reference_digest
            && switch_solver.total_substeps() == reference_substeps;

        scenarios.push(DecoupledScenarioReport {
            scenario,
            frames: budget_frames_count,
            dt_sec,
            total_substeps: reference_substeps,
            physical_vertices: assets.lod0.vertices.len(),
            physical_triangles: assets.lod0.tri_count(),
            physical_trajectory_sha256: reference_digest,
            trajectory_invariant_across_budgets: switch_ok,
            timestep_invariant_across_budgets: switch_solver.total_substeps() == reference_substeps,
            mid_sequence_switch_invariant: switch_ok,
            budgets: budget_reports,
        });
    }

    Ok(DecoupledDynamicsReport {
        version: 1,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        preset: preset_label.to_owned(),
        scenarios,
        limits: vec![
            "Physical simulation runs on the canonical LOD0 cloth mesh; higher render budgets consume immutable PhysicalFrameSnapshot outputs one-way.".into(),
            "Local knee/ankle band is dynamically simulated; remaining vertices are kinematically pinned to LBS.".into(),
            "Render surface contacts are sampled against the posed BodySurface at the four sequence keyframes (extend, flex_peak, hold_end, return_end).".into(),
            "Timing and memory metrics reflect Rust CPU binding structures and transfer loops, excluding GPU upload and shader execution.".into(),
            "CrossedLeg exercises deep knee flexion at default substeps; physical penetration and surface contacts originate in the coarse physical solver and are reported rather than masked by render transfer.".into(),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_subdivision::SubdivisionLimits;
    use reachin_core::{CutType, find_preset, industrial::IndustrialSpec};

    fn test_recipe(open_toe: bool) -> Recipe {
        let mut recipe = find_preset("sheer_20d_black").unwrap();
        let mut spec =
            IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        spec.dynamics = Some(DynamicConfig {
            enabled: true,
            ..DynamicConfig::default()
        });
        recipe.industrial = spec;
        recipe.silhouette.cut_type = CutType::ThighHigh;
        recipe.silhouette.s_end = recipe.default_s_end_for_cut(CutType::ThighHigh);
        recipe.silhouette.open_toe = open_toe;
        recipe
    }

    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "full 4-scenario decoupled dynamics audit; run in release mode"
    )]
    fn decoupled_audit_all_scenarios_invariant_and_continuous() {
        let recipe = test_recipe(false);
        let max_level = if cfg!(debug_assertions) { 1 } else { 2 };
        let report =
            run_decoupled_dynamics_audit(&recipe, "sheer_20d_black", 1.0 / 16.0, max_level)
                .unwrap();
        assert_eq!(report.scenarios.len(), 4);
        for scenario in &report.scenarios {
            assert!(
                scenario.trajectory_invariant_across_budgets,
                "{:?} trajectory diverged",
                scenario.scenario
            );
            assert!(
                scenario.timestep_invariant_across_budgets,
                "{:?} substeps diverged",
                scenario.scenario
            );
            assert!(
                scenario.mid_sequence_switch_invariant,
                "{:?} mid-sequence switch diverged",
                scenario.scenario
            );
            assert_eq!(scenario.budgets.len(), (max_level + 1) as usize);
            assert!(scenario.budgets[0].same_mesh_path);
            assert!(!scenario.budgets[1].same_mesh_path);
            if max_level >= 2 {
                assert!(!scenario.budgets[2].same_mesh_path);
            }
            for b in &scenario.budgets {
                assert!(!b.fallback_triggered, "{:?} {}: {:?}", scenario.scenario, b.budget_label, b.warnings);
                assert!(b.binding_memory_bytes > 0);
                assert!(b.max_seam_gap_mm < 1e-3, "{:?} {}: seam {}", scenario.scenario, b.budget_label, b.max_seam_gap_mm);
                assert!(b.max_matched_budget_diff_mm < 1e-3);
                assert_eq!(b.degenerate_physical_faces, 0);
                assert_eq!(b.folded_render_faces, 0);
                if scenario.scenario == DecoupledMotionScenario::Stationary {
                    assert!(
                        b.max_adjacent_frame_displacement_mm < 0.05,
                        "Stationary {}: adj={}",
                        b.budget_label,
                        b.max_adjacent_frame_displacement_mm
                    );
                }
            }
        }
    }

    #[test]
    fn rest_detail_binding_preserves_offsets_and_rejects_bad_seams_or_toe_bridge() {
        let recipe = test_recipe(false);
        let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
        let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
        let src = &assets.lod0;
        let plan =
            LinearSubdivisionPlan::new(&src.indices, src.vertex_count(), 1, SubdivisionLimits::default())
                .unwrap();
        let (linear, _) = plan.apply_pair(src, None).unwrap();

        // 1. Compatible small interior normal offset succeeds and tracks cleanly.
        let mut details: Vec<[f32; 3]> = linear.vertices.iter().map(|v| v.position).collect();
        let toe_face = provenance.lod0_toe_cap_faces.iter().position(|&t| t).unwrap();
        let mut toe_vert = None;
        let mut standard_vert = None;
        let binding_plain = RenderSurfaceBinding::bind_subdivision(
            src,
            1,
            Some(&provenance.lod0_toe_cap_faces),
            None,
        )
        .unwrap();
        for (vi, b) in binding_plain.bindings().iter().enumerate() {
            if b.zone == BindingZone::ClosedToeBridge && toe_vert.is_none() {
                toe_vert = Some(vi);
            }
            if b.zone == BindingZone::Standard
                && vi >= src.vertex_count()
                && b.barycentric.iter().filter(|&&w| w > 0.0).count() >= 2
                && standard_vert.is_none()
            {
                standard_vert = Some(vi);
            }
        }
        let sv = standard_vert.unwrap();
        let sv_tri = src.indices.as_chunks::<3>().0[binding_plain.bindings()[sv].source_triangle as usize];
        let [pa, pb, pc] = sv_tri.map(|i| Vec3::from_array(src.vertices[i as usize].position));
        let n = (pb - pa).cross(pc - pa).normalize();
        details[sv] = (Vec3::from_array(details[sv]) + n * 0.0005).to_array();
        let detailed_binding = RenderSurfaceBinding::bind_subdivision(
            src,
            1,
            Some(&provenance.lod0_toe_cap_faces),
            Some(&details),
        )
        .unwrap();
        assert!(detailed_binding.bindings()[sv].normal_offset_m.abs() > 0.0001);

        // 2. Nonzero offset on closed-toe bridge is rejected.
        let tv = toe_vert.unwrap();
        let mut toe_bad = linear.vertices.iter().map(|v| v.position).collect::<Vec<_>>();
        toe_bad[tv][1] += 0.0005;
        let err = RenderSurfaceBinding::bind_subdivision(
            src,
            1,
            Some(&provenance.lod0_toe_cap_faces),
            Some(&toe_bad),
        )
        .unwrap_err();
        assert!(
            matches!(err, BindingError::ToeBridgeOffsetViolation { .. }),
            "expected ToeBridgeOffsetViolation for toe face {toe_face}, got {err:?}"
        );

        // 3. Out-of-range normal offset (> 2 mm) is rejected.
        let mut too_far = linear.vertices.iter().map(|v| v.position).collect::<Vec<_>>();
        too_far[sv] = (Vec3::from_array(too_far[sv]) + n * 0.005).to_array();
        let err = RenderSurfaceBinding::bind_subdivision(
            src,
            1,
            Some(&provenance.lod0_toe_cap_faces),
            Some(&too_far),
        )
        .unwrap_err();
        assert!(matches!(err, BindingError::OutOfRangeNormalOffset { .. }), "got {err:?}");

        // 4. Incompatible per-face seam normal offset is rejected.
        let &(sa, sb) = binding_plain.seam_pairs().first().unwrap();
        let sa_tri =
            src.indices.as_chunks::<3>().0[binding_plain.bindings()[sa as usize].source_triangle as usize];
        let [spa, spb, spc] = sa_tri.map(|i| Vec3::from_array(src.vertices[i as usize].position));
        let seam_face_n = (spb - spa).cross(spc - spa).normalize();
        let mut seam_bad = linear.vertices.iter().map(|v| v.position).collect::<Vec<_>>();
        seam_bad[sa as usize] =
            (Vec3::from_array(seam_bad[sa as usize]) + seam_face_n * 0.0005).to_array();
        let err = RenderSurfaceBinding::bind_subdivision(
            src,
            1,
            Some(&provenance.lod0_toe_cap_faces),
            Some(&seam_bad),
        )
        .unwrap_err();
        assert!(
            matches!(err, BindingError::SeamIncompatibility { vertices, .. } if vertices == [sa, sb] || vertices == [sb, sa]),
            "got {err:?}"
        );
    }

    #[test]
    fn mapping_failures_trigger_clean_same_mesh_fallback() {
        let recipe = test_recipe(true);
        let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
        let (assets, provenance) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());
        let solver = LocalDynamicSolver::new(
            &assets,
            body.skeleton(),
            &recipe,
            recipe.industrial.dynamics.unwrap(),
        );
        let frame = solver.capture_physical_frame(&assets.lod0).unwrap();
        let mut binding = RenderSurfaceBinding::bind_subdivision(
            &assets.lod0,
            1,
            Some(&provenance.lod0_toe_cap_faces),
            None,
        )
        .unwrap();
        let mut out = binding.rest_template().clone();

        // 1. Corrupt source_triangle out of range.
        let saved = binding.bindings()[0];
        binding.bindings_mut_for_test()[0].source_triangle = u32::MAX;
        let res = binding.transfer_frame_with_fallback(&frame, &assets.lod0, &mut out);
        assert!(res.diagnostics.fallback_to_same_mesh);
        assert!(!res.diagnostics.valid);
        assert_eq!(out.vertices.len(), assets.lod0.vertices.len());
        binding.bindings_mut_for_test()[0] = saved;

        // 2. Corrupt barycentric coordinates.
        binding.bindings_mut_for_test()[0].barycentric = [2.0, 0.0, 0.0];
        let res = binding.transfer_frame_with_fallback(&frame, &assets.lod0, &mut out);
        assert!(res.diagnostics.fallback_to_same_mesh);
        binding.bindings_mut_for_test()[0] = saved;

        // 3. Collapsed physical triangle in frame triggers fallback with zero NaNs.
        let mut bad_frame = frame.clone();
        let [a, b, c] = [
            bad_frame.indices[0] as usize,
            bad_frame.indices[1] as usize,
            bad_frame.indices[2] as usize,
        ];
        bad_frame.positions[b] = bad_frame.positions[a];
        bad_frame.positions[c] = bad_frame.positions[a];
        let res = binding.transfer_frame_with_fallback(&bad_frame, &assets.lod0, &mut out);
        assert!(res.diagnostics.fallback_to_same_mesh);
        assert!(out.vertices.iter().all(|v| v.position.iter().all(|x| x.is_finite())));

        // 4. Topology mismatch between frame and binding triggers fallback.
        let mut mismatched = frame;
        mismatched.positions.pop();
        let res = binding.transfer_frame_with_fallback(&mismatched, &assets.lod0, &mut out);
        assert!(res.diagnostics.fallback_to_same_mesh);
    }
}
