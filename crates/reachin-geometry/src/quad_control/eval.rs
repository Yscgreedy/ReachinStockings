//! Native Q1 bilinear interpolation, UV inversion, and diagonal-invariant
//! strain evaluation over control quads and remaining triangles (B4, #422).

use std::collections::HashMap;

use glam::{DVec2, DVec3, Vec2, Vec3, Vec4};
use reachin_core::strain::{Reference, Strain};

use crate::{
    GarmentVertex, GeneratedMesh,
    quad_control::{
        BuiltControlMesh, ControlMesh, ControlZone,
    },
    strain,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvalError {
    InvalidParameter,
    InvalidReference,
    NonFiniteInput,
    DegenerateChart,
    DegenerateSurface,
    OutsideQuad,
    ConvergenceFailed,
    VertexCountMismatch,
    InvalidIndex,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadSample {
    pub position_m: DVec3,
    pub normal: DVec3,
    pub hoop_vec: DVec3,
    pub axial_vec: DVec3,
    pub strain: Strain,
}

fn validate_reference(reference: Reference) -> Result<DVec2, EvalError> {
    let m = DVec2::new(
        f64::from(reference.metres[0]),
        f64::from(reference.metres[1]),
    );
    if !m.x.is_finite() || !m.y.is_finite() || m.x <= 0.0 || m.y <= 0.0 || !(m.x * m.y).is_finite() {
        return Err(EvalError::InvalidReference);
    }
    Ok(m)
}

fn uv_is_strictly_convex(uvs: [DVec2; 4]) -> bool {
    let orientation = (uvs[2] - uvs[0]).perp_dot(uvs[3] - uvs[1]);
    if !orientation.is_finite() || orientation.abs() <= 1e-18 {
        return false;
    }
    (0..4).all(|i| {
        let next = (i + 1) % 4;
        let prev = (i + 3) % 4;
        let c = (uvs[next] - uvs[i]).perp_dot(uvs[prev] - uvs[i]) * orientation;
        c.is_finite() && c > 0.0
    })
}

fn eval_q1_uv(uvs: [DVec2; 4], xi: f64, eta: f64) -> (DVec2, DVec2, DVec2) {
    let uv = uvs[0].lerp(uvs[1], xi).lerp(uvs[3].lerp(uvs[2], xi), eta);
    let d_xi = (uvs[1] - uvs[0]).lerp(uvs[2] - uvs[3], eta);
    let d_eta = (uvs[3] - uvs[0]).lerp(uvs[2] - uvs[1], xi);
    (uv, d_xi, d_eta)
}

/// Evaluate exact isoparametric Q1 position, normal, material derivatives, and
/// 4-channel strain at `(xi, eta) ∈ [0, 1]²`.
pub fn eval_quad_q1(
    positions: [DVec3; 4],
    uvs: [DVec2; 4],
    reference: Reference,
    xi: f64,
    eta: f64,
) -> Result<QuadSample, EvalError> {
    if !xi.is_finite() || !eta.is_finite() || !(0.0..=1.0).contains(&xi) || !(0.0..=1.0).contains(&eta) {
        return Err(EvalError::InvalidParameter);
    }
    if positions.iter().any(|p| !p.is_finite()) || uvs.iter().any(|u| !u.is_finite()) {
        return Err(EvalError::NonFiniteInput);
    }
    let scale = validate_reference(reference)?;

    let position_m = positions[0]
        .lerp(positions[1], xi)
        .lerp(positions[3].lerp(positions[2], xi), eta);
    let dp_dxi = (positions[1] - positions[0]).lerp(positions[2] - positions[3], eta);
    let dp_deta = (positions[3] - positions[0]).lerp(positions[2] - positions[1], xi);

    let m_uv = uvs.map(|u| u * scale);
    let (_, dm_dxi, dm_deta) = eval_q1_uv(m_uv, xi, eta);
    let det = dm_dxi.perp_dot(dm_deta);
    let dm_scale = dm_dxi.length() * dm_deta.length();
    if !det.is_finite() || !dm_scale.is_finite() || det.abs() <= 1e-12 * dm_scale {
        return Err(EvalError::DegenerateChart);
    }

    let hoop_vec = (dp_dxi * dm_deta.y - dp_deta * dm_dxi.y) / det;
    let axial_vec = (dp_deta * dm_dxi.x - dp_dxi * dm_deta.x) / det;

    let raw_n = dp_dxi.cross(dp_deta);
    let raw_n_len = raw_n.length();
    if !raw_n_len.is_finite() || raw_n_len <= 1e-12 {
        return Err(EvalError::DegenerateSurface);
    }
    let normal = raw_n / raw_n_len;

    let hoop = hoop_vec.length();
    let axial = axial_vec.length();
    let area = hoop_vec.cross(axial_vec).length();
    let shear = (hoop_vec.dot(axial_vec) / (hoop * axial)).clamp(-1.0, 1.0);
    if ![hoop, axial, area, shear].iter().all(|x| (*x as f32).is_finite())
        || hoop.min(axial) < 1e-5
        || area <= 1e-5 * hoop * axial
    {
        return Err(EvalError::DegenerateSurface);
    }

    Ok(QuadSample {
        position_m,
        normal,
        hoop_vec,
        axial_vec,
        strain: Strain {
            hoop: hoop as f32,
            axial: axial as f32,
            shear: shear as f32,
            area: area as f32,
        },
    })
}

/// Invert a target UV coordinate back to `(xi, eta) ∈ [0, 1]²` inside a
/// strictly convex quad chart. Uses an exact affine solve for parallelograms
/// and damped Newton-Raphson for general curved/trapezoidal quads.
pub fn invert_quad_uv(uvs: [DVec2; 4], target_uv: DVec2) -> Result<[f64; 2], EvalError> {
    if uvs.iter().any(|u| !u.is_finite()) || !target_uv.is_finite() {
        return Err(EvalError::NonFiniteInput);
    }
    if !uv_is_strictly_convex(uvs) {
        return Err(EvalError::DegenerateChart);
    }

    let a = uvs[1] - uvs[0];
    let b = uvs[3] - uvs[0];
    let c = uvs[2] - uvs[3] - a;
    let scale = a.length().max(b.length()).max(1e-12);
    let tol = 1e-11 * scale;
    const PARAM_EPS: f64 = 1e-9;

    let finish = |xi: f64, eta: f64| -> Result<[f64; 2], EvalError> {
        if !xi.is_finite() || !eta.is_finite() {
            return Err(EvalError::ConvergenceFailed);
        }
        if xi < -PARAM_EPS || eta < -PARAM_EPS || xi > 1.0 + PARAM_EPS || eta > 1.0 + PARAM_EPS {
            return Err(EvalError::OutsideQuad);
        }
        Ok([xi.clamp(0.0, 1.0), eta.clamp(0.0, 1.0)])
    };

    if c.length() <= 1e-12 * scale {
        let det = a.perp_dot(b);
        if !det.is_finite() || det.abs() <= 1e-18 * scale * scale {
            return Err(EvalError::DegenerateChart);
        }
        let d = target_uv - uvs[0];
        return finish(d.perp_dot(b) / det, a.perp_dot(d) / det);
    }

    let (mut xi, mut eta) = (0.5, 0.5);
    for _ in 0..16 {
        let (uv, d_xi, d_eta) = eval_q1_uv(uvs, xi, eta);
        let r = uv - target_uv;
        let r_len = r.length();
        if r_len <= tol {
            return finish(xi, eta);
        }
        let det = d_xi.perp_dot(d_eta);
        if !det.is_finite() || det.abs() <= 1e-18 * scale * scale {
            return Err(EvalError::DegenerateChart);
        }
        let step_xi = -r.perp_dot(d_eta) / det;
        let step_eta = -d_xi.perp_dot(r) / det;
        if !step_xi.is_finite() || !step_eta.is_finite() {
            return Err(EvalError::ConvergenceFailed);
        }

        let mut alpha = 1.0;
        let mut accepted = false;
        while alpha >= 1.0 / 64.0 {
            let nx = xi + alpha * step_xi;
            let ny = eta + alpha * step_eta;
            let (nuv, _, _) = eval_q1_uv(uvs, nx, ny);
            if (nuv - target_uv).length() < r_len {
                xi = nx;
                eta = ny;
                accepted = true;
                break;
            }
            alpha *= 0.5;
        }
        if !accepted {
            xi += alpha * step_xi;
            eta += alpha * step_eta;
        }
    }

    let (uv, _, _) = eval_q1_uv(uvs, xi, eta);
    if (uv - target_uv).length() <= tol {
        finish(xi, eta)
    } else {
        Err(EvalError::ConvergenceFailed)
    }
}

/// Evaluate exact Q1 strain at a target UV coordinate inside a convex quad.
pub fn eval_quad_q1_at_uv(
    positions: [DVec3; 4],
    uvs: [DVec2; 4],
    reference: Reference,
    target_uv: DVec2,
) -> Result<QuadSample, EvalError> {
    let [xi, eta] = invert_quad_uv(uvs, target_uv)?;
    eval_quad_q1(positions, uvs, reference, xi, eta)
}

/// Evaluate strain over a triangle using double precision consistent with [`eval_quad_q1`].
pub fn eval_triangle_strain(
    positions: [DVec3; 3],
    uvs: [DVec2; 3],
    reference: Reference,
) -> Result<Strain, EvalError> {
    if positions.iter().any(|p| !p.is_finite()) || uvs.iter().any(|u| !u.is_finite()) {
        return Err(EvalError::NonFiniteInput);
    }
    let scale = validate_reference(reference)?;
    let a = (uvs[1] - uvs[0]) * scale;
    let b = (uvs[2] - uvs[0]) * scale;
    let det = a.perp_dot(b);
    if !det.is_finite() || det.abs() <= 1e-12 * a.length() * b.length() {
        return Err(EvalError::DegenerateChart);
    }
    let x = positions[1] - positions[0];
    let y = positions[2] - positions[0];
    let u = (x * b.y - y * a.y) / det;
    let v = (y * a.x - x * b.x) / det;
    let hoop = u.length();
    let axial = v.length();
    let area = u.cross(v).length();
    let shear = (u.dot(v) / (hoop * axial)).clamp(-1.0, 1.0);
    if ![hoop, axial, area, shear].iter().all(|n| (*n as f32).is_finite())
        || hoop.min(axial) < 1e-5
        || area <= 1e-5 * hoop * axial
    {
        return Err(EvalError::DegenerateSurface);
    }
    Ok(Strain {
        hoop: hoop as f32,
        axial: axial as f32,
        shear: shear as f32,
        area: area as f32,
    })
}

/// Area-weighted per-vertex unit-UV metrics computed directly from native Q1
/// control quads and remaining triangles. Completely independent of each
/// control quad's backing AC/BD triangulation diagonal.
pub fn control_vertex_metrics(
    mesh: &GeneratedMesh,
    control: &ControlMesh,
    posed: Option<&[GarmentVertex]>,
) -> Result<Vec<[f32; 4]>, EvalError> {
    let source_verts = match posed {
        Some(slice) if slice.len() == mesh.vertices.len() => slice,
        Some(_) => return Err(EvalError::VertexCountMismatch),
        None => &mesh.vertices,
    };
    let (tris, tail) = mesh.indices.as_chunks::<3>();
    if !tail.is_empty() {
        return Err(EvalError::InvalidIndex);
    }

    // Group periodic seam copies using the immutable rest mesh, matching strain::vertex_metrics.
    let mut shared = HashMap::new();
    let mut sums = vec![(Vec4::ZERO, 0.0_f64); mesh.vertices.len()];
    let ids: Vec<usize> = mesh
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let key = (
                v.position.map(f32::to_bits),
                (v.uv[0].rem_euclid(1.0) * 1e6).round() as u32,
                v.uv[1].to_bits(),
            );
            *shared.entry(key).or_insert(i)
        })
        .collect();

    let unit_ref = Reference {
        metres: [1.0; 2],
        frequency: [1.0; 2],
    };
    let params = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];

    for q in &control.quads {
        for &vid in &q.corners {
            if vid as usize >= mesh.vertices.len() {
                return Err(EvalError::InvalidIndex);
            }
        }
        let positions = q
            .corners
            .map(|i| DVec3::from(source_verts[i as usize].position.map(f64::from)));
        let uvs = q
            .corners
            .map(|i| DVec2::from(mesh.vertices[i as usize].uv.map(f64::from)));
        for (corner_idx, &(xi, eta)) in params.iter().enumerate() {
            let sample = eval_quad_q1(positions, uvs, unit_ref, xi, eta)?;
            let (_, du, dv) = eval_q1_uv(uvs, xi, eta);
            let weight = du.perp_dot(dv).abs();
            if !weight.is_finite() || weight <= 0.0 {
                return Err(EvalError::DegenerateChart);
            }
            let (acc, w_sum) = &mut sums[ids[q.corners[corner_idx] as usize]];
            *acc += Vec4::new(
                sample.strain.hoop,
                sample.strain.axial,
                sample.strain.shear,
                sample.strain.area,
            ) * weight as f32;
            *w_sum += weight;
        }
    }

    for &ti in &control.remaining_triangles {
        let tri = *tris.get(ti).ok_or(EvalError::InvalidIndex)?;
        for &vid in &tri {
            if vid as usize >= mesh.vertices.len() {
                return Err(EvalError::InvalidIndex);
            }
        }
        let p = tri.map(|i| Vec3::from_array(source_verts[i as usize].position));
        let uv = tri.map(|i| Vec2::from_array(mesh.vertices[i as usize].uv));
        let Some(s) = strain::triangle(p, uv, unit_ref) else {
            continue;
        };
        let uv_d = uv.map(|v| v.as_dvec2());
        let weight = 0.5 * (uv_d[1] - uv_d[0]).perp_dot(uv_d[2] - uv_d[0]).abs();
        if !weight.is_finite() || weight <= 0.0 {
            continue;
        }
        let vec = Vec4::new(s.hoop, s.axial, s.shear, s.area) * weight as f32;
        for vid in tri {
            let (acc, w_sum) = &mut sums[ids[vid as usize]];
            *acc += vec;
            *w_sum += weight;
        }
    }

    Ok(ids
        .into_iter()
        .map(|i| {
            let (acc, w_sum) = sums[i];
            if w_sum > 0.0 {
                (acc / w_sum as f32).to_array()
            } else {
                [0.0; 4]
            }
        })
        .collect())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ZoneStrainStats {
    pub samples: usize,
    pub mean_abs_ac_bd: [f64; 4],
    pub mean_abs_ac_q1: [f64; 4],
    pub mean_abs_bd_q1: [f64; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControlStrainComparison {
    pub shaft: ZoneStrainStats,
    pub cuff: ZoneStrainStats,
    pub rejected_samples: usize,
}

fn strain_array(s: Strain) -> [f64; 4] {
    [
        f64::from(s.hoop),
        f64::from(s.axial),
        f64::from(s.shear),
        f64::from(s.area),
    ]
}

// Compare signs on each diagonal, using actual material coordinates.
pub(super) fn split_triangles_at_uv(uvs: [DVec2; 4], target: DVec2) -> ([usize; 3], [usize; 3]) {
    let same_side = |a: usize, b: usize, c: usize| {
        let edge = uvs[b] - uvs[a];
        edge.perp_dot(target - uvs[a]).signum()
            == edge.perp_dot(uvs[c] - uvs[a]).signum()
    };
    let ac = if same_side(0, 2, 1) { [0, 1, 2] } else { [0, 2, 3] };
    let bd = if same_side(1, 3, 0) { [0, 1, 3] } else { [1, 2, 3] };
    (ac, bd)
}

/// Compare native Q1 strain against AC-split and BD-split triangle strain at
/// the four canonical interior material points of every control quad.
pub fn compare_quad_vs_triangle_splits(
    built: &BuiltControlMesh,
    reference: Reference,
    posed: Option<&[GarmentVertex]>,
) -> Result<ControlStrainComparison, EvalError> {
    let source_verts = match posed {
        Some(slice) if slice.len() == built.mesh.vertices.len() => slice,
        Some(_) => return Err(EvalError::VertexCountMismatch),
        None => &built.mesh.vertices,
    };
    validate_reference(reference)?;

    const POINTS: [[f64; 2]; 4] = [[0.5, 0.25], [0.75, 0.5], [0.5, 0.75], [0.25, 0.5]];
    let mut shaft_acc = [[0.0_f64; 4]; 3];
    let mut cuff_acc = [[0.0_f64; 4]; 3];
    let mut shaft_count = 0usize;
    let mut cuff_count = 0usize;
    let mut rejected_samples = 0usize;

    for (qi, q) in built.control.quads.iter().enumerate() {
        if q.corners.iter().any(|&i| i as usize >= source_verts.len()) {
            return Err(EvalError::InvalidIndex);
        }
        let positions = q
            .corners
            .map(|i| DVec3::from(source_verts[i as usize].position.map(f64::from)));
        let uvs = q
            .corners
            .map(|i| DVec2::from(built.mesh.vertices[i as usize].uv.map(f64::from)));
        let zone = built.quad_zones.get(qi).copied().unwrap_or(ControlZone::Shaft);

        for [xi, eta] in POINTS {
            let q_sample = eval_quad_q1(positions, uvs, reference, xi, eta)?;
            if !uv_is_strictly_convex(uvs) {
                return Err(EvalError::DegenerateChart);
            }
            let (target, _, _) = eval_q1_uv(uvs, xi, eta);
            let (ac_ids, bd_ids) = split_triangles_at_uv(uvs, target);
            let (Ok(ac), Ok(bd)) = (
                eval_triangle_strain(ac_ids.map(|i| positions[i]), ac_ids.map(|i| uvs[i]), reference),
                eval_triangle_strain(bd_ids.map(|i| positions[i]), bd_ids.map(|i| uvs[i]), reference),
            ) else {
                rejected_samples += 1;
                continue;
            };
            let qa = strain_array(q_sample.strain);
            let aa = strain_array(ac);
            let ba = strain_array(bd);
            let (acc, count) = if zone == ControlZone::Cuff {
                (&mut cuff_acc, &mut cuff_count)
            } else {
                (&mut shaft_acc, &mut shaft_count)
            };
            for k in 0..4 {
                acc[0][k] += (aa[k] - ba[k]).abs();
                acc[1][k] += (aa[k] - qa[k]).abs();
                acc[2][k] += (ba[k] - qa[k]).abs();
            }
            *count += 1;
        }
    }

    let finalize = |acc: [[f64; 4]; 3], samples: usize| {
        if samples == 0 {
            return ZoneStrainStats::default();
        }
        let inv = 1.0 / samples as f64;
        ZoneStrainStats {
            samples,
            mean_abs_ac_bd: acc[0].map(|x| x * inv),
            mean_abs_ac_q1: acc[1].map(|x| x * inv),
            mean_abs_bd_q1: acc[2].map(|x| x * inv),
        }
    };

    Ok(ControlStrainComparison {
        shaft: finalize(shaft_acc, shaft_count),
        cuff: finalize(cuff_acc, cuff_count),
        rejected_samples,
    })
}
