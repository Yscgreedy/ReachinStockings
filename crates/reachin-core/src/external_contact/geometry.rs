//! Pure-math geometry, rigid-transform validation, mesh manifold checks,
//! and signed-distance query helpers for `crate::external_contact`.
//!
//! All internal calculations operate in right-handed Y-up meters.
//! Distance values are purely geometric and are NEVER interpreted as pressure.

use std::collections::{HashMap, HashSet};

use super::{
    ColliderCapability, DistanceQuery, ExternalContactError, PointBatchReport, RigidTransform,
    SdfGrid, SdfInterpolation, SignedStatus, ValidatedCollider, ValidatedSurface,
};

pub(crate) const EPS_UNIT: f64 = 1e-5;
pub(crate) const EPS_SURFACE: f64 = 1e-9;
pub(crate) const EPS_AREA: f64 = 1e-18;
pub(crate) const EPS_VOLUME: f64 = 1e-15;

#[inline]
pub(crate) fn is_finite3(v: [f64; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

#[inline]
pub(crate) fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub(crate) fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub(crate) fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub(crate) fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
pub(crate) fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
pub(crate) fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

#[inline]
pub(crate) fn normalize3(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = norm3(a);
    if !n.is_finite() || n <= 1e-12 {
        return None;
    }
    Some(scale3(a, 1.0 / n))
}

#[inline]
pub(crate) fn in_bounds(p: [f64; 3], bounds: [[f64; 3]; 2]) -> bool {
    p[0] >= bounds[0][0]
        && p[0] <= bounds[1][0]
        && p[1] >= bounds[0][1]
        && p[1] <= bounds[1][1]
        && p[2] >= bounds[0][2]
        && p[2] <= bounds[1][2]
}

pub(crate) fn validate_bounds(
    bounds: [[f64; 3]; 2],
    collider_id: &str,
    strict_lt: bool,
) -> Result<(), ExternalContactError> {
    if !is_finite3(bounds[0]) || !is_finite3(bounds[1]) {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: collider_id.to_string(),
            field: "bounds",
        });
    }
    for i in 0..3 {
        let invalid = if strict_lt {
            bounds[0][i] >= bounds[1][i]
        } else {
            bounds[0][i] > bounds[1][i]
        };
        if invalid {
            return Err(ExternalContactError::InvalidBounds {
                collider_id: collider_id.to_string(),
            });
        }
    }
    Ok(())
}

