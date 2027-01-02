//! Scoped `#119` toe-surface displacement guards for downstream
//! `#121` adaptive toe subdivision and audit verification. All dimensions are metres.

use super::geometry::{
    DistortionTracker, min_mesh_chords_distance, triangle_sample_skin_clearance,
};
use crate::{
    GeneratedMesh,
    conformal_clearance::{BodySurface, keeps_orientation, motion_may_hit},
    toe_contact::{
        MAX_AREA_RATIO, MIN_NORMAL_COS, MIN_PROJECTED_AREA_RATIO, area, canonical, point,
    },
};
use glam::DVec3;
use serde::Serialize;
use std::collections::BTreeSet;

/// Outcome of the scoped displacement checks. This is not a baseline certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToeDisplacementStatus {
    ChangedTrianglesPassed,
    NoChangedTriangles,
    Rejected,
}

/// Result of checking a candidate surface displacement (`old_mesh -> new_mesh`)
/// against a static body mesh and optional protected peak-chord segments.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToeDisplacementCheck {
    pub status: ToeDisplacementStatus,
    /// True only if changed triangles were checked and all requested guards passed.
    pub passed: bool,
    pub changed_triangles: usize,
    pub orientation_violations: usize,
    pub area_or_normal_violations: usize,
    pub skin_clearance_violations: usize,
    pub peak_chord_violations: usize,
    pub final_chord_violations: usize,
    pub self_intersection_violations: usize,
    pub blocked_vertices: Vec<u32>,
    pub blocked_triangles: Vec<usize>,
    /// Minimum over seven endpoint samples per changed triangle, an upper bound
    /// on the true unsigned surface minimum. Not used by the swept guard.
    /// Absent if no triangle moved.
    pub sampled_min_skin_clearance_m: Option<f64>,
    /// Numerical endpoint-distance estimate, not the swept chord guard's result.
    pub min_chord_clearance_m: Option<f64>,
    pub min_area_ratio: f64,
    pub max_area_ratio: f64,
    pub min_projected_area_ratio: f64,
    pub min_normal_cos: f64,
    pub rejection_reasons: Vec<String>,
}

impl ToeDisplacementCheck {
    pub const fn passes_displacement_guards(&self) -> bool {
        self.passed
    }
}

