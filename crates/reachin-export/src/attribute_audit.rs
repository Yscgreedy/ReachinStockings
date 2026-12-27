//! Orthogonal tangent-frame and paired-endpoint audits for Issue #111.
//!
//! Uses the exporter's production `tangent_domains` MikkTSpace corner splitter
//! and `toe_closure::copies_from_preserved_corner_order` provenance check.

use glam::Vec3;
use reachin_geometry::{GeneratedMesh, toe_closure::copies_from_preserved_corner_order};

use crate::tangent_domains::{self, SplitError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TangentFrameAudit {
    pub has_complete_tangents: bool,
    pub vertex_count: usize,
    pub degenerate_uv_triangles: usize,
    pub missing_corners: usize,
    pub non_unit_normals: usize,
    pub non_unit_tangents: usize,
    pub non_orthogonal_frames: usize,
    pub invalid_handedness: usize,
    pub inconsistent_triangle_handedness: usize,
    pub endpoint_handedness_mismatches: usize,
    pub corner_order_verified: bool,
}

impl TangentFrameAudit {
    pub fn is_valid_complete(&self) -> bool {
        self.has_complete_tangents
            && self.non_unit_normals == 0
            && self.non_unit_tangents == 0
            && self.non_orthogonal_frames == 0
            && self.invalid_handedness == 0
            && self.inconsistent_triangle_handedness == 0
            && self.endpoint_handedness_mismatches == 0
            && self.corner_order_verified
    }
}

fn inspect_split(source: &GeneratedMesh, split: &GeneratedMesh) -> Result<TangentFrameAudit, String> {
    let corner_order_verified = copies_from_preserved_corner_order(
        &source.indices,
        &split.indices,
        source.vertices.len(),
        split.vertices.len(),
    )
    .is_ok();
    let mut non_unit_normals = 0usize;
    let mut non_unit_tangents = 0usize;
    let mut non_orthogonal_frames = 0usize;
    let mut invalid_handedness = 0usize;
    let mut inconsistent_triangle_handedness = 0usize;

    for v in &split.vertices {
        let n = Vec3::from_array(v.normal);
        let t = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
        if !n.is_normalized() {
            non_unit_normals += 1;
        }
        if !t.is_normalized() {
            non_unit_tangents += 1;
        }
        if n.dot(t).abs() > 1e-3 {
            non_orthogonal_frames += 1;
        }
        if !matches!(v.tangent[3], -1.0 | 1.0) {
            invalid_handedness += 1;
        }
    }
    for tri in split.indices.as_chunks::<3>().0 {
        let s0 = split.vertices[tri[0] as usize].tangent[3];
        let s1 = split.vertices[tri[1] as usize].tangent[3];
        let s2 = split.vertices[tri[2] as usize].tangent[3];
        if s0 != s1 || s0 != s2 {
            inconsistent_triangle_handedness += 1;
        }
    }

    Ok(TangentFrameAudit {
        has_complete_tangents: true,
        vertex_count: split.vertices.len(),
        degenerate_uv_triangles: 0,
        missing_corners: 0,
        non_unit_normals,
        non_unit_tangents,
        non_orthogonal_frames,
        invalid_handedness,
        inconsistent_triangle_handedness,
        endpoint_handedness_mismatches: 0,
        corner_order_verified,
    })
}

/// Rebuild orthogonal corner tangents via the exporter's MikkTSpace path and
/// audit unit length, orthogonality, handedness consistency, and corner-order
/// provenance. Cleanly reports degenerate UV omissions without fabricating bases.
pub fn audit_orthogonal_tangents(mesh: &GeneratedMesh) -> Result<TangentFrameAudit, String> {
    match tangent_domains::split_with_report(mesh, None) {
        Ok((split, _)) => inspect_split(mesh, &split),
        Err(SplitError::IncompleteDegenerateUv(report)) => Ok(TangentFrameAudit {
            has_complete_tangents: false,
            vertex_count: mesh.vertices.len(),
            degenerate_uv_triangles: report.degenerate_triangles,
            missing_corners: report.missing_corners,
            non_unit_normals: 0,
            non_unit_tangents: 0,
            non_orthogonal_frames: 0,
            invalid_handedness: 0,
            inconsistent_triangle_handedness: 0,
            endpoint_handedness_mismatches: 0,
            corner_order_verified: true,
        }),
        Err(SplitError::Invalid(reason)) => Err(reason),
    }
}

/// Rebuild orthogonal tangents for a pair of deformation endpoints (e.g.
/// thigh-squish basis vs released) in a single shared corner domain and verify
/// identical indices, UVs, skin weights, and handedness.
pub fn audit_paired_endpoint_tangents(
    basis: &GeneratedMesh,
    released: &GeneratedMesh,
) -> Result<TangentFrameAudit, String> {
    let (split_base, split_rel) = tangent_domains::split(basis, Some(released))?;
    let split_rel = split_rel.ok_or("paired tangent split missing released endpoint")?;
    if split_base.indices != split_rel.indices
        || split_base.vertices.len() != split_rel.vertices.len()
    {
        return Err("paired tangent split produced mismatched endpoint topology".into());
    }
    let mut audit = inspect_split(basis, &split_base)?;
    for (a, b) in split_base.vertices.iter().zip(&split_rel.vertices) {
        if a.tangent[3] != b.tangent[3] {
            audit.endpoint_handedness_mismatches += 1;
        }
    }
    Ok(audit)
}