pub(crate) fn det3(m: [[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Strictly validates that a 3x3 matrix is a finite, orthonormal, right-handed
/// rotation matrix (`det ≈ +1`), rejecting scale, shear, reflection, and NaN/Inf.
pub fn validate_rotation_matrix3(m: [[f64; 3]; 3]) -> Result<(), ExternalContactError> {
    for row in &m {
        if !is_finite3(*row) {
            return Err(ExternalContactError::InvalidTransform {
                reason: "rotation matrix contains non-finite value".into(),
            });
        }
    }
    let cols = [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ];
    for (i, c) in cols.iter().enumerate() {
        let len = norm3(*c);
        if (len - 1.0).abs() > EPS_UNIT {
            return Err(ExternalContactError::InvalidTransform {
                reason: format!("rotation column {i} is not unit length (len={len})"),
            });
        }
    }
    for (i, j) in [(0, 1), (0, 2), (1, 2)] {
        let d = dot3(cols[i], cols[j]);
        if d.abs() > EPS_UNIT {
            return Err(ExternalContactError::InvalidTransform {
                reason: format!("rotation columns {i} and {j} are not orthogonal (dot={d})"),
            });
        }
    }
    let d = det3(m);
    if (d - 1.0).abs() > EPS_UNIT {
        return Err(ExternalContactError::InvalidTransform {
            reason: format!(
                "rotation matrix must be right-handed with det=+1 (got det={d})"
            ),
        });
    }
    Ok(())
}

/// Strictly validates that a row-major 4x4 homogeneous matrix represents a rigid
/// transform (no perspective row, no scale/shear/reflection, no NaN/Inf).
pub fn validate_transform_matrix4(m: [[f64; 4]; 4]) -> Result<(), ExternalContactError> {
    for row in &m {
        for &v in row {
            if !v.is_finite() {
                return Err(ExternalContactError::InvalidTransform {
                    reason: "4x4 matrix contains non-finite value".into(),
                });
            }
        }
    }
    if m[3][0].abs() > EPS_UNIT
        || m[3][1].abs() > EPS_UNIT
        || m[3][2].abs() > EPS_UNIT
        || (m[3][3] - 1.0).abs() > EPS_UNIT
    {
        return Err(ExternalContactError::InvalidTransform {
            reason: "4x4 matrix bottom row must be [0, 0, 0, 1]".into(),
        });
    }
    let rot = [
        [m[0][0], m[0][1], m[0][2]],
        [m[1][0], m[1][1], m[1][2]],
        [m[2][0], m[2][1], m[2][2]],
    ];
    validate_rotation_matrix3(rot)
}

pub(crate) fn quat_to_mat3(q: [f64; 4]) -> [[f64; 3]; 3] {
    let [x, y, z, w] = q;
    let xx = x * x;
    let yy = y * y;
    let zz = z * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let wx = w * x;
    let wy = w * y;
    let wz = w * z;
    [
        [1.0 - 2.0 * (yy + zz), 2.0 * (xy - wz), 2.0 * (xz + wy)],
        [2.0 * (xy + wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz - wx)],
        [2.0 * (xz - wy), 2.0 * (yz + wx), 1.0 - 2.0 * (xx + yy)],
    ]
}

/// Converts a validated right-handed orthonormal 3x3 rotation matrix to a unit quaternion `[x, y, z, w]`.
pub(crate) fn mat3_to_quat(m: [[f64; 3]; 3]) -> [f64; 4] {
    let trace = m[0][0] + m[1][1] + m[2][2];
    let (x, y, z, w) = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        (
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
            0.25 * s,
        )
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        (
            0.25 * s,
            (m[0][1] + m[1][0]) / s,
            (m[0][2] + m[2][0]) / s,
            (m[2][1] - m[1][2]) / s,
        )
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        (
            (m[0][1] + m[1][0]) / s,
            0.25 * s,
            (m[1][2] + m[2][1]) / s,
            (m[0][2] - m[2][0]) / s,
        )
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        (
            (m[0][2] + m[2][0]) / s,
            (m[1][2] + m[2][1]) / s,
            0.25 * s,
            (m[1][0] - m[0][1]) / s,
        )
    };
    let len = (x * x + y * y + z * z + w * w).sqrt();
    [x / len, y / len, z / len, w / len]
}

pub(crate) fn validate_rigid_transform(
    t: &RigidTransform,
    collider_id: &str,
) -> Result<(), ExternalContactError> {
    if !is_finite3(t.translation) {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: collider_id.to_string(),
            field: "transform.translation",
        });
    }
    if !t.rotation_quat.iter().all(|v| v.is_finite()) {
        return Err(ExternalContactError::NonFiniteValue {
            collider_id: collider_id.to_string(),
            field: "transform.rotation_quat",
        });
    }
    let norm = t
        .rotation_quat
        .iter()
        .map(|v| v * v)
        .sum::<f64>()
        .sqrt();
    if (norm - 1.0).abs() > EPS_UNIT {
        return Err(ExternalContactError::InvalidTransform {
            reason: format!(
                "collider '{collider_id}': quaternion must be unit length (norm={norm})"
            ),
        });
    }
    Ok(())
}

pub(crate) fn validate_mesh_basics(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
    collider_id: &str,
) -> Result<(), ExternalContactError> {
    if vertices.is_empty() || triangles.is_empty() {
        return Err(ExternalContactError::InvalidMesh {
            collider_id: collider_id.to_string(),
            reason: "mesh must have at least one vertex and one triangle".into(),
        });
    }
    for (i, v) in vertices.iter().enumerate() {
        if !is_finite3(*v) {
            return Err(ExternalContactError::InvalidMesh {
                collider_id: collider_id.to_string(),
                reason: format!("vertex {i} contains non-finite coordinate"),
            });
        }
    }
    let nv = vertices.len();
    for (ti, tri) in triangles.iter().enumerate() {
        let [a, b, c] = *tri;
        if a as usize >= nv || b as usize >= nv || c as usize >= nv {
            return Err(ExternalContactError::InvalidMesh {
                collider_id: collider_id.to_string(),
                reason: format!("triangle {ti} references out-of-bounds vertex"),
            });
        }
        if a == b || b == c || a == c {
            return Err(ExternalContactError::InvalidMesh {
                collider_id: collider_id.to_string(),
                reason: format!("triangle {ti} has duplicate vertex indices"),
            });
        }
        let n = cross3(
            sub3(vertices[b as usize], vertices[a as usize]),
            sub3(vertices[c as usize], vertices[a as usize]),
        );
        let area_sq = dot3(n, n);
        if !area_sq.is_finite() || area_sq <= EPS_AREA {
            return Err(ExternalContactError::InvalidMesh {
                collider_id: collider_id.to_string(),
                reason: format!("triangle {ti} has degenerate or non-finite area"),
            });
        }
    }
    Ok(())
}

