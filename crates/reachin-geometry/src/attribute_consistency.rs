//! Cross-resolution mesh attribute consistency checks for Issue #111.
//!
//! Verifies UV islands, mirror/wrap seams, material partitions, skin weights,
//! reference coordinates, strain transfer, endpoint parity, and posed stability
//! across subdivision, simplification, and deformation without modifying
//! generated geometry.

use std::collections::{BTreeMap, HashMap};

use glam::{DVec3, Vec2, Vec3};
use reachin_body::{
    Skeleton,
    pose::{MAX_JOINTS, evaluate_pose},
};
use reachin_core::{CutType, GarmentCutTemplate, PoseParams, StockingSilhouette, strain::Reference};

use crate::{
    FaceRetention, GarmentVertex, GeneratedMesh, LodSimplificationMap,
    skin_palette::{palette_mat4s, skin_point},
    render_subdivision::{LinearSubdivisionPlan, ReferenceTriangle},
    strain,
    style_topology::STYLE_WELD_TOLERANCE,
};

/// Explicit material/construction partition label on a garment face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialPartition {
    ToeBox,
    Heel,
    Foot,
    Ankle,
    Calf,
    Knee,
    Shaft,
    Welt,
    Waist,
}

/// Classify each LOD0 triangle using exact constructor provenance first
/// (`toe_cap_faces` -> `ToeBox`), then deterministic chart coordinates.
pub fn classify_lod0_faces(
    mesh: &GeneratedMesh,
    silhouette: &StockingSilhouette,
    toe_cap_faces: Option<&[bool]>,
) -> Vec<MaterialPartition> {
    let [_, s_end] = silhouette.coverage_bounds();
    let has_welt = silhouette.has_welt();
    let is_pantyhose = silhouette.cut_type == CutType::Pantyhose;
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .map(|(fi, tri)| {
            if toe_cap_faces
                .and_then(|mask| mask.get(fi))
                .copied()
                .unwrap_or(false)
            {
                return MaterialPartition::ToeBox;
            }
            let verts = tri.map(|i| &mesh.vertices[i as usize]);
            let mean_s = (verts[0].s_param + verts[1].s_param + verts[2].s_param) / 3.0;
            let mean_u = verts
                .iter()
                .map(|v| {
                    let u = v.uv[0].rem_euclid(1.0);
                    let ang = u * std::f32::consts::TAU;
                    ang.sin()
                })
                .sum::<f32>()
                .atan2(
                    verts
                        .iter()
                        .map(|v| (v.uv[0].rem_euclid(1.0) * std::f32::consts::TAU).cos())
                        .sum::<f32>(),
                )
                .rem_euclid(std::f32::consts::TAU)
                / std::f32::consts::TAU;

            if has_welt && mean_s >= (s_end - 0.045).max(0.0) {
                MaterialPartition::Welt
            } else if is_pantyhose && mean_s >= 0.835 {
                MaterialPartition::Waist
            } else if (0.02..=0.11).contains(&mean_s) && (0.34..=0.66).contains(&mean_u) {
                MaterialPartition::Heel
            } else if mean_s < 0.14 {
                MaterialPartition::Foot
            } else if mean_s < 0.28 {
                MaterialPartition::Ankle
            } else if mean_s < 0.44 {
                MaterialPartition::Calf
            } else if mean_s < 0.58 {
                MaterialPartition::Knee
            } else {
                MaterialPartition::Shaft
            }
        })
        .collect()
}

/// Transfer LOD0 material partitions exactly onto a subdivided mesh using
/// `LinearSubdivisionPlan::reference_triangles`.
pub fn transfer_partitions_subdivision(
    lod0_partitions: &[MaterialPartition],
    plan: &LinearSubdivisionPlan,
) -> Result<Vec<MaterialPartition>, String> {
    transfer_partitions_refinement(lod0_partitions, plan.reference_triangles())
}

/// Transfer LOD0 material partitions exactly onto any dyadic refinement using
/// its `ReferenceTriangle` slice.
pub fn transfer_partitions_refinement(
    lod0_partitions: &[MaterialPartition],
    references: &[ReferenceTriangle],
) -> Result<Vec<MaterialPartition>, String> {
    let mut out = Vec::with_capacity(references.len());
    for reference in references {
        let part = lod0_partitions
            .get(reference.source_triangle as usize)
            .copied()
            .ok_or_else(|| {
                format!(
                    "subdivision reference source triangle {} out of bounds",
                    reference.source_triangle
                )
            })?;
        out.push(part);
    }
    Ok(out)
}

