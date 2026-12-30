//! Leaf mesh value types, provenance records, and normal smoothing shared across
//! `reachin-geometry` without depending on `mesher` or any other sibling module.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

/// Interleaved garment/body vertex format used by both `reachin-gpu` and `reachin-export`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GarmentVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub stretch: f32,
    pub s_param: f32,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Generated mesh with triangle indices, optional authored quads, and morph target deltas.
#[derive(Debug, Clone)]
pub struct GeneratedMesh {
    pub name: String,
    pub vertices: Vec<GarmentVertex>,
    pub quads: Vec<[u32; 4]>,
    pub indices: Vec<u32>,
    /// Per-vertex position delta for `BS_Stocking_ThighSquish`.
    pub squish_morph_deltas: Vec<[f32; 3]>,
}

impl GeneratedMesh {
    pub fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn quad_count(&self) -> usize {
        self.quads.len()
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }
}

/// Destination mapping for one LOD0 vertex under conformal edge-collapse
/// simplification. `exact` is false when the vertex collapsed into another root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LodVertexDestination {
    pub vertex: u32,
    pub exact: bool,
}

/// Exact provenance emitted by edge-collapse simplification from LOD0 to a
/// lower LOD. Replaced triangles report `None` rather than guessing an origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LodSimplificationMap {
    pub vertex_destinations: Vec<Option<LodVertexDestination>>,
    pub face_retentions: Vec<FaceRetention>,
    pub output_face_origin: Vec<Option<u32>>,
}

/// The compact source domain is selected from the original bundled reference rig
/// before garment offset, toe construction, clipping or LOD processing. IDs are
/// zero-based vertices and triangle ordinals in the loaded neutral reference body,
/// not post-clip garment IDs or a calibrated anatomical/corner chart.
#[derive(Debug, Clone)]
pub struct SingleLegSource {
    pub side: reachin_core::leg_override::LegSide,
    pub body_vertex_ids: Vec<u32>,
    pub body_triangle_ids: Vec<u32>,
    pub toe_ridge_vertices: usize,
    pub toe_cap_vertices: usize,
}

/// Source-face reference for an actual emitted LOD0 triangle. Both arrays use
/// the real output index-stream corner order; source IDs are original neutral
/// body vertex IDs in original face winding. The weights witness the offset
/// and cut construction before optional contact displacement, not a spatial
/// reconstruction on the final surface.
#[derive(Clone, Copy, Debug)]
pub struct SourceFaceReference {
    pub source_triangle: u32,
    pub source_vertices: [u32; 3],
    pub barycentric: [[f64; 3]; 3],
}

/// Ordered LOD0 triangle fate during an actual edge-collapse replay. A
/// retained triangle keeps every original source root in its original corner
/// order. Replacement and collapse expose no destination chart address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceRetention {
    Retained { output_triangle: u32 },
    LostCollapsed,
    LostReplaced,
}

/// Additional opt-in LOD1/2 correspondence in LOD0 triangle order. Existing
/// LOD0 reference and ordinary mesh generation remain unchanged.
pub struct RetainedLodReference {
    pub lod1: Vec<FaceRetention>,
    pub lod2: Vec<FaceRetention>,
}

/// Recompute position-welded, area-weighted smooth vertex normals so specular highlights
/// glide continuously across UV seams, pelvis/leg joins, crotch arch, and rounded caps.
pub(crate) fn recompute_smooth_normals(mesh: &mut GeneratedMesh) {
    let vcount = mesh.vertices.len();
    let mut accum = vec![Vec3::ZERO; vcount];

    for tri in mesh.indices.as_chunks::<3>().0 {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(mesh.vertices[i0].position);
        let p1 = Vec3::from_array(mesh.vertices[i1].position);
        let p2 = Vec3::from_array(mesh.vertices[i2].position);
        let area_n = (p1 - p0).cross(p2 - p0);
        accum[i0] += area_n;
        accum[i1] += area_n;
        accum[i2] += area_n;
    }

    // Weld accumulated normals across coincident spatial vertices (0.1 mm quantization).
    let mut welded: HashMap<(i32, i32, i32), Vec3> = HashMap::with_capacity(vcount);
    let key_of = |p: [f32; 3]| {
        (
            (p[0] * 10_000.0).round() as i32,
            (p[1] * 10_000.0).round() as i32,
            (p[2] * 10_000.0).round() as i32,
        )
    };

    for (i, v) in mesh.vertices.iter().enumerate() {
        *welded.entry(key_of(v.position)).or_insert(Vec3::ZERO) += accum[i];
    }

    for v in &mut mesh.vertices {
        let n_sum = welded.get(&key_of(v.position)).copied().unwrap_or(Vec3::ZERO);
        let old_n = Vec3::from_array(v.normal).normalize_or(Vec3::Y);
        let n = if n_sum.length_squared() > 1e-12 {
            n_sum.normalize()
        } else {
            old_n
        };
        v.normal = n.to_array();

        let t_raw = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
        let t = (t_raw - n * t_raw.dot(n)).normalize_or_zero();
        if t.length_squared() > 0.25 {
            v.tangent[0] = t.x;
            v.tangent[1] = t.y;
            v.tangent[2] = t.z;
        }
    }
}