/// Reject exact coincident faces and inconsistent shared-edge orientation,
/// including vertices authored with distinct indices but identical positions.
/// This is an input orientation check, not a full self-intersection test.
pub(crate) fn validate_open_orientation(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
    collider_id: &str,
) -> Result<(), ExternalContactError> {
    let mut identities = HashMap::new();
    let mut vertex_ids = Vec::with_capacity(vertices.len());
    for vertex in vertices {
        let key = vertex.map(|v| if v == 0.0 { 0 } else { v.to_bits() });
        let next = identities.len();
        vertex_ids.push(*identities.entry(key).or_insert(next));
    }
    let mut faces = HashSet::new();
    let mut edges: HashMap<(usize, usize), (bool, u8)> = HashMap::new();
    for tri in triangles {
        let [a, b, c] = tri.map(|i| vertex_ids[i as usize]);
        let mut key = [a, b, c];
        key.sort_unstable();
        if !faces.insert(key) {
            return Err(ExternalContactError::InvalidMesh {
                collider_id: collider_id.to_string(),
                reason: "open surface has coincident duplicate faces".into(),
            });
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let edge = (u.min(v), u.max(v));
            let forward = u < v;
            let state = edges.entry(edge).or_insert((forward, 0));
            if state.1 >= 2 || (state.1 == 1 && state.0 == forward) {
                return Err(ExternalContactError::InvalidMesh {
                    collider_id: collider_id.to_string(),
                    reason: "open surface has inconsistent shared-edge orientation".into(),
                });
            }
            state.1 += 1;
        }
    }
    Ok(())
}

/// Validates closed manifold orientation (every undirected edge shared by exactly
/// two oppositely directed half-edges) and checks signed volume matches `expected_inward`.
pub(crate) fn validate_closed_solid(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
    expected_inward: bool,
    collider_id: &str,
) -> Result<f64, ExternalContactError> {
    validate_mesh_basics(vertices, triangles, collider_id)?;

    let mut edges: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    let mut signed_vol_6 = 0.0;

    for tri in triangles {
        let [a, b, c] = *tri;
        let va = vertices[a as usize];
        let vb = vertices[b as usize];
        let vc = vertices[c as usize];
        signed_vol_6 += dot3(va, cross3(vb, vc));
        if !signed_vol_6.is_finite() {
            return Err(ExternalContactError::InvalidMesh {
                collider_id: collider_id.to_string(),
                reason: "non-finite closed mesh volume".into(),
            });
        }

        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v { (u, v) } else { (v, u) };
            let entry = edges.entry(key).or_insert((0, 0));
            if u < v {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
        }
    }

    for ((u, v), (fwd, rev)) in edges {
        if fwd != 1 || rev != 1 {
            return Err(ExternalContactError::InvalidMesh {
                collider_id: collider_id.to_string(),
                reason: format!(
                    "mesh is not consistently oriented closed manifold at edge ({u}, {v}): fwd={fwd}, rev={rev}"
                ),
            });
        }
    }

    let signed_volume = signed_vol_6 / 6.0;
    if !expected_inward && signed_volume <= EPS_VOLUME {
        return Err(ExternalContactError::InvalidMesh {
            collider_id: collider_id.to_string(),
            reason: format!(
                "expected outward-wound ClosedSolid (volume > 0), got signed volume {signed_volume}"
            ),
        });
    }
    if expected_inward && signed_volume >= -EPS_VOLUME {
        return Err(ExternalContactError::InvalidMesh {
            collider_id: collider_id.to_string(),
            reason: format!(
                "expected inward-wound ClosedSolid (volume < 0), got signed volume {signed_volume}"
            ),
        });
    }
    Ok(signed_volume)
}