/// Transfer LOD0 material partitions onto a simplified LOD using exact face
/// retention provenance. Replaced triangles explicitly report `None` instead
/// of guessing a partition from spatial proximity.
pub fn transfer_partitions_simplification(
    lod0_partitions: &[MaterialPartition],
    map: &LodSimplificationMap,
) -> Result<Vec<Option<MaterialPartition>>, String> {
    let mut out = Vec::with_capacity(map.output_face_origin.len());
    for origin in &map.output_face_origin {
        match origin {
            Some(lod0_tri) => {
                let part = lod0_partitions.get(*lod0_tri as usize).copied().ok_or_else(|| {
                    format!("simplification origin triangle {lod0_tri} out of bounds")
                })?;
                out.push(Some(part));
            }
            None => out.push(None),
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkinAudit {
    pub vertex_count: usize,
    pub invalid_weight_vertices: usize,
    pub out_of_range_joint_vertices: usize,
    pub duplicate_joint_vertices: usize,
    pub max_weight_sum_error: f32,
    pub seam_groups_checked: usize,
    pub max_seam_skin_delta: f32,
}

impl SkinAudit {
    pub fn is_valid(&self) -> bool {
        self.invalid_weight_vertices == 0
            && self.out_of_range_joint_vertices == 0
            && self.duplicate_joint_vertices == 0
            && self.max_weight_sum_error <= 1e-4
            && self.max_seam_skin_delta <= 1e-4
    }
}

fn canonical_skin(v: &GarmentVertex) -> BTreeMap<u16, f32> {
    let mut map = BTreeMap::new();
    for (&joint, &weight) in v.joints.iter().zip(&v.weights) {
        if weight > 0.0 {
            *map.entry(joint).or_insert(0.0) += weight;
        }
    }
    map
}

fn skin_delta(a: &GarmentVertex, b: &GarmentVertex) -> f32 {
    let ma = canonical_skin(a);
    let mb = canonical_skin(b);
    let mut max_diff = 0.0_f32;
    for (&joint, &wa) in &ma {
        let wb = mb.get(&joint).copied().unwrap_or(0.0);
        max_diff = max_diff.max((wa - wb).abs());
    }
    for (&joint, &wb) in &mb {
        if !ma.contains_key(&joint) {
            max_diff = max_diff.max(wb.abs());
        }
    }
    max_diff
}

fn weld_key(pos: [f32; 3]) -> [i64; 3] {
    pos.map(|x| (f64::from(x) / f64::from(STYLE_WELD_TOLERANCE)).round() as i64)
}

/// Audit all skinning joint indices, weights, normalization, duplicate active
/// joints, and consistency across coincident seam vertices.
pub fn audit_skin_weights(mesh: &GeneratedMesh) -> SkinAudit {
    let mut invalid_weight_vertices = 0usize;
    let mut out_of_range_joint_vertices = 0usize;
    let mut duplicate_joint_vertices = 0usize;
    let mut max_weight_sum_error = 0.0_f32;
    let mut groups: HashMap<[i64; 3], Vec<usize>> = HashMap::new();

    for (vi, v) in mesh.vertices.iter().enumerate() {
        let mut sum = 0.0_f64;
        let mut bad_weight = false;
        let mut bad_joint = false;
        let mut dup_joint = false;
        let mut active_joints = [u16::MAX; 4];
        let mut active_count = 0usize;

        for (&joint, &weight) in v.joints.iter().zip(&v.weights) {
            if !weight.is_finite() || weight < 0.0 {
                bad_weight = true;
            } else {
                sum += f64::from(weight);
            }
            if usize::from(joint) >= MAX_JOINTS && weight > 0.0 {
                bad_joint = true;
            }
            if weight > 0.0 {
                if active_joints[..active_count].contains(&joint) {
                    dup_joint = true;
                } else {
                    active_joints[active_count] = joint;
                    active_count += 1;
                }
            }
        }
        let err = (sum - 1.0).abs() as f32;
        if err > max_weight_sum_error {
            max_weight_sum_error = err;
        }
        if bad_weight || !err.is_finite() || err > 1e-4 {
            invalid_weight_vertices += 1;
        }
        if bad_joint {
            out_of_range_joint_vertices += 1;
        }
        if dup_joint {
            duplicate_joint_vertices += 1;
        }
        if v.position.iter().all(|x| x.is_finite()) {
            groups.entry(weld_key(v.position)).or_default().push(vi);
        }
    }

    let mut seam_groups_checked = 0usize;
    let mut max_seam_skin_delta = 0.0_f32;
    for members in groups.values() {
        if members.len() < 2 {
            continue;
        }
        seam_groups_checked += 1;
        let first = &mesh.vertices[members[0]];
        for &idx in &members[1..] {
            max_seam_skin_delta = max_seam_skin_delta.max(skin_delta(first, &mesh.vertices[idx]));
        }
    }

    SkinAudit {
        vertex_count: mesh.vertices.len(),
        invalid_weight_vertices,
        out_of_range_joint_vertices,
        duplicate_joint_vertices,
        max_weight_sum_error,
        seam_groups_checked,
        max_seam_skin_delta,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeamAudit {
    pub seam_pair_count: usize,
    pub max_seam_gap_mm: f32,
    pub welded_uv_violations: usize,
}

impl SeamAudit {
    pub fn is_valid(&self, max_gap_mm: f32) -> bool {
        self.welded_uv_violations == 0 && self.max_seam_gap_mm <= max_gap_mm
    }
}

/// Discover coincident rest-state UV seam pairs and measure their separation
/// on `current` while verifying distinct UV islands remain un-welded.
pub fn audit_seams(rest: &GeneratedMesh, current: &GeneratedMesh) -> Result<SeamAudit, String> {
    if rest.vertices.len() != current.vertices.len() {
        return Err("seam audit requires matching rest and current vertex counts".into());
    }
    let mut groups: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (vi, v) in rest.vertices.iter().enumerate() {
        if v.position.iter().all(|x| x.is_finite()) {
            groups.entry(weld_key(v.position)).or_default().push(vi);
        }
    }
    let mut seam_pair_count = 0usize;
    let mut max_seam_gap_mm = 0.0_f32;
    let mut welded_uv_violations = 0usize;
    for members in groups.values() {
        if members.len() < 2 {
            continue;
        }
        let first = members[0];
        for &other in &members[1..] {
            let uv_a = rest.vertices[first].uv;
            let uv_b = rest.vertices[other].uv;
            let du = (uv_a[0] - uv_b[0]).abs();
            let dv = (uv_a[1] - uv_b[1]).abs();
            if du > 1e-4 || dv > 1e-4 {
                seam_pair_count += 1;
                let pa = Vec3::from_array(current.vertices[first].position);
                let pb = Vec3::from_array(current.vertices[other].position);
                max_seam_gap_mm = max_seam_gap_mm.max(pa.distance(pb) * 1000.0);
                let cur_uv_a = current.vertices[first].uv;
                let cur_uv_b = current.vertices[other].uv;
                if (cur_uv_a[0] - cur_uv_b[0]).abs() <= 1e-5
                    && (cur_uv_a[1] - cur_uv_b[1]).abs() <= 1e-5
                {
                    welded_uv_violations += 1;
                }
            }
        }
    }
    Ok(SeamAudit {
        seam_pair_count,
        max_seam_gap_mm,
        welded_uv_violations,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct StrainTransferAudit {
    pub vertices_checked: usize,
    pub triangles_checked: usize,
    pub max_stretch_diff: f32,
    pub max_s_param_diff: f32,
    pub max_hoop_diff: f32,
    pub max_axial_diff: f32,
    pub max_shear_diff: f32,
    pub max_area_diff: f32,
}

/// Verify that linear dyadic subdivision preserves reference coordinates
/// (`s_param`), scalar `stretch`, and per-triangle directional strain tensors
/// (`hoop`, `axial`, `shear`, `area`) against each child's parent triangle.
pub fn audit_subdivision_strain(
    coarse: &GeneratedMesh,
    refined: &GeneratedMesh,
    plan: &LinearSubdivisionPlan,
    reference: Reference,
) -> Result<StrainTransferAudit, String> {
    audit_refinement_strain(
        coarse,
        refined,
        plan.reference_triangles(),
        plan.denominator(),
        reference,
    )
}

/// Verify that a dyadic refinement (uniform or adaptive) preserves reference
/// coordinates (`s_param`), scalar `stretch`, and per-triangle directional
/// strain tensors (`hoop`, `axial`, `shear`, `area`) against each child's
/// parent triangle.
pub fn audit_refinement_strain(
    coarse: &GeneratedMesh,
    refined: &GeneratedMesh,
    references: &[ReferenceTriangle],
    denominator: u8,
    reference: Reference,
) -> Result<StrainTransferAudit, String> {
    let denom = f64::from(denominator);
    if denominator == 0 {
        return Err("refinement strain audit denominator must be positive".into());
    }
    let coarse_tris = coarse.indices.as_chunks::<3>().0;
    let refined_tris = refined.indices.as_chunks::<3>().0;
    if refined_tris.len() != references.len() {
        return Err("subdivision strain audit triangle count mismatch".into());
    }
    let mut max_stretch_diff = 0.0_f32;
    let mut max_s_param_diff = 0.0_f32;
    let mut max_hoop_diff = 0.0_f32;
    let mut max_axial_diff = 0.0_f32;
    let mut max_shear_diff = 0.0_f32;
    let mut max_area_diff = 0.0_f32;
    let mut triangles_checked = 0usize;

    for (child_ids, ref_tri) in refined_tris.iter().zip(references) {
        let parent_ids = coarse_tris
            .get(ref_tri.source_triangle as usize)
            .ok_or("subdivision strain audit parent triangle out of bounds")?;
        let parent_v = parent_ids.map(|i| &coarse.vertices[i as usize]);
        let child_v = child_ids.map(|i| &refined.vertices[i as usize]);
        for (corner, bary) in ref_tri.corners.iter().enumerate() {
            let w = bary.map(|b| f64::from(b) / denom);
            let expected_stretch = (f64::from(parent_v[0].stretch) * w[0]
                + f64::from(parent_v[1].stretch) * w[1]
                + f64::from(parent_v[2].stretch) * w[2]) as f32;
            let expected_s = (f64::from(parent_v[0].s_param) * w[0]
                + f64::from(parent_v[1].s_param) * w[1]
                + f64::from(parent_v[2].s_param) * w[2]) as f32;
            max_stretch_diff = max_stretch_diff.max((child_v[corner].stretch - expected_stretch).abs());
            max_s_param_diff = max_s_param_diff.max((child_v[corner].s_param - expected_s).abs());
        }
        let p_strain = strain::triangle(
            parent_v.map(|v| Vec3::from_array(v.position)),
            parent_v.map(|v| Vec2::from_array(v.uv)),
            reference,
        );
        let c_strain = strain::triangle(
            child_v.map(|v| Vec3::from_array(v.position)),
            child_v.map(|v| Vec2::from_array(v.uv)),
            reference,
        );
        if let (Some(ps), Some(cs)) = (p_strain, c_strain) {
            triangles_checked += 1;
            max_hoop_diff = max_hoop_diff.max((cs.hoop - ps.hoop).abs());
            max_axial_diff = max_axial_diff.max((cs.axial - ps.axial).abs());
            max_shear_diff = max_shear_diff.max((cs.shear - ps.shear).abs());
            max_area_diff = max_area_diff.max((cs.area - ps.area).abs());
        }
    }

    Ok(StrainTransferAudit {
        vertices_checked: refined.vertices.len(),
        triangles_checked,
        max_stretch_diff,
        max_s_param_diff,
        max_hoop_diff,
        max_axial_diff,
        max_shear_diff,
        max_area_diff,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdaptiveQualityAudit {
    pub refined_triangles: usize,
    pub refined_vertices: usize,
    pub nonmanifold_edges: usize,
    pub t_junction_count: usize,
    pub sliver_triangles: usize,
    pub flipped_or_collapsed_faces: usize,
    pub min_angle_deg: f64,
    pub coarse_min_angle_deg: f64,
    pub max_aspect_ratio: f64,
    pub coarse_max_aspect_ratio: f64,
}

impl AdaptiveQualityAudit {
    pub fn is_valid(&self) -> bool {
        self.t_junction_count == 0
            && self.nonmanifold_edges == 0
            && self.flipped_or_collapsed_faces == 0
            && self.sliver_triangles == 0
    }
}

fn triangle_metrics(p: [DVec3; 3]) -> Option<(DVec3, f64, f64)> {
    let e0 = p[1] - p[0];
    let e1 = p[2] - p[1];
    let e2 = p[0] - p[2];
    let cross = e0.cross(-e2);
    let area2 = cross.length();
    if !area2.is_finite() || area2 <= 0.0 {
        return None;
    }
    let l0 = e0.length();
    let l1 = e1.length();
    let l2 = e2.length();
    if l0 <= 0.0 || l1 <= 0.0 || l2 <= 0.0 {
        return None;
    }
    let angle = |a: DVec3, b: DVec3| {
        let denom = a.length() * b.length();
        if denom <= 0.0 {
            0.0
        } else {
            (a.dot(b) / denom).clamp(-1.0, 1.0).acos().to_degrees()
        }
    };
    let a0 = angle(e0, -e2);
    let a1 = angle(e1, -e0);
    let a2 = angle(e2, -e1);
    let min_angle_deg = a0.min(a1).min(a2);
    let max_len = l0.max(l1).max(l2);
    let aspect_ratio = (max_len * max_len) / area2;
    Some((cross, min_angle_deg, aspect_ratio))
}

/// Audit a refined mesh for non-manifold welded edges, T-junctions, sliver
/// triangles, flipped/collapsed faces, and triangle angle/aspect statistics
/// relative to `coarse`.
pub fn audit_adaptive_mesh_quality(
    coarse: &GeneratedMesh,
    refined: &GeneratedMesh,
    references: &[ReferenceTriangle],
) -> Result<AdaptiveQualityAudit, String> {
    if !coarse.indices.len().is_multiple_of(3) || !refined.indices.len().is_multiple_of(3) {
        return Err("adaptive quality audit requires triangle index buffers".into());
    }
    let coarse_tris = coarse.indices.as_chunks::<3>().0;
    let refined_tris = refined.indices.as_chunks::<3>().0;
    if refined_tris.len() != references.len() {
        return Err("adaptive quality audit reference count mismatch".into());
    }

    for (label, mesh) in [("coarse", coarse), ("refined", refined)] {
        if mesh.indices.iter().any(|&i| i as usize >= mesh.vertices.len()) {
            return Err(format!("adaptive quality audit {label} vertex index out of bounds"));
        }
    }

    // Weld refined vertices in the physical position domain (STYLE_WELD_TOLERANCE).
    let mut welded_pos: Vec<DVec3> = Vec::new();
    let mut weld_cells: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    let mut remap: Vec<Option<usize>> = vec![None; refined.vertices.len()];
    let weld_eps = f64::from(STYLE_WELD_TOLERANCE);
    let weld_eps2 = weld_eps * weld_eps;
    let weld_coord = |x: f64| (x / weld_eps).floor() as i64;

    for &vi in refined_tris.iter().flatten() {
        let i = vi as usize;
        if remap[i].is_some() {
            continue;
        }
        let Some(v) = refined.vertices.get(i) else {
            continue;
        };
        let p = DVec3::from(v.position.map(f64::from));
        if !p.is_finite() {
            continue;
        }
        let (cx, cy, cz) = (weld_coord(p.x), weld_coord(p.y), weld_coord(p.z));
        let mut found: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let (Some(ix), Some(iy), Some(iz)) =
                        (cx.checked_add(dx), cy.checked_add(dy), cz.checked_add(dz))
                    else {
                        continue;
                    };
                    if let Some(bucket) = weld_cells.get(&(ix, iy, iz)) {
                        for &pid in bucket {
                            if welded_pos[pid].distance_squared(p) <= weld_eps2 {
                                found = Some(found.map_or(pid, |old| old.min(pid)));
                            }
                        }
                    }
                }
            }
        }
        let id = found.unwrap_or_else(|| {
            let id = welded_pos.len();
            welded_pos.push(p);
            weld_cells.entry((cx, cy, cz)).or_default().push(id);
            id
        });
        remap[i] = Some(id);
    }

    // Welded physical edge incidence.
    let mut edge_incidence: HashMap<(usize, usize), usize> = HashMap::new();
    for tri in refined_tris {
        let [Some(a), Some(b), Some(c)] = tri.map(|vi| remap.get(vi as usize).copied().flatten())
        else {
            continue;
        };
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u == v {
                continue;
            }
            let key = (u.min(v), u.max(v));
            *edge_incidence.entry(key).or_insert(0) += 1;
        }
    }
    let nonmanifold_edges = edge_incidence.values().filter(|&&c| c > 2).count();
    let mut boundary_vertices: std::collections::HashSet<usize> =
        std::collections::HashSet::new();
    for (&(u, v), &count) in &edge_incidence {
        if count == 1 {
            boundary_vertices.insert(u);
            boundary_vertices.insert(v);
        }
    }

    // T-junction detection via 1 cm spatial vertex grid on open boundary edges
    // only: a real T-junction always sits on an unsplit edge (incidence == 1)
    // with the hanging vertex incident to the split sub-edges (also == 1).
    const T_JUNCTION_EPS: f64 = 1e-5;
    const T_JUNCTION_EPS2: f64 = T_JUNCTION_EPS * T_JUNCTION_EPS;
    const GRID_CELL: f64 = 0.01;
    let grid_coord = |x: f64| (x / GRID_CELL).floor() as i64;
    let mut vertex_grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for &vid in &boundary_vertices {
        let p = welded_pos[vid];
        vertex_grid
            .entry((grid_coord(p.x), grid_coord(p.y), grid_coord(p.z)))
            .or_default()
            .push(vid);
    }
    let mut t_junction_count = 0usize;
    let mut seen_cells: Vec<(i64, i64, i64)> = Vec::new();
    for (&(u, v), &count) in &edge_incidence {
        if count != 1 {
            continue;
        }
        let a = welded_pos[u];
        let b = welded_pos[v];
        let ab = b - a;
        let len_sq = ab.length_squared();
        if !len_sq.is_finite() || len_sq <= T_JUNCTION_EPS2 {
            continue;
        }
        let steps = (len_sq.sqrt() / GRID_CELL).ceil() as usize;
        let is_hanging = |w: usize| {
            if w == u || w == v {
                return false;
            }
            let q = welded_pos[w];
            let t = (q - a).dot(ab) / len_sq;
            t > 1e-4 && t < 1.0 - 1e-4
                && q.distance_squared(a + ab * t) < T_JUNCTION_EPS2
        };
        // A sparse/very long edge may span billions of cells. Scan only the
        // actual boundary vertices when that is cheaper than visiting cells.
        if steps > vertex_grid.len().min(4_096) {
            t_junction_count += boundary_vertices.iter().copied().filter(|&w| is_hanging(w)).count();
            continue;
        }
        seen_cells.clear();
        for s in 0..=steps {
            let t = s as f64 / steps.max(1) as f64;
            let p = a + ab * t;
            let (cx, cy, cz) = (grid_coord(p.x), grid_coord(p.y), grid_coord(p.z));
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let (Some(ix), Some(iy), Some(iz)) =
                            (cx.checked_add(dx), cy.checked_add(dy), cz.checked_add(dz))
                        {
                            seen_cells.push((ix, iy, iz));
                        }
                    }
                }
            }
        }
        seen_cells.sort_unstable();
        seen_cells.dedup();
        for cell in &seen_cells {
            let Some(bucket) = vertex_grid.get(cell) else {
                continue;
            };
            t_junction_count += bucket.iter().copied().filter(|&w| is_hanging(w)).count();
        }
    }

    // Coarse triangle metrics.
    let mut coarse_min_angle = f64::INFINITY;
    let mut coarse_max_aspect = 0.0_f64;
    let mut coarse_metrics: Vec<Option<(DVec3, f64, f64)>> = Vec::with_capacity(coarse_tris.len());
    for tri in coarse_tris {
        let pos = tri.map(|vi| DVec3::from(coarse.vertices[vi as usize].position.map(f64::from)));
        let m = triangle_metrics(pos);
        if let Some((_, ang, ar)) = m {
            coarse_min_angle = coarse_min_angle.min(ang);
            coarse_max_aspect = coarse_max_aspect.max(ar);
        }
        coarse_metrics.push(m);
    }

    // Child triangle metrics, flips, and slivers.
    let mut min_angle = f64::INFINITY;
    let mut max_aspect = 0.0_f64;
    let mut flipped_or_collapsed_faces = 0usize;
    let mut sliver_triangles = 0usize;
    for (tri, ref_tri) in refined_tris.iter().zip(references) {
        let parent_idx = ref_tri.source_triangle as usize;
        let parent = *coarse_metrics
            .get(parent_idx)
            .ok_or("adaptive quality audit parent triangle out of bounds")?;
        let pos = tri.map(|vi| {
            refined
                .vertices
                .get(vi as usize)
                .map(|v| DVec3::from(v.position.map(f64::from)))
                .unwrap_or(DVec3::NAN)
        });
        let Some((child_cross, child_ang, child_ar)) = triangle_metrics(pos) else {
            flipped_or_collapsed_faces += 1;
            continue;
        };
        min_angle = min_angle.min(child_ang);
        max_aspect = max_aspect.max(child_ar);
        if let Some((parent_cross, parent_ang, _)) = parent {
            if parent_cross.dot(child_cross) <= 0.0 {
                flipped_or_collapsed_faces += 1;
            }
            if parent_ang >= 15.0 && child_ang < 5.0 {
                sliver_triangles += 1;
            }
        }
    }

    Ok(AdaptiveQualityAudit {
        refined_triangles: refined_tris.len(),
        refined_vertices: refined.vertices.len(),
        nonmanifold_edges,
        t_junction_count,
        sliver_triangles,
        flipped_or_collapsed_faces,
        min_angle_deg: if min_angle.is_finite() { min_angle } else { 0.0 },
        coarse_min_angle_deg: if coarse_min_angle.is_finite() {
            coarse_min_angle
        } else {
            0.0
        },
        max_aspect_ratio: max_aspect,
        coarse_max_aspect_ratio: coarse_max_aspect,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimplificationRetentionAudit {
    pub retained_faces: usize,
    pub lost_replaced_faces: usize,
    pub lost_collapsed_faces: usize,
    pub attribute_mismatches: usize,
    pub max_retained_position_drift_mm: f32,
    pub max_retained_strain_diff: f32,
}

impl SimplificationRetentionAudit {
    pub fn is_valid(&self) -> bool {
        self.attribute_mismatches == 0
    }
}

/// Verify that every face retained across conformal LOD simplification keeps
/// exact `uv`, `s_param`, `stretch`, `joints`, and `weights` on all 3 ordered
/// corners, and report lost/replaced counts explicitly.
pub fn audit_simplification_retention(
    lod0: &GeneratedMesh,
    simplified: &GeneratedMesh,
    map: &LodSimplificationMap,
    reference: Option<Reference>,
) -> Result<SimplificationRetentionAudit, String> {
    let src_tris = lod0.indices.as_chunks::<3>().0;
    let dst_tris = simplified.indices.as_chunks::<3>().0;
    if map.face_retentions.len() != src_tris.len() {
        return Err("simplification retention count does not match LOD0 triangles".into());
    }
    let mut retained_faces = 0usize;
    let mut lost_replaced_faces = 0usize;
    let mut lost_collapsed_faces = 0usize;
    let mut attribute_mismatches = 0usize;
    let mut max_retained_position_drift_mm = 0.0_f32;
    let mut max_retained_strain_diff = 0.0_f32;

    for (src_idx, fate) in map.face_retentions.iter().enumerate() {
        match *fate {
            FaceRetention::LostCollapsed => lost_collapsed_faces += 1,
            FaceRetention::LostReplaced => lost_replaced_faces += 1,
            FaceRetention::Retained { output_triangle } => {
                retained_faces += 1;
                let dst = dst_tris
                    .get(output_triangle as usize)
                    .ok_or("retained output triangle out of bounds")?;
                let src = &src_tris[src_idx];
                let src_v = src.map(|i| &lod0.vertices[i as usize]);
                let dst_v = dst.map(|i| &simplified.vertices[i as usize]);
                for (a, b) in src_v.iter().zip(&dst_v) {
                    if a.uv != b.uv
                        || a.s_param != b.s_param
                        || a.stretch != b.stretch
                        || a.joints != b.joints
                        || a.weights != b.weights
                    {
                        attribute_mismatches += 1;
                    }
                    let drift = Vec3::from_array(a.position).distance(Vec3::from_array(b.position)) * 1000.0;
                    max_retained_position_drift_mm = max_retained_position_drift_mm.max(drift);
                }
                if let Some(reference) = reference
                    && let (Some(sa), Some(sb)) = (
                        strain::triangle(
                            src_v.map(|v| Vec3::from_array(v.position)),
                            src_v.map(|v| Vec2::from_array(v.uv)),
                            reference,
                        ),
                        strain::triangle(
                            dst_v.map(|v| Vec3::from_array(v.position)),
                            dst_v.map(|v| Vec2::from_array(v.uv)),
                            reference,
                        ),
                    )
                {
                    max_retained_strain_diff = max_retained_strain_diff
                        .max((sa.hoop - sb.hoop).abs())
                        .max((sa.axial - sb.axial).abs())
                        .max((sa.shear - sb.shear).abs())
                        .max((sa.area - sb.area).abs());
                }
            }
        }
    }

    Ok(SimplificationRetentionAudit {
        retained_faces,
        lost_replaced_faces,
        lost_collapsed_faces,
        attribute_mismatches,
        max_retained_position_drift_mm,
        max_retained_strain_diff,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct EndpointParityAudit {
    pub index_match: bool,
    pub vertex_count_match: bool,
    pub uv_mismatches: usize,
    pub skin_mismatches: usize,
    pub s_param_mismatches: usize,
    pub max_position_delta_mm: f32,
}

impl EndpointParityAudit {
    pub fn is_valid(&self) -> bool {
        self.index_match
            && self.vertex_count_match
            && self.uv_mismatches == 0
            && self.skin_mismatches == 0
            && self.s_param_mismatches == 0
    }
}

/// Verify that two deformation endpoints (e.g. thigh-squish basis vs released)
/// share bit-identical indices, UVs, skin weights, and `s_param`.
pub fn audit_endpoint_parity(basis: &GeneratedMesh, released: &GeneratedMesh) -> EndpointParityAudit {
    let index_match = basis.indices == released.indices;
    let vertex_count_match = basis.vertices.len() == released.vertices.len();
    let mut uv_mismatches = 0usize;
    let mut skin_mismatches = 0usize;
    let mut s_param_mismatches = 0usize;
    let mut max_position_delta_mm = 0.0_f32;
    for (a, b) in basis.vertices.iter().zip(&released.vertices) {
        if a.uv.map(f32::to_bits) != b.uv.map(f32::to_bits) {
            uv_mismatches += 1;
        }
        if a.joints != b.joints || a.weights.map(f32::to_bits) != b.weights.map(f32::to_bits) {
            skin_mismatches += 1;
        }
        if a.s_param.to_bits() != b.s_param.to_bits() {
            s_param_mismatches += 1;
        }
        let delta = Vec3::from_array(a.position).distance(Vec3::from_array(b.position)) * 1000.0;
        max_position_delta_mm = max_position_delta_mm.max(delta);
    }
    EndpointParityAudit {
        index_match,
        vertex_count_match,
        uv_mismatches,
        skin_mismatches,
        s_param_mismatches,
        max_position_delta_mm,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PoseAudit {
    pub seam_audit: SeamAudit,
    pub skin_audit: SkinAudit,
    pub invalid_normals: usize,
    pub collapsed_or_nonfinite_faces: usize,
}

impl PoseAudit {
    pub fn is_valid(&self, max_seam_crack_mm: f32) -> bool {
        self.seam_audit.is_valid(max_seam_crack_mm)
            && self.skin_audit.is_valid()
            && self.invalid_normals == 0
            && self.collapsed_or_nonfinite_faces == 0
    }
}

/// Skin `rest` using `evaluate_pose`, recompute welded smooth normals, and
/// audit seam integrity, normal validity, skin weights, and face degeneration.
/// This area-magnitude check does not certify winding through a rotating pose.
pub fn audit_posed_mesh(
    rest: &GeneratedMesh,
    skeleton: &Skeleton,
    pose: &PoseParams,
) -> Result<PoseAudit, String> {
    let palette = palette_mat4s(&evaluate_pose(skeleton, pose, 0.0));
    let mut posed = rest.clone();
    for v in &mut posed.vertices {
        v.position = skin_point(Vec3::from_array(v.position), &v.joints, &v.weights, &palette).to_array();
    }
    crate::mesh_types::recompute_smooth_normals(&mut posed);

    let seam_audit = audit_seams(rest, &posed)?;
    let skin_audit = audit_skin_weights(rest);
    let invalid_normals = posed
        .vertices
        .iter()
        .filter(|v| {
            let n = Vec3::from_array(v.normal);
            !n.is_finite() || (n.length() - 1.0).abs() > 1e-3
        })
        .count();
    let collapsed_or_nonfinite_faces = posed
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(rest.indices.as_chunks::<3>().0)
        .filter(|(tri, rest_tri)| {
            let [ra, rb, rc] = rest_tri.map(|i| Vec3::from_array(rest.vertices[i as usize].position));
            let rest_area = (rb - ra).cross(rc - ra);
            let [a, b, c] = tri.map(|i| Vec3::from_array(posed.vertices[i as usize].position));
            let area = (b - a).cross(c - a);
            !area.is_finite()
                || area.length_squared() == 0.0
                || (rest_area.length_squared() > 1e-18 && area.length_squared() <= 1e-18)
        })
        .count();

    Ok(PoseAudit {
        seam_audit,
        skin_audit,
        invalid_normals,
        collapsed_or_nonfinite_faces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        generate_stocking_assets_with_provenance,
        render_subdivision::SubdivisionLimits,
    };
    use reachin_body::BodySource;
    use reachin_core::{BuiltinMannequin, PosePreset, Recipe};

    fn assert_same_mesh(a: &GeneratedMesh, b: &GeneratedMesh) {
        assert_eq!(a.indices, b.indices);
        assert_eq!(a.quads, b.quads);
        assert_eq!(
            bytemuck::cast_slice::<GarmentVertex, u8>(&a.vertices),
            bytemuck::cast_slice::<GarmentVertex, u8>(&b.vertices),
        );
    }

    #[test]
    fn cross_resolution_consistency_across_mannequins_cuts_and_poses() {
        let reference = Reference {
            metres: [0.032, 0.064],
            frequency: [32.0, 64.0],
        };
        for mannequin in BuiltinMannequin::ALL {
            let body = BodySource::Bundled(mannequin).load().unwrap();
            let skeleton = body.skeleton();
            for (cut, open_toe) in [
                (CutType::Pantyhose, false),
                (CutType::ThighHigh, false),
                (CutType::ThighHigh, true),
                (CutType::KneeHigh, false),
            ] {
                let mut recipe = Recipe::default();
                recipe.pose.mannequin = mannequin;
                recipe.silhouette.cut_type = cut;
                recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
                recipe.silhouette.open_toe = open_toe;
                recipe.silhouette.thigh_squish = 0.5;

                let (assets, provenance) =
                    generate_stocking_assets_with_provenance(&recipe, body.as_ref());
                let (assets_b, _) =
                    generate_stocking_assets_with_provenance(&recipe, body.as_ref());
                assert_same_mesh(&assets.lod0, &assets_b.lod0);
                assert_same_mesh(&assets.lod1, &assets_b.lod1);
                assert_same_mesh(&assets.lod2, &assets_b.lod2);

                let lod0_parts = classify_lod0_faces(
                    &assets.lod0,
                    &recipe.silhouette,
                    Some(&provenance.lod0_toe_cap_faces),
                );
                if !open_toe {
                    assert!(
                        lod0_parts.contains(&MaterialPartition::ToeBox),
                        "{mannequin:?} {cut:?}: closed toe should have ToeBox provenance"
                    );
                }

                // Endpoint parity (squished vs released).
                let mut release_recipe = recipe.clone();
                release_recipe.silhouette.thigh_squish = 0.0;
                let (released, _) =
                    generate_stocking_assets_with_provenance(&release_recipe, body.as_ref());
                for (a, b) in [
                    (&assets.lod0, &released.lod0),
                    (&assets.lod1, &released.lod1),
                    (&assets.lod2, &released.lod2),
                ] {
                    let parity = audit_endpoint_parity(a, b);
                    assert!(parity.is_valid(), "{mannequin:?} {cut:?} {}: {parity:?}", a.name);
                }

                // Simplification retention on LOD1/LOD2.
                for (lod, map) in [(&assets.lod1, &provenance.lod1), (&assets.lod2, &provenance.lod2)]
                {
                    if let Some(map) = map {
                        let retention =
                            audit_simplification_retention(&assets.lod0, lod, map, Some(reference))
                                .unwrap();
                        assert!(retention.is_valid(), "{mannequin:?} {cut:?}: {retention:?}");
                        assert!(retention.retained_faces > 0);
                        let transferred =
                            transfer_partitions_simplification(&lod0_parts, map).unwrap();
                        assert_eq!(transferred.len(), lod.tri_count());
                    }
                }

                // Subdivision strain & partition transfer (4x).
                let plan = LinearSubdivisionPlan::new(
                    &assets.lod0.indices,
                    assets.lod0.vertex_count(),
                    1,
                    SubdivisionLimits::default(),
                )
                .unwrap();
                let (refined, refined_rel) = plan
                    .apply_pair(&assets.lod0, Some(&released.lod0))
                    .unwrap();
                let refined_parts = transfer_partitions_subdivision(&lod0_parts, &plan).unwrap();
                assert_eq!(refined_parts.len(), refined.tri_count());
                let refined_parity =
                    audit_endpoint_parity(&refined, refined_rel.as_ref().unwrap());
                assert!(refined_parity.is_valid(), "{refined_parity:?}");
                let strain_audit =
                    audit_subdivision_strain(&assets.lod0, &refined, &plan, reference).unwrap();
                assert!(strain_audit.max_stretch_diff < 1e-5, "{strain_audit:?}");
                assert!(strain_audit.max_s_param_diff < 1e-5, "{strain_audit:?}");

                // Multi-pose checks on LOD0, LOD1, LOD2, and 4x refined LOD0.
                for preset in [
                    PosePreset::APose,
                    PosePreset::Squat,
                    PosePreset::SeatedCrossed,
                    PosePreset::HighHeel,
                ] {
                    let pose = PoseParams {
                        preset,
                        ..Default::default()
                    };
                    for mesh in [&assets.lod0, &assets.lod1, &assets.lod2, &refined] {
                        let pose_audit = audit_posed_mesh(mesh, skeleton, &pose).unwrap();
                        assert!(
                            pose_audit.is_valid(1e-3),
                            "{mannequin:?} {cut:?} {open_toe} {preset:?} {}: {pose_audit:?}",
                            mesh.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn negative_controls_detect_illegal_weights_seam_mismatch_and_uv_drift() {
        let mut recipe = Recipe::default();
        recipe.silhouette.cut_type = CutType::ThighHigh;
        recipe.silhouette.s_end = 0.65;
        let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
        let (assets, _) = generate_stocking_assets_with_provenance(&recipe, body.as_ref());

        // 1. Corrupt weight sum.
        let mut bad_sum = assets.lod0.clone();
        bad_sum.vertices[0].weights = [0.5, 0.0, 0.0, 0.0];
        let audit = audit_skin_weights(&bad_sum);
        assert!(!audit.is_valid());
        assert!(audit.invalid_weight_vertices >= 1);

        // 2. Out-of-range joint index.
        let mut bad_joint = assets.lod0.clone();
        bad_joint.vertices[0].joints[0] = MAX_JOINTS as u16;
        let audit = audit_skin_weights(&bad_joint);
        assert!(!audit.is_valid());
        assert!(audit.out_of_range_joint_vertices >= 1);

        // 3. Endpoint UV mismatch.
        let mut bad_uv = assets.lod0.clone();
        bad_uv.vertices[0].uv[0] += 0.1;
        let parity = audit_endpoint_parity(&assets.lod0, &bad_uv);
        assert!(!parity.is_valid());
        assert_eq!(parity.uv_mismatches, 1);

        // 4. Seam skin-weight mismatch causes crack under Squat pose.
        let mut cracked = assets.lod0.clone();
        let mut groups: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
        for (i, v) in cracked.vertices.iter().enumerate() {
            groups.entry(weld_key(v.position)).or_default().push(i);
        }
        let pair = groups
            .values()
            .find(|g| g.len() >= 2 && cracked.vertices[g[0]].s_param > 0.45)
            .unwrap();
        cracked.vertices[pair[0]].joints = [reachin_body::skeleton::bones::CALF_L as u16, 0, 0, 0];
        cracked.vertices[pair[0]].weights = [1.0, 0.0, 0.0, 0.0];
        cracked.vertices[pair[1]].joints = [reachin_body::skeleton::bones::THIGH_L as u16, 0, 0, 0];
        cracked.vertices[pair[1]].weights = [1.0, 0.0, 0.0, 0.0];
        let squat = PoseParams {
            preset: PosePreset::Squat,
            ..Default::default()
        };
        let pose_audit = audit_posed_mesh(&cracked, body.skeleton(), &squat).unwrap();
        assert!(!pose_audit.is_valid(1e-3));
        assert!(pose_audit.skin_audit.max_seam_skin_delta > 0.5);
    }

    #[test]
    fn adaptive_quality_audit_accepts_clean_mesh_and_catches_tjunction_and_sliver() {
        let mk_v = |p: [f32; 3]| GarmentVertex {
            position: p,
            normal: [0.0, 0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
            uv: [p[0], p[1]],
            stretch: 1.0,
            s_param: p[1],
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        let coarse = GeneratedMesh {
            name: "quad".into(),
            vertices: vec![
                mk_v([0.0, 0.0, 0.0]),
                mk_v([0.1, 0.0, 0.0]),
                mk_v([0.1, 0.1, 0.0]),
                mk_v([0.0, 0.1, 0.0]),
            ],
            quads: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
            squish_morph_deltas: Vec::new(),
        };
        let plan = LinearSubdivisionPlan::new(
            &coarse.indices,
            coarse.vertex_count(),
            1,
            SubdivisionLimits::default(),
        )
        .unwrap();
        let (refined, _) = plan.apply_pair(&coarse, None).unwrap();
        let clean =
            audit_adaptive_mesh_quality(&coarse, &refined, plan.reference_triangles()).unwrap();
        assert!(clean.is_valid(), "{clean:?}");
        assert_eq!(clean.t_junction_count, 0);
        assert_eq!(clean.nonmanifold_edges, 0);
        assert_eq!(clean.sliver_triangles, 0);
        assert_eq!(clean.flipped_or_collapsed_faces, 0);

        // Negative control 1: T-junction where only triangle 0 is split along
        // diagonal (0, 2) while triangle 1 keeps the unsplit edge (0, 2).
        let mut tj = coarse.clone();
        tj.vertices.push(mk_v([0.05, 0.05, 0.0]));
        tj.indices = vec![0, 1, 4, 4, 1, 2, 0, 2, 3];
        let tj_refs = [
            ReferenceTriangle {
                source_triangle: 0,
                corners: [[2, 0, 0], [0, 2, 0], [1, 0, 1]],
            },
            ReferenceTriangle {
                source_triangle: 0,
                corners: [[1, 0, 1], [0, 2, 0], [0, 0, 2]],
            },
            ReferenceTriangle {
                source_triangle: 1,
                corners: [[2, 0, 0], [0, 2, 0], [0, 0, 2]],
            },
        ];
        let tj_audit = audit_adaptive_mesh_quality(&coarse, &tj, &tj_refs).unwrap();
        assert!(!tj_audit.is_valid(), "{tj_audit:?}");
        assert!(tj_audit.t_junction_count >= 1, "{tj_audit:?}");

        // Negative control 2: sliver triangle (parent min angle 45 deg, child < 5 deg).
        let mut sliver = coarse.clone();
        sliver.vertices.push(mk_v([0.005, 0.001, 0.0]));
        sliver.indices = vec![0, 1, 4, 4, 1, 2, 0, 4, 2, 0, 2, 3];
        let sliver_refs = [
            ReferenceTriangle {
                source_triangle: 0,
                corners: [[2, 0, 0], [0, 2, 0], [1, 1, 0]],
            },
            ReferenceTriangle {
                source_triangle: 0,
                corners: [[1, 1, 0], [0, 2, 0], [0, 0, 2]],
            },
            ReferenceTriangle {
                source_triangle: 0,
                corners: [[2, 0, 0], [1, 1, 0], [0, 0, 2]],
            },
            ReferenceTriangle {
                source_triangle: 1,
                corners: [[2, 0, 0], [0, 2, 0], [0, 0, 2]],
            },
        ];
        let sliver_audit = audit_adaptive_mesh_quality(&coarse, &sliver, &sliver_refs).unwrap();
        assert!(!sliver_audit.is_valid(), "{sliver_audit:?}");
        assert!(sliver_audit.sliver_triangles >= 1, "{sliver_audit:?}");
    }
}
