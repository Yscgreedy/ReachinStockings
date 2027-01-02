//! Opt-in control faces for authored garment cells (#422).
//!
//! Source triangle ordinals and vertex IDs always refer to the *input* mesh.
//! The view does not rewrite its triangles, weld seam duplicates, infer charts
//! from positions, or invent control faces for conformal triangle-only meshes.

use crate::{GeneratedMesh, material_field::FaceDomain};
use glam::{DVec2, DVec3};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diagonal {
    Ac,
    Bd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlQuad {
    pub authored_quad: usize,
    /// Original authored order, independent of source triangle rotation.
    pub corners: [u32; 4],
    /// ABC, ACD for AC or ABD, BCD for BD.
    pub source_triangles: [usize; 2],
    pub diagonal: Diagonal,
    pub domain: FaceDomain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    InvalidCorners,
    /// No unique pair of oriented faces on an interior manifold diagonal.
    UnmatchedSplit,
    DomainBoundary,
    /// Folded, collapsed or nonfinite geometry or material coordinates.
    IrregularPatch,
    /// Multiple candidates claim a common source face. None wins by order.
    Overlap,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ControlMesh {
    pub quads: Vec<ControlQuad>,
    /// Unclaimed triangle ordinals, including caps, in source order.
    pub remaining_triangles: Vec<usize>,
    /// Authored quad ordinal and reason, in authored order.
    pub rejected: Vec<(usize, Rejection)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlError {
    IncompleteTriangle,
    DomainCount,
    InvalidSourceVertex { triangle: usize, vertex: u32 },
}

fn edge(i: u32, j: u32) -> [u32; 2] {
    [i.min(j), i.max(j)]
}

fn oriented([a, b, c]: [u32; 3], target: [u32; 3]) -> bool {
    [[a, b, c], [b, c, a], [c, a, b]].contains(&target)
}

// At the four corners the bilinear Jacobian is given by adjacent edges.
// Its signed projection is affine over the square, so strictly positive
// corner values exclude a fold in that projection throughout the cell.
pub(crate) fn regular(mesh: &GeneratedMesh, corners: [u32; 4]) -> bool {
    let verts = corners.map(|i| &mesh.vertices[i as usize]);
    let p = verts.map(|v| DVec3::from(v.position.map(f64::from)));
    let uv = verts.map(|v| DVec2::from(v.uv.map(f64::from)));
    let normal = (p[2] - p[0]).cross(p[3] - p[1]);
    let orientation = (uv[2] - uv[0]).perp_dot(uv[3] - uv[1]);
    (0..4).all(|i| {
        let next = (i + 1) % 4;
        let prev = (i + 3) % 4;
        let area = (p[next] - p[i]).cross(p[prev] - p[i]).dot(normal);
        let chart = (uv[next] - uv[i]).perp_dot(uv[prev] - uv[i]) * orientation;
        area.is_finite() && area > 0. && chart.is_finite() && chart > 0.
    })
}

/// The untrusted public ControlQuad is an ordinal/corner receipt, not proof.
/// Index and validate the immutable extraction mesh once. Both the public
/// extractor and sparse-field binding consume these same source candidates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QuadSource {
    corners: [u32; 4],
    source_triangles: [usize; 2],
    diagonal: Diagonal,
    regular: bool,
}

pub(crate) struct ControlSourceIndex {
    candidates: Vec<Result<QuadSource, Rejection>>,
    // MaterialField cannot see domain declarations for other source faces;
    // conservatively refuse a geometric overlap even if a different
    // extractor domain declaration could have removed one claimant.
    regular_claims: Vec<usize>,
}

impl ControlSourceIndex {
    pub(crate) fn new(mesh: &GeneratedMesh) -> Result<Self, ControlError> {
        let (tris, tail) = mesh.indices.as_chunks::<3>();
        if !tail.is_empty() {
            return Err(ControlError::IncompleteTriangle);
        }
        // Index only diagonals that could be requested. A third incidence makes
        // the edge ineligible even if two of its triangles look like a valid pair.
        let mut around = HashMap::<[u32; 2], Vec<usize>>::new();
        for &[a, b, c, d] in &mesh.quads {
            around.entry(edge(a, c)).or_default();
            around.entry(edge(b, d)).or_default();
        }
        for (triangle, &[a, b, c]) in tris.iter().enumerate() {
            for vertex in [a, b, c] {
                if vertex as usize >= mesh.vertices.len() {
                    return Err(ControlError::InvalidSourceVertex { triangle, vertex });
                }
            }
            for key in [edge(a, b), edge(b, c), edge(c, a)] {
                if let Some(ids) = around.get_mut(&key) {
                    ids.push(triangle);
                }
            }
        }
        let pair = |key, first, second| {
            let &[i, j] = around.get(&key)?.as_slice() else {
                return None;
            };
            [[i, j], [j, i]]
                .into_iter()
                .find(|&[x, y]| oriented(tris[x], first) && oriented(tris[y], second))
        };
        let candidate = |&corners: &[u32; 4]| {
            if corners
                .iter()
                .enumerate()
                .any(|(i, &v)| v as usize >= mesh.vertices.len() || corners[..i].contains(&v))
            {
                return Err(Rejection::InvalidCorners);
            }
            let [a, b, c, d] = corners;
            let ac = pair(edge(a, c), [a, b, c], [a, c, d]);
            let bd = pair(edge(b, d), [a, b, d], [b, c, d]);
            let (diagonal, source_triangles) = match (ac, bd) {
                (Some(ids), None) => (Diagonal::Ac, ids),
                (None, Some(ids)) => (Diagonal::Bd, ids),
                _ => return Err(Rejection::UnmatchedSplit),
            };
            Ok(QuadSource {
                corners,
                source_triangles,
                diagonal,
                regular: regular(mesh, corners),
            })
        };
        let candidates: Vec<_> = mesh.quads.iter().map(candidate).collect();
        let mut regular_claims = vec![0usize; tris.len()];
        for q in candidates.iter().flatten().filter(|q| q.regular) {
            for id in q.source_triangles {
                regular_claims[id] += 1;
            }
        }
        Ok(Self {
            candidates,
            regular_claims,
        })
    }

    /// Revalidate a receipt against the current immutable extraction mesh.
    /// The caller must separately check its supplied domain/chart identity.
    pub(crate) fn accepts(&self, receipt: &ControlQuad) -> bool {
        self.candidates
            .get(receipt.authored_quad)
            .and_then(|q| q.as_ref().ok())
            .is_some_and(|q| {
                q.regular
                    && q.corners == receipt.corners
                    && q.source_triangles == receipt.source_triangles
                    && q.diagonal == receipt.diagonal
                    && q.source_triangles.iter().all(|&i| self.regular_claims[i] == 1)
            })
    }
}

/// Extract only explicitly authored quads. Supply unwrapped vertex UVs and
/// one domain per source triangle, giving opposite banks of a seam distinct
/// vertex IDs or distinct domains. IDs are never matched modulo a period.
/// Invalid source indexing aborts the view; unsuitable candidates leave
/// their source faces available as triangles.
pub fn extract(mesh: &GeneratedMesh, domains: &[FaceDomain]) -> Result<ControlMesh, ControlError> {
    let (tris, tail) = mesh.indices.as_chunks::<3>();
    if !tail.is_empty() {
        return Err(ControlError::IncompleteTriangle);
    }
    if domains.len() != tris.len() {
        return Err(ControlError::DomainCount);
    }

    let index = ControlSourceIndex::new(mesh)?;
    let candidates = index
        .candidates
        .into_iter()
        .enumerate()
        .map(|(authored_quad, candidate)| {
            let q = candidate?;
            let [i, j] = q.source_triangles;
            let domain = domains[i];
            if domain != domains[j] {
                return Err(Rejection::DomainBoundary);
            }
            if !q.regular {
                return Err(Rejection::IrregularPatch);
            }
            Ok(ControlQuad {
                authored_quad,
                corners: q.corners,
                source_triangles: q.source_triangles,
                diagonal: q.diagonal,
                domain,
            })
        })
        .collect::<Vec<_>>();
    let mut claims = vec![0usize; tris.len()];
    for q in candidates.iter().flatten() {
        for id in q.source_triangles {
            claims[id] += 1;
        }
    }
    let mut used = vec![false; tris.len()];
    let mut quads = Vec::new();
    let mut rejected = Vec::new();
    for (id, candidate) in candidates.into_iter().enumerate() {
        match candidate {
            Err(reason) => rejected.push((id, reason)),
            Ok(q) if q.source_triangles.iter().any(|&i| claims[i] != 1) => {
                rejected.push((id, Rejection::Overlap))
            }
            Ok(q) => {
                for i in q.source_triangles {
                    used[i] = true;
                }
                quads.push(q);
            }
        }
    }
    let remaining_triangles = (0..tris.len()).filter(|&i| !used[i]).collect();
    Ok(ControlMesh {
        quads,
        remaining_triangles,
        rejected,
    })
}

mod audit;
mod builder;
mod eval;
#[cfg(test)]
mod tests;

pub use audit::{ControlMeshAudit, SeamViolation, audit_control_mesh};
pub use builder::{
    BuiltControlMesh, CHART_ANKLE, CHART_CALF, CHART_CUFF, CHART_FOOT, CHART_KNEE, CHART_SHAFT,
    CHART_WAIST, ControlBuildReport, ControlMeshConfig, ControlZone, FallbackEvent,
    FallbackReason, QuadQualityLimits, SeamPair, build_control_mesh,
    build_control_mesh_for_body, demote_anomalous_quads, validate_quad_quality,
};
pub use eval::{
    ControlStrainComparison, EvalError, QuadSample, ZoneStrainStats,
    compare_quad_vs_triangle_splits, control_vertex_metrics, eval_quad_q1,
    eval_quad_q1_at_uv, eval_triangle_strain, invert_quad_uv,
};
