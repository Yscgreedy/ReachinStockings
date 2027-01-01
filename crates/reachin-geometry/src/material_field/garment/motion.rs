//! Opt-in sparse transport of material detail on a deformed render LOD.
//! Keep the true surface hit separate from the reconstructed reference point.
//! Never use the off-surface detail estimate for collision or clearance.
use super::*;
use crate::{GarmentVertex, stitch_tracking::MaterialPoint};
use glam::DMat3;

#[derive(Debug, Clone, Copy)]
pub struct TrackedPoint {
    pub surface_m: DVec3,
    pub detail_m: DVec3,
    /// Unit directions transported from LOD0. Do not infer strain from them.
    pub hoop: DVec3,
    pub axial: DVec3,
    /// Fractional needle and course phase, before any texture filtering.
    pub phase: DVec2,
}

pub struct MotionBinding {
    target: Destination,
    count: usize,
    ids: [u32; 3],
    ring: Vec<Constraint>,
    local_offset: DVec3,
    local_axes: [DVec3; 2],
    phase: DVec2,
}

fn position(p: [DVec3; 3], w: [f64; 3]) -> DVec3 {
    p[0] * w[0] + p[1] * w[1] + p[2] * w[2]
}

fn corners(ids: [u32; 3], v: &[GarmentVertex]) -> [DVec3; 3] {
    ids.map(|i| DVec3::from(v[i as usize].position.map(f64::from)))
}

// Rigid part of the deformation restricted to the reference tangent plane.
// Use both edges so the result is independent of which edge was listed first.
fn basis([p, q, r]: [DVec3; 3]) -> Result<DMat3, FieldError> {
    let a = q - p;
    let b = r - p;
    let n = a.cross(b);
    if !n.is_finite() || n.length() <= 1e-10 * a.length_squared().max(b.length_squared()) {
        return Err(FieldError::DegenerateSurface);
    }
    Ok(DMat3::from_cols(a, b, n.normalize()))
}

fn phase(point: &MaterialPoint) -> DVec2 {
    let (n, c) = match point {
        MaterialPoint::Leg(m) => (m.reference.address.needle, m.reference.address.course),
        MaterialPoint::Patch(m) => (m.needle, m.course),
    };
    DVec2::new(n.fraction, c.fraction)
}

// The local material axes of the containing region, including clipped and
// lifted seam triangles. Millimetres and positive axis scales cancel here.
fn axes(
    g: &Garment,
    face: usize,
    p: [DVec3; 3],
    point: &MaterialPoint,
) -> Result<[DVec3; 2], FieldError> {
    let (xyz, uv) = match (&g.faces(Level::Base)[face].coverage, point) {
        (Coverage::Panel(c), MaterialPoint::Patch(_)) => (
            p,
            c.each_ref().map(|v| DVec2::from_array(v.declared_rest_mm)),
        ),
        (Coverage::Leg(parts), MaterialPoint::Leg(m)) => {
            let piece = parts
                .iter()
                .find(|s| g.charts[s.chart].chart.identity() == &m.reference.address.chart)
                .ok_or(FieldError::Outside)?;
            // Within a band the transform is affine on the entire raw face.
            let xyz = piece.barycentric.map(|w| position(p, w.to_array()));
            let mut uv = [DVec2::ZERO; 3];
            for (dst, c) in uv.iter_mut().zip(&piece.reference.corners) {
                let s = g.charts[piece.chart].chart.project(c)?;
                *dst = DVec2::from_array(s.canonical_uv) + DVec2::X * f64::from(c.u_winding);
            }
            (xyz, uv)
        }
        _ => return Err(FieldError::Outside),
    };
    let a = uv[1] - uv[0];
    let b = uv[2] - uv[0];
    let det = a.perp_dot(b);
    let x = xyz[1] - xyz[0];
    let y = xyz[2] - xyz[0];
    let d = [(x * b.y - y * a.y) / det, (y * a.x - x * b.x) / det];
    if d.iter().any(|v| !v.is_finite() || v.length_squared() == 0.) {
        return Err(FieldError::DegenerateSurface);
    }
    Ok(d.map(|v| v.normalize()))
}