/// Reusable displacement validator wrapping `#119`'s synchronous swept-triangle skin
/// clearance guard, peak-chord separation guard, continuous normal projection
/// guard, endpoint area/normal distortion bounds, and final incident
/// self-intersection guard.
///
/// Use same-topology garment snapshots with *trusted* seam identity: numerically
/// coincident referenced vertices are treated as seam copies, not distinguished
/// as separate coincident layers. The body and chords must share the mesh frame.
/// Changed triangles are checked along synchronous linear displacement; the
/// self-intersection check is endpoint-only. Unchanged faces are not validated
/// against the body (baseline overlaps or degeneracy may still exist). Chords,
/// when supplied, also get an endpoint check against the whole garment.
///
/// Structurally invalid inputs return `Err`. A no-op reports no checked
/// displacement and never passes. Violations count blocked or unresolved
/// checks; neither a pass nor the sampled clearance certifies a complete mesh.
pub fn validate_toe_surface_displacement(
    old_mesh: &GeneratedMesh,
    new_mesh: &GeneratedMesh,
    body: &GeneratedMesh,
    peak_chords: &[[[f64; 3]; 2]],
    min_skin_clearance_m: f64,
    min_chord_clearance_m: f64,
) -> Result<ToeDisplacementCheck, String> {
    if !min_skin_clearance_m.is_finite() || min_skin_clearance_m < 0.0 {
        return Err("min_skin_clearance_m must be finite and non-negative".into());
    }
    if !min_chord_clearance_m.is_finite() || min_chord_clearance_m < 0.0 {
        return Err("min_chord_clearance_m must be finite and non-negative".into());
    }
    validate_mesh_domain(old_mesh, "old_mesh")?;
    validate_mesh_domain(new_mesh, "new_mesh")?;
    validate_mesh_domain(body, "body")?;
    if old_mesh.vertices.len() != new_mesh.vertices.len() || old_mesh.indices != new_mesh.indices {
        return Err("old_mesh and new_mesh topology mismatch".into());
    }
    if !body
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .any(|&ids| area(ids.map(|i| point(body, i))).length_squared() > 0.0)
    {
        return Err("body mesh has no non-degenerate triangles".into());
    }
    let mut bridges = Vec::with_capacity(peak_chords.len());
    for (idx, &[p, q]) in peak_chords.iter().enumerate() {
        let (a, b) = (DVec3::from(p), DVec3::from(q));
        if !a.is_finite() || !b.is_finite() {
            return Err(format!("peak_chords[{idx}] contains non-finite coordinates"));
        }
        bridges.push([a, b]);
    }

    let (mut a, mut b) = (old_mesh.clone(), new_mesh.clone());
    canonical_for_displacement(&mut a);
    canonical_for_displacement(&mut b);
    if a.indices != b.indices {
        return Err("seam connectivity mismatch between old_mesh and new_mesh".into());
    }

    let body_surface = BodySurface::new(body);
    let final_shell = BodySurface::new(&b);
    let mut distortion = DistortionTracker::new();
    let (mut orientation_violations, mut area_or_normal_violations) = (0usize, 0usize);
    let (mut skin_clearance_violations, mut peak_chord_violations) = (0usize, 0usize);
    let mut self_intersection_violations = 0usize;
    let mut blocked_vertices = BTreeSet::new();
    let mut blocked_triangles = Vec::new();
    let mut min_skin = f64::INFINITY;

    let canon_tris = b.indices.as_chunks::<3>().0;
    let orig_tris = new_mesh.indices.as_chunks::<3>().0;
    for (ordinal, (&canon_ids, &orig_ids)) in canon_tris.iter().zip(orig_tris.iter()).enumerate() {
        let tri = canon_ids.map(|i| point(&a, i));
        let end = canon_ids.map(|i| point(&b, i));
        if tri == end {
            continue;
        }
        let (n, new_n, n_len, new_n_len) = distortion.record(tri, end);
        let mut blocked = false;
        if !keeps_orientation(tri, end) {
            orientation_violations += 1;
            blocked = true;
        } else if new_n.dot(n) < MIN_PROJECTED_AREA_RATIO * n.length_squared()
            || new_n_len > MAX_AREA_RATIO * n_len
            || new_n.dot(n) < MIN_NORMAL_COS * new_n_len * n_len
        {
            area_or_normal_violations += 1;
            blocked = true;
        }
        if body_surface.blocks_triangle_motion(tri, end, min_skin_clearance_m) {
            skin_clearance_violations += 1;
            blocked = true;
        }
        if bridges
            .iter()
            .any(|&[p, q]| motion_may_hit(tri, end, &[p, q, q], min_chord_clearance_m))
        {
            peak_chord_violations += 1;
            blocked = true;
        }
        if final_shell.final_triangle_hit(ordinal, canon_ids, end) {
            self_intersection_violations += 1;
            blocked = true;
        }
        if blocked {
            blocked_triangles.push(ordinal);
            blocked_vertices.extend(orig_ids);
        }
        min_skin = min_skin.min(triangle_sample_skin_clearance(&body_surface, end));
    }

    let final_chord_violations = bridges
        .iter()
        .filter(|&&[p, q]| final_shell.blocks_step([p, q, p, q], min_chord_clearance_m))
        .count();
    let min_chord_obs =
        (!bridges.is_empty()).then(|| min_mesh_chords_distance(new_mesh, &bridges));

    let mut rejection_reasons = Vec::new();
    if orientation_violations > 0 {
        rejection_reasons.push(format!(
            "{orientation_violations} changed triangle(s) failed continuous normal orientation guard"
        ));
    }
    if area_or_normal_violations > 0 {
        rejection_reasons.push(format!(
            "{area_or_normal_violations} changed triangle(s) exceeded area/normal distortion bounds"
        ));
    }
    if skin_clearance_violations > 0 {
        rejection_reasons.push(format!(
            "{skin_clearance_violations} changed triangle(s) violated synchronous skin clearance ({:.4} mm)",
            min_skin_clearance_m * 1000.0
        ));
    }
    if peak_chord_violations > 0 {
        rejection_reasons.push(format!(
            "{peak_chord_violations} changed triangle(s) violated swept peak-chord clearance ({:.4} mm)",
            min_chord_clearance_m * 1000.0
        ));
    }
    if final_chord_violations > 0 {
        rejection_reasons.push(format!(
            "{final_chord_violations} protected peak chord(s) violated final-mesh clearance ({:.4} mm)",
            min_chord_clearance_m * 1000.0
        ));
    }
    if self_intersection_violations > 0 {
        rejection_reasons.push(format!(
            "{self_intersection_violations} changed triangle(s) triggered final incident/non-incident self-intersection"
        ));
    }

    let (min_area_ratio, max_area_ratio, min_projected_area_ratio, min_normal_cos) =
        distortion.finish();
    let status = if !rejection_reasons.is_empty() {
        ToeDisplacementStatus::Rejected
    } else if distortion.count == 0 {
        ToeDisplacementStatus::NoChangedTriangles
    } else {
        ToeDisplacementStatus::ChangedTrianglesPassed
    };
    Ok(ToeDisplacementCheck {
        status,
        passed: status == ToeDisplacementStatus::ChangedTrianglesPassed,
        changed_triangles: distortion.count,
        orientation_violations,
        area_or_normal_violations,
        skin_clearance_violations,
        peak_chord_violations,
        final_chord_violations,
        self_intersection_violations,
        blocked_vertices: blocked_vertices.into_iter().collect(),
        blocked_triangles,
        sampled_min_skin_clearance_m: min_skin.is_finite().then_some(min_skin),
        min_chord_clearance_m: min_chord_obs,
        min_area_ratio,
        max_area_ratio,
        min_projected_area_ratio,
        min_normal_cos,
        rejection_reasons,
    })
}

fn canonical_for_displacement(mesh: &mut GeneratedMesh) {
    // IEEE signed zeros denote the same Cartesian position. Normalize only
    // the validator's snapshots so production fit/output retain bit parity.
    for vertex in &mut mesh.vertices {
        for coordinate in &mut vertex.position {
            if *coordinate == 0.0 {
                *coordinate = 0.0;
            }
        }
    }
    canonical(mesh);
}

fn validate_mesh_domain(mesh: &GeneratedMesh, label: &str) -> Result<(), String> {
    if mesh.vertices.is_empty() || mesh.indices.is_empty() {
        return Err(format!("{label} must have non-empty vertices and indices"));
    }
    if !mesh.indices.len().is_multiple_of(3) {
        return Err(format!("{label} index buffer is not a multiple of 3"));
    }
    if mesh
        .vertices
        .iter()
        .any(|v| !v.position.iter().all(|c| c.is_finite()))
    {
        return Err(format!("{label} contains non-finite vertex positions"));
    }
    if mesh.indices.iter().any(|&i| i as usize >= mesh.vertices.len()) {
        return Err(format!("{label} contains out-of-bounds triangle index"));
    }
    Ok(())
}
