//! Normal, tangent, handedness, outward winding, polygon manifoldness,
//! transition T-junction, and UV-seam integrity audit for control meshes (B7, #422).

use std::collections::HashMap;

use glam::{DVec2, DVec3, Vec3};

use crate::quad_control::{BuiltControlMesh, ControlZone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeamViolation {
    pub pair_index: usize,
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlMeshAudit {
    pub invalid_partition: usize,
    pub vertex_count: usize,
    pub quad_count: usize,
    pub remaining_triangle_count: usize,
    pub nonfinite_vertices: usize,
    pub bad_normal_lengths: usize,
    pub bad_tangent_lengths: usize,
    pub nonorthogonal_frames: usize,
    pub invalid_handedness: usize,
    pub bad_skin_weights: usize,
    pub inverted_quad_normals: usize,
    pub inverted_quad_corners: usize,
    pub inverted_triangle_normals: usize,
    pub inconsistent_face_handedness: usize,
    pub misaligned_tangents: usize,
    pub duplicate_directed_edges: usize,
    pub nonmanifold_polygon_edges: usize,
    pub unpaired_interior_edges: usize,
    pub seam_closed_nonmanifold_edges: usize,
    pub seam_violations: Vec<SeamViolation>,
}

impl ControlMeshAudit {
    pub fn is_clean(&self) -> bool {
        self.invalid_partition == 0
            && self.nonfinite_vertices == 0
            && self.bad_normal_lengths == 0
            && self.bad_tangent_lengths == 0
            && self.nonorthogonal_frames == 0
            && self.invalid_handedness == 0
            && self.bad_skin_weights == 0
            && self.inverted_quad_normals == 0
            && self.inverted_quad_corners == 0
            && self.inverted_triangle_normals == 0
            && self.inconsistent_face_handedness == 0
            && self.misaligned_tangents == 0
            && self.duplicate_directed_edges == 0
            && self.nonmanifold_polygon_edges == 0
            && self.unpaired_interior_edges == 0
            && self.seam_closed_nonmanifold_edges == 0
            && self.seam_violations.is_empty()
    }
}

fn edge_key(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

fn check_face_tangent_alignment(
    dp_du: DVec3,
    dp_dv: DVec3,
    n_avg: Vec3,
    t_avg: Vec3,
    handedness: f32,
) -> bool {
    if !dp_du.is_finite() || !dp_dv.is_finite() || dp_du.length_squared() <= 1e-18 || dp_dv.length_squared() <= 1e-18 {
        return true;
    }
    let b_avg = n_avg.cross(t_avg) * handedness;
    let du_ok = dp_du.as_vec3().dot(t_avg) > 0.0;
    let dv_ok = dp_dv.as_vec3().dot(b_avg) > 0.0;
    du_ok && dv_ok
}

/// Run the full B7 integrity audit on a [`BuiltControlMesh`].
pub fn audit_control_mesh(built: &BuiltControlMesh) -> ControlMeshAudit {
    let mesh = &built.mesh;
    let tris = mesh.indices.as_chunks::<3>().0;
    let mut audit = ControlMeshAudit {
        vertex_count: mesh.vertices.len(),
        quad_count: built.control.quads.len(),
        remaining_triangle_count: built.control.remaining_triangles.len(),
        ..ControlMeshAudit::default()
    };

    // Re-extract the immutable source partition before consuming public
    // mutable receipts. This rejects invalid indices, tails, missing or
    // duplicate faces, and stale corner/domain receipts without panicking.
    if !matches!(
        crate::quad_control::extract(mesh, &built.face_domains),
        Ok(current) if current == built.control && current.rejected.is_empty()
    ) {
        audit.invalid_partition = 1;
        return audit;
    }

    let mut min_s = f32::INFINITY;
    let mut max_s = f32::NEG_INFINITY;
    for v in &mesh.vertices {
        let finite = v
            .position
            .iter()
            .chain(&v.normal)
            .chain(&v.tangent)
            .chain(&v.uv)
            .chain([&v.stretch, &v.s_param])
            .chain(&v.weights)
            .all(|x| x.is_finite());
        if !finite {
            audit.nonfinite_vertices += 1;
            continue;
        }
        min_s = min_s.min(v.s_param);
        max_s = max_s.max(v.s_param);

        let n = Vec3::from_array(v.normal);
        let t = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
        let w = v.tangent[3];
        if (n.length() - 1.0).abs() > 1e-4 {
            audit.bad_normal_lengths += 1;
        }
        if (t.length() - 1.0).abs() > 1e-4 {
            audit.bad_tangent_lengths += 1;
        }
        if n.dot(t).abs() > 1e-3 {
            audit.nonorthogonal_frames += 1;
        }
        if !matches!(w, -1.0 | 1.0) {
            audit.invalid_handedness += 1;
        }
        let wsum: f32 = v.weights.iter().sum();
        if v.weights.iter().any(|&x| x < 0.0) || (wsum - 1.0).abs() > 1e-3 {
            audit.bad_skin_weights += 1;
        }
    }

    let mut directed_edges = HashMap::<(u32, u32), usize>::new();
    let mut undirected_edges = HashMap::<[u32; 2], usize>::new();
    let mut record_edge = |a: u32, b: u32| {
        let d_count = directed_edges.entry((a, b)).or_default();
        *d_count += 1;
        if *d_count > 1 {
            audit.duplicate_directed_edges += 1;
        }
        *undirected_edges.entry(edge_key(a, b)).or_default() += 1;
    };

    for q in &built.control.quads {
        let corners = q.corners;
        for i in 0..4 {
            record_edge(corners[i], corners[(i + 1) % 4]);
        }
        let verts = corners.map(|i| &mesh.vertices[i as usize]);
        let p = verts.map(|v| DVec3::from(v.position.map(f64::from)));
        let uv = verts.map(|v| DVec2::from(v.uv.map(f64::from)));
        let n_avg = verts
            .iter()
            .fold(Vec3::ZERO, |acc, v| acc + Vec3::from_array(v.normal))
            .normalize_or_zero();
        let t_avg = verts
            .iter()
            .fold(Vec3::ZERO, |acc, v| {
                acc + Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2])
            })
            .normalize_or_zero();

        let qn = (p[2] - p[0]).cross(p[3] - p[1]);
        let n0 = (p[1] - p[0]).cross(p[2] - p[0]);
        let n1 = (p[2] - p[0]).cross(p[3] - p[0]);
        if !qn.is_finite()
            || qn.as_vec3().dot(n_avg) <= 0.0
            || n0.as_vec3().dot(n_avg) <= 0.0
            || n1.as_vec3().dot(n_avg) <= 0.0
        {
            audit.inverted_quad_normals += 1;
        }
        for i in 0..4 {
            let next = (i + 1) % 4;
            let prev = (i + 3) % 4;
            if (p[next] - p[i]).cross(p[prev] - p[i]).dot(qn) <= 0.0 {
                audit.inverted_quad_corners += 1;
            }
        }

        let expected_w = q.domain.side.sign();
        if verts.iter().any(|v| v.tangent[3] != expected_w) {
            audit.inconsistent_face_handedness += 1;
        }

        let dp_dxi = 0.5 * ((p[1] - p[0]) + (p[2] - p[3]));
        let dp_deta = 0.5 * ((p[3] - p[0]) + (p[2] - p[1]));
        let duv_dxi = 0.5 * ((uv[1] - uv[0]) + (uv[2] - uv[3]));
        let duv_deta = 0.5 * ((uv[3] - uv[0]) + (uv[2] - uv[1]));
        let det = duv_dxi.perp_dot(duv_deta);
        if det.is_finite() && det.abs() > 1e-18 {
            let dp_du = (dp_dxi * duv_deta.y - dp_deta * duv_dxi.y) / det;
            let dp_dv = (dp_deta * duv_dxi.x - dp_dxi * duv_deta.x) / det;
            if !check_face_tangent_alignment(dp_du, dp_dv, n_avg, t_avg, expected_w) {
                audit.misaligned_tangents += 1;
            }
        }
    }

    for &ti in &built.control.remaining_triangles {
        let Some(&tri) = tris.get(ti) else {
            continue;
        };
        for i in 0..3 {
            record_edge(tri[i], tri[(i + 1) % 3]);
        }
        let verts = tri.map(|i| &mesh.vertices[i as usize]);
        let p = verts.map(|v| DVec3::from(v.position.map(f64::from)));
        let uv = verts.map(|v| DVec2::from(v.uv.map(f64::from)));
        let n_avg = verts
            .iter()
            .fold(Vec3::ZERO, |acc, v| acc + Vec3::from_array(v.normal))
            .normalize_or_zero();
        let t_avg = verts
            .iter()
            .fold(Vec3::ZERO, |acc, v| {
                acc + Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2])
            })
            .normalize_or_zero();

        let fn_raw = (p[1] - p[0]).cross(p[2] - p[0]);
        if !fn_raw.is_finite() || fn_raw.length_squared() <= 1e-24 || fn_raw.as_vec3().dot(n_avg) <= 0.0 {
            audit.inverted_triangle_normals += 1;
        }

        let expected_w = built
            .face_domains
            .get(ti)
            .map_or(1.0, |d| d.side.sign());
        if verts.iter().any(|v| v.tangent[3] != expected_w) {
            audit.inconsistent_face_handedness += 1;
        }

        let zone = built.face_zones.get(ti).copied();
        if zone != Some(ControlZone::ToeCap) {
            let a = uv[1] - uv[0];
            let b = uv[2] - uv[0];
            let det = a.perp_dot(b);
            if det.is_finite() && det.abs() > 1e-18 {
                let dp_du = ((p[1] - p[0]) * b.y - (p[2] - p[0]) * a.y) / det;
                let dp_dv = ((p[2] - p[0]) * a.x - (p[1] - p[0]) * b.x) / det;
                if !check_face_tangent_alignment(dp_du, dp_dv, n_avg, t_avg, expected_w) {
                    audit.misaligned_tangents += 1;
                }
            }
        }
    }

    let is_open_boundary_edge = |a: u32, b: u32| {
        let va = &mesh.vertices[a as usize];
        let vb = &mesh.vertices[b as usize];
        let on_lo_s = (va.s_param - min_s).abs() <= 1e-5 && (vb.s_param - min_s).abs() <= 1e-5;
        let on_hi_s = (va.s_param - max_s).abs() <= 1e-5 && (vb.s_param - max_s).abs() <= 1e-5;
        let on_u0 = va.uv[0] == 0.0 && vb.uv[0] == 0.0;
        let on_u1 = va.uv[0] == 1.0 && vb.uv[0] == 1.0;
        let apex_a = va.s_param <= 1e-6 && va.uv[1] <= 1e-6;
        let apex_b = vb.s_param <= 1e-6 && vb.uv[1] <= 1e-6;
        let on_apex_seam = (apex_a && (vb.uv[0] == 0.0 || vb.uv[0] == 1.0))
            || (apex_b && (va.uv[0] == 0.0 || va.uv[0] == 1.0));
        on_lo_s || on_hi_s || on_u0 || on_u1 || on_apex_seam
    };
    for (&[a, b], &count) in &undirected_edges {
        if count > 2 {
            audit.nonmanifold_polygon_edges += 1;
        } else if count == 1 && !is_open_boundary_edge(a, b) {
            audit.unpaired_interior_edges += 1;
        }
    }

    // Validate seam pairs without mutating the exported vertex buffer.
    let mut seam_remap = HashMap::<u32, u32>::with_capacity(built.seam_pairs.len());
    for (pair_index, pair) in built.seam_pairs.iter().enumerate() {
        let lo = pair.lower_u_vertex as usize;
        let hi = pair.upper_u_vertex as usize;
        if pair.lower_u_vertex == pair.upper_u_vertex {
            audit.seam_violations.push(SeamViolation {
                pair_index,
                reason: "identical vertex IDs",
            });
            continue;
        }
        let (Some(va), Some(vb)) = (mesh.vertices.get(lo), mesh.vertices.get(hi)) else {
            audit.seam_violations.push(SeamViolation {
                pair_index,
                reason: "vertex index out of bounds",
            });
            continue;
        };
        let pos_gap = Vec3::from_array(va.position).distance(Vec3::from_array(vb.position));
        let n_gap = Vec3::from_array(va.normal).distance(Vec3::from_array(vb.normal));
        let t_gap = Vec3::new(va.tangent[0], va.tangent[1], va.tangent[2])
            .distance(Vec3::new(vb.tangent[0], vb.tangent[1], vb.tangent[2]));
        if pos_gap > 1e-6 {
            audit.seam_violations.push(SeamViolation {
                pair_index,
                reason: "coincident position mismatch",
            });
        } else if n_gap > 1e-4 {
            audit.seam_violations.push(SeamViolation {
                pair_index,
                reason: "normal mismatch across seam",
            });
        } else if t_gap > 1e-4 || va.tangent[3] != vb.tangent[3] {
            audit.seam_violations.push(SeamViolation {
                pair_index,
                reason: "tangent mismatch across seam",
            });
        } else if va.uv[0] != 0.0 || vb.uv[0] != 1.0 || (va.uv[1] - vb.uv[1]).abs() > 1e-6 {
            audit.seam_violations.push(SeamViolation {
                pair_index,
                reason: "invalid seam UV coordinates",
            });
        }
        seam_remap.insert(pair.upper_u_vertex, pair.lower_u_vertex);
    }

    // Verify seam-closed polygon manifoldness and opposite half-edge pairing.
    let map_v = |v: u32| seam_remap.get(&v).copied().unwrap_or(v);
    let mut closed_directed = HashMap::<(u32, u32), usize>::new();
    let mut closed_undirected = HashMap::<[u32; 2], usize>::new();
    for q in &built.control.quads {
        for i in 0..4 {
            let a = map_v(q.corners[i]);
            let b = map_v(q.corners[(i + 1) % 4]);
            *closed_directed.entry((a, b)).or_default() += 1;
            *closed_undirected.entry(edge_key(a, b)).or_default() += 1;
        }
    }
    for &ti in &built.control.remaining_triangles {
        if let Some(&tri) = tris.get(ti) {
            for i in 0..3 {
                let a = map_v(tri[i]);
                let b = map_v(tri[(i + 1) % 3]);
                *closed_directed.entry((a, b)).or_default() += 1;
                *closed_undirected.entry(edge_key(a, b)).or_default() += 1;
            }
        }
    }
    for (&[a, b], &count) in &closed_undirected {
        if count == 2 {
            let fwd = closed_directed.get(&(a, b)).copied().unwrap_or(0);
            let rev = closed_directed.get(&(b, a)).copied().unwrap_or(0);
            if fwd != 1 || rev != 1 {
                audit.seam_closed_nonmanifold_edges += 1;
            }
        } else if count == 1 {
            let va = &mesh.vertices[a as usize];
            let vb = &mesh.vertices[b as usize];
            let on_lo_s = (va.s_param - min_s).abs() <= 1e-5 && (vb.s_param - min_s).abs() <= 1e-5;
            let on_hi_s = (va.s_param - max_s).abs() <= 1e-5 && (vb.s_param - max_s).abs() <= 1e-5;
            if !on_lo_s && !on_hi_s {
                audit.seam_closed_nonmanifold_edges += 1;
            }
        } else {
            audit.seam_closed_nonmanifold_edges += 1;
        }
    }

    audit
}