#[derive(Clone, Copy, Debug)]
enum FeatureKind {
    Face,
    Edge(u32, u32),
    Vertex(u32),
}

fn closest_point_on_triangle(
    p: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    tri: [u32; 3],
) -> ([f64; 3], f64, FeatureKind) {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, norm3(sub3(p, a)), FeatureKind::Vertex(tri[0]));
    }

    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, norm3(sub3(p, b)), FeatureKind::Vertex(tri[1]));
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = add3(a, scale3(ab, v));
        return (q, norm3(sub3(p, q)), FeatureKind::Edge(tri[0], tri[1]));
    }

    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, norm3(sub3(p, c)), FeatureKind::Vertex(tri[2]));
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = add3(a, scale3(ac, w));
        return (q, norm3(sub3(p, q)), FeatureKind::Edge(tri[0], tri[2]));
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = add3(b, scale3(sub3(c, b), w));
        return (q, norm3(sub3(p, q)), FeatureKind::Edge(tri[1], tri[2]));
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = add3(a, add3(scale3(ab, v), scale3(ac, w)));
    (q, norm3(sub3(p, q)), FeatureKind::Face)
}

fn face_normal(vertices: &[[f64; 3]], tri: [u32; 3]) -> Option<[f64; 3]> {
    let [a, b, c] = tri.map(|i| vertices[i as usize]);
    normalize3(cross3(sub3(b, a), sub3(c, a)))
}

fn feature_pseudo_normal(
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
    best_tri: usize,
    feature: FeatureKind,
) -> Option<[f64; 3]> {
    if matches!(feature, FeatureKind::Face) {
        return face_normal(vertices, triangles[best_tri]);
    }
    let mut sum = [0.0; 3];
    let mut normals = Vec::new();
    for &tri in triangles {
        let weight = match feature {
            FeatureKind::Face => unreachable!(),
            FeatureKind::Edge(u, v) if tri.contains(&u) && tri.contains(&v) => 1.0,
            FeatureKind::Edge(..) => continue,
            FeatureKind::Vertex(vid) => {
                let Some(pos) = tri.iter().position(|&idx| idx == vid) else {
                    continue;
                };
                let i0 = tri[pos] as usize;
                let i1 = tri[(pos + 1) % 3] as usize;
                let i2 = tri[(pos + 2) % 3] as usize;
                let u1 = normalize3(sub3(vertices[i1], vertices[i0]))?;
                let u2 = normalize3(sub3(vertices[i2], vertices[i0]))?;
                dot3(u1, u2).clamp(-1.0, 1.0).acos()
            }
        };
        let unit = face_normal(vertices, tri)?;
        normals.push(unit);
        sum = add3(sum, scale3(unit, weight));
    }
    let normal = normalize3(sum)?;
    // A zero or directionally conflicting pseudonormal cannot choose a side.
    if normals.iter().any(|&n| dot3(n, normal) <= 1e-12) {
        return None;
    }
    Some(normal)
}

fn closest_mesh_query(
    p_local: [f64; 3],
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
) -> Option<(usize, [f64; 3], f64, FeatureKind)> {
    let mut best_tri = 0usize;
    let mut best_pt = vertices[0];
    let mut best_dist = f64::INFINITY;
    let mut best_feat = FeatureKind::Face;

    for (ti, tri) in triangles.iter().enumerate() {
        let (pt, dist, feat) = closest_point_on_triangle(
            p_local,
            vertices[tri[0] as usize],
            vertices[tri[1] as usize],
            vertices[tri[2] as usize],
            *tri,
        );
        if !is_finite3(pt) || !dist.is_finite() {
            return None;
        }
        if dist < best_dist {
            best_dist = dist;
            best_pt = pt;
            best_tri = ti;
            best_feat = feat;
        }
    }
    Some((best_tri, best_pt, best_dist, best_feat))
}