// Area-weighted differential of the target one-ring in a common frame.
// Each face contributes its affine tangent map and unit normal; corners
// across a chart cut never contribute. No previous frame is required.
struct Constraint {
    ids: [u32; 3],
    map: DMat3,
}

fn same_chart(c: &Coverage, p: &MaterialPoint) -> bool {
    match (c, p) {
        (Coverage::Leg(parts), MaterialPoint::Leg(m)) => parts
            .iter()
            .any(|p| p.reference.corners[0].address.chart == m.reference.address.chart),
        (Coverage::Panel(c), MaterialPoint::Patch(m)) => c[0].chart == m.chart,
        _ => false,
    }
}

impl Transfer<'_> {
    /// Bind once, before deformation. The offset is stored in the target
    /// face frame, independently of the source mesh for all later frames.
    pub fn bind_motion(
        &self,
        face: usize,
        weights: [f64; 3],
        allow_approximate: bool,
    ) -> Result<MotionBinding, FieldError> {
        let target = self.map(face, weights, allow_approximate)?;
        let g = self.garment;
        let base = g.mesh(Level::Base);
        let mesh = g.mesh(self.target);
        let from = corners(base.indices.as_chunks::<3>().0[face], &base.vertices);
        let ids = mesh.indices.as_chunks::<3>().0[target.face];
        let to = corners(ids, &mesh.vertices);
        let point = g.lookup(Level::Base, face, weights)?;
        let offset = position(from, weights) - position(to, target.weights);
        let reference = basis(to)?;
        let x = reference.x_axis.normalize();
        let z = reference.z_axis;
        let frame = DMat3::from_cols(x, z.cross(x), z);
        let mut faces: Vec<_> = ids
            .iter()
            .flat_map(|&id| self.incident[id as usize].iter().copied())
            .collect();
        faces.sort_unstable();
        faces.dedup();
        let mut ring = Vec::new();
        for f in faces {
            if !same_chart(&g.faces(self.target)[f].coverage, &point) {
                continue;
            }
            let tri = mesh.indices.as_chunks::<3>().0[f];
            let Ok(rest) = basis(corners(tri, &mesh.vertices)) else {
                continue;
            };
            let weight = rest.determinant();
            ring.push(Constraint {
                ids: tri,
                map: rest.inverse() * frame * weight,
            });
        }
        Ok(MotionBinding {
            target,
            count: mesh.vertices.len(),
            ids,
            local_offset: frame.transpose() * offset,
            local_axes: axes(g, face, from, &point)?.map(|v| frame.transpose() * v),
            phase: phase(&point),
            ring,
        })
    }
}

impl MotionBinding {
    pub fn destination(&self) -> Destination {
        self.target
    }

    /// The posed buffer must preserve the original target vertex order.
    pub fn evaluate(&self, posed: &[GarmentVertex]) -> Result<TrackedPoint, FieldError> {
        if posed.len() != self.count {
            return Err(FieldError::InvalidSource);
        }
        let p = corners(self.ids, posed);
        basis(p)?;
        let mut deformed = DMat3::ZERO;
        for c in &self.ring {
            let posed_basis = basis(corners(c.ids, posed))?;
            deformed += posed_basis * c.map;
        }
        let z = deformed
            .x_axis
            .cross(deformed.y_axis)
            .try_normalize()
            .ok_or(FieldError::DegenerateSurface)?;
        // In-plane polar rotation of the 3x2 tangent map.
        let x = (deformed.x_axis + deformed.y_axis.cross(z))
            .try_normalize()
            .ok_or(FieldError::DegenerateSurface)?;
        let rotation = DMat3::from_cols(x, z.cross(x), z);
        let surface_m = position(p, self.target.weights);
        Ok(TrackedPoint {
            surface_m,
            detail_m: surface_m + rotation * self.local_offset,
            hoop: (deformed * self.local_axes[0])
                .try_normalize()
                .ok_or(FieldError::DegenerateSurface)?,
            axial: (deformed * self.local_axes[1])
                .try_normalize()
                .ok_or(FieldError::DegenerateSurface)?,
            phase: self.phase,
        })
    }
}

#[cfg(test)]
mod tests;