// A first-hit tie must not depend on face row order. Verify every nearest
// candidate's authored face normal and local side; disagreeing candidates
// provide no signed result. This second scan remains linear in face count.
fn open_ties_agree(
    p_local: [f64; 3],
    vertices: &[[f64; 3]],
    triangles: &[[u32; 3]],
    best_dist: f64,
    normal: [f64; 3],
    d: f64,
) -> bool {
    if !d.is_finite() || d.abs() <= EPS_SURFACE {
        return false;
    }
    for &tri in triangles {
        let [a, b, c] = tri.map(|i| vertices[i as usize]);
        let (p, dist, _) = closest_point_on_triangle(p_local, a, b, c, tri);
        if dist > best_dist + EPS_SURFACE {
            continue;
        }
        let Some(n) = face_normal(vertices, tri) else {
            return false;
        };
        let side = dot3(sub3(p_local, p), n);
        if dot3(normal, n) <= 1e-12 || !side.is_finite()
            || side.abs() <= EPS_SURFACE || side.is_sign_positive() != d.is_sign_positive()
        {
            return false;
        }
    }
    true
}

fn unknown_distance(capability: ColliderCapability, distance: f64) -> DistanceQuery {
    DistanceQuery {
        min_distance_m: distance,
        source_triangle: None,
        sign: SignedStatus::Unknown,
        unknown_coverage: 1.0,
        capability,
    }
}

fn sample_sdf_grid(sdf: &SdfGrid, p_local: [f64; 3]) -> Option<f64> {
    let [nx, ny, nz] = sdf.dims;
    let rel = scale3(sub3(p_local, sdf.origin), 1.0 / sdf.voxel_size_m);
    if !is_finite3(rel)
        || rel[0] < 0.0
        || rel[1] < 0.0
        || rel[2] < 0.0
        || rel[0] > (nx.saturating_sub(1)) as f64
        || rel[1] > (ny.saturating_sub(1)) as f64
        || rel[2] > (nz.saturating_sub(1)) as f64
    {
        return None;
    }
    let idx = |ix: usize, iy: usize, iz: usize| ix + nx * (iy + ny * iz);
    match sdf.interpolation {
        SdfInterpolation::Nearest => {
            let ix = (rel[0].round() as usize).min(nx - 1);
            let iy = (rel[1].round() as usize).min(ny - 1);
            let iz = (rel[2].round() as usize).min(nz - 1);
            Some(sdf.values[idx(ix, iy, iz)])
        }
        SdfInterpolation::Trilinear => {
            let x0 = (rel[0].floor() as usize).min(nx.saturating_sub(2));
            let y0 = (rel[1].floor() as usize).min(ny.saturating_sub(2));
            let z0 = (rel[2].floor() as usize).min(nz.saturating_sub(2));
            let x1 = (x0 + 1).min(nx - 1);
            let y1 = (y0 + 1).min(ny - 1);
            let z1 = (z0 + 1).min(nz - 1);
            let fx = (rel[0] - x0 as f64).clamp(0.0, 1.0);
            let fy = (rel[1] - y0 as f64).clamp(0.0, 1.0);
            let fz = (rel[2] - z0 as f64).clamp(0.0, 1.0);
            let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
            let c00 = lerp(sdf.values[idx(x0, y0, z0)], sdf.values[idx(x1, y0, z0)], fx);
            let c10 = lerp(sdf.values[idx(x0, y1, z0)], sdf.values[idx(x1, y1, z0)], fx);
            let c01 = lerp(sdf.values[idx(x0, y0, z1)], sdf.values[idx(x1, y0, z1)], fx);
            let c11 = lerp(sdf.values[idx(x0, y1, z1)], sdf.values[idx(x1, y1, z1)], fx);
            let c0 = lerp(c00, c10, fy);
            let c1 = lerp(c01, c11, fy);
            Some(lerp(c0, c1, fz))
        }
    }
}

/// Estimates an authored SDF grid at a world-space point.
///
/// The grid's origin, voxel size and values are already in meters, independent
/// of the collider's mesh length unit. Outside-grid and non-finite queries
/// return None. This diagnostic estimate is never used as a contact proof or
/// substituted for the authored-surface distance from `query_point`.
pub fn query_sdf_estimate(collider: &ValidatedCollider, point_m: [f64; 3]) -> Option<f64> {
    if !is_finite3(point_m) {
        return None;
    }
    let p_local = collider.transform.inverse_transform_point(point_m);
    if !is_finite3(p_local) {
        return None;
    }
    let sdf = collider.sdf.as_ref()?;
    sample_sdf_grid(sdf, p_local).filter(|sample| sample.is_finite())
}

/// Evaluates a single world-space point (right-handed Y-up meters) against a
/// validated collider. Signed distance is geometric only — NEVER pressure.
/// Box signs describe geometry, not whether the interior is allowed by a
/// future constraint solver. Closed/open-single-sided meshes and SDF-bearing inputs remain
/// diagnostic-only, not global sign or clearance certificates.
pub fn query_point(collider: &ValidatedCollider, point_m: [f64; 3]) -> DistanceQuery {
    let capability: ColliderCapability = collider.capability;
    if !is_finite3(point_m) {
        return DistanceQuery {
            min_distance_m: f64::NAN,
            source_triangle: None,
            sign: SignedStatus::Unknown,
            unknown_coverage: 1.0,
            capability,
        };
    }

    let p_local = collider.transform.inverse_transform_point(point_m);
    if !is_finite3(p_local) {
        return unknown_distance(capability, f64::NAN);
    }

    match &collider.surface {
        ValidatedSurface::ClosedSolid {
            vertices,
            triangles,
            expected_inward,
        } => {
            let Some((tri_idx, closest, dist, feat)) =
                closest_mesh_query(p_local, vertices, triangles)
            else {
                return unknown_distance(capability, f64::NAN);
            };
            if dist <= EPS_SURFACE {
                return DistanceQuery {
                    min_distance_m: 0.0,
                    source_triangle: Some(tri_idx as u32),
                    sign: SignedStatus::OnSurface,
                    unknown_coverage: 0.0,
                    capability,
                };
            }
            let Some(n) = feature_pseudo_normal(vertices, triangles, tri_idx, feat) else {
                return unknown_distance(capability, dist);
            };
            let d = dot3(sub3(p_local, closest), n);
            if !d.is_finite() {
                return unknown_distance(capability, f64::NAN);
            }
            if d.abs() <= EPS_SURFACE {
                return unknown_distance(capability, dist);
            }
            let is_inside = if *expected_inward { d > 0.0 } else { d < 0.0 };
            let (sign, signed_dist) = if is_inside {
                (SignedStatus::Inside, -dist)
            } else {
                (SignedStatus::Outside, dist)
            };
            DistanceQuery {
                min_distance_m: signed_dist,
                source_triangle: Some(tri_idx as u32),
                sign,
                unknown_coverage: 0.0,
                capability,
            }
        }
        ValidatedSurface::OpenSingleSided {
            vertices,
            triangles,
            contact_normal_sign,
            valid_domain_bounds,
        } => {
            let Some((tri_idx, closest, dist, feat)) =
                closest_mesh_query(p_local, vertices, triangles)
            else {
                return unknown_distance(capability, f64::NAN);
            };
            if !in_bounds(p_local, *valid_domain_bounds) {
                return DistanceQuery {
                    min_distance_m: dist,
                    source_triangle: Some(tri_idx as u32),
                    sign: SignedStatus::Unknown,
                    unknown_coverage: 1.0,
                    capability,
                };
            }
            if dist <= EPS_SURFACE {
                return DistanceQuery {
                    min_distance_m: 0.0,
                    source_triangle: Some(tri_idx as u32),
                    sign: SignedStatus::OnSurface,
                    unknown_coverage: 0.0,
                    capability,
                };
            }
            let Some(n) = feature_pseudo_normal(vertices, triangles, tri_idx, feat) else {
                return unknown_distance(capability, dist);
            };
            let d = dot3(sub3(p_local, closest), n);
            if !open_ties_agree(p_local, vertices, triangles, dist, n, d) {
                return unknown_distance(capability, dist);
            }
            let d = d * *contact_normal_sign;
            let (sign, signed_dist) = if d < 0.0 {
                (SignedStatus::Inside, -dist)
            } else {
                (SignedStatus::Outside, dist)
            };
            DistanceQuery {
                min_distance_m: signed_dist,
                source_triangle: Some(tri_idx as u32),
                sign,
                unknown_coverage: 0.0,
                capability,
            }
        }
        ValidatedSurface::ThinSheet {
            vertices,
            triangles,
            half_thickness_m,
            valid_domain_bounds,
        } => {
            let Some((tri_idx, _closest, dist, _feat)) =
                closest_mesh_query(p_local, vertices, triangles)
            else {
                return unknown_distance(capability, f64::NAN);
            };
            let signed = dist - *half_thickness_m;
            if !signed.is_finite() {
                return unknown_distance(capability, f64::NAN);
            }
            if !in_bounds(p_local, *valid_domain_bounds) {
                return DistanceQuery {
                    min_distance_m: signed.max(0.0),
                    source_triangle: Some(tri_idx as u32),
                    sign: SignedStatus::Unknown,
                    unknown_coverage: 1.0,
                    capability,
                };
            }
            let (sign, out_dist) = if signed.abs() <= EPS_SURFACE {
                (SignedStatus::OnSurface, 0.0)
            } else if signed > 0.0 {
                (SignedStatus::Outside, signed)
            } else {
                (SignedStatus::Inside, signed)
            };
            DistanceQuery {
                min_distance_m: out_dist,
                source_triangle: Some(tri_idx as u32),
                sign,
                unknown_coverage: 0.0,
                capability,
            }
        }
        ValidatedSurface::AnalyticPlane {
            origin,
            normal,
            valid_domain_bounds,
        } => {
            let signed = dot3(sub3(p_local, *origin), *normal);
            if !signed.is_finite() {
                return unknown_distance(capability, f64::NAN);
            }
            if let Some(bounds) = valid_domain_bounds
                && !in_bounds(p_local, *bounds)
            {
                return DistanceQuery {
                    min_distance_m: signed.abs(),
                    source_triangle: None,
                    sign: SignedStatus::Unknown,
                    unknown_coverage: 1.0,
                    capability,
                };
            }
            let (sign, out_dist) = if signed.abs() <= EPS_SURFACE {
                (SignedStatus::OnSurface, 0.0)
            } else if signed > 0.0 {
                (SignedStatus::Outside, signed)
            } else {
                (SignedStatus::Inside, signed)
            };
            DistanceQuery {
                min_distance_m: out_dist,
                source_triangle: None,
                sign,
                unknown_coverage: 0.0,
                capability,
            }
        }
        ValidatedSurface::AnalyticBox { min, max, .. } => {
            let center = [
                0.5 * min[0] + 0.5 * max[0],
                0.5 * min[1] + 0.5 * max[1],
                0.5 * min[2] + 0.5 * max[2],
            ];
            let half = [
                0.5 * max[0] - 0.5 * min[0],
                0.5 * max[1] - 0.5 * min[1],
                0.5 * max[2] - 0.5 * min[2],
            ];
            let q = [
                (p_local[0] - center[0]).abs() - half[0],
                (p_local[1] - center[1]).abs() - half[1],
                (p_local[2] - center[2]).abs() - half[2],
            ];
            if !is_finite3(q) {
                return unknown_distance(capability, f64::NAN);
            }
            let outside_vec = [q[0].max(0.0), q[1].max(0.0), q[2].max(0.0)];
            let outside_dist = norm3(outside_vec);
            let inside_dist = q[0].max(q[1]).max(q[2]).min(0.0);
            let signed = outside_dist + inside_dist;
            if !signed.is_finite() {
                return unknown_distance(capability, f64::NAN);
            }
            let (sign, out_dist) = if signed.abs() <= EPS_SURFACE {
                (SignedStatus::OnSurface, 0.0)
            } else if signed > 0.0 {
                (SignedStatus::Outside, signed)
            } else {
                (SignedStatus::Inside, signed)
            };
            DistanceQuery {
                min_distance_m: out_dist,
                source_triangle: None,
                sign,
                unknown_coverage: 0.0,
                capability,
            }
        }
    }
}

/// Evaluates a batch of world-space points against a validated collider.
pub fn query_points(collider: &ValidatedCollider, points_m: &[[f64; 3]]) -> PointBatchReport {
    if points_m.is_empty() {
        return PointBatchReport {
            queries: Vec::new(),
            min_distance_m: None,
            unknown_coverage: 0.0,
        };
    }
    let mut queries = Vec::with_capacity(points_m.len());
    let mut min_dist = f64::INFINITY;
    let mut unknown_count = 0usize;

    for &pt in points_m {
        let q = query_point(collider, pt);
        if q.sign == SignedStatus::Unknown {
            unknown_count += 1;
        }
        if q.min_distance_m.is_finite() && q.min_distance_m < min_dist {
            min_dist = q.min_distance_m;
        }
        queries.push(q);
    }

    PointBatchReport {
        queries,
        min_distance_m: if min_dist.is_finite() {
            Some(min_dist)
        } else {
            None
        },
        unknown_coverage: unknown_count as f64 / points_m.len() as f64,
    }
}
