//! Sparse, opt-in material sampling (#422). The producer supplies a relaxed
//! stitch chart and source cells once. A posed source vertex buffer supplies
//! only positions. Render indices, UVs, normals and tessellation never enter
//! the evaluation. This diagnostic API requires caller-supplied cells and
//! charts; it does not assign automatic production material addresses.
//! See [`garment`] for the opt-in nominal whole-garment chart producer.
pub mod garment;
use crate::{
    GarmentVertex,
    quad_control::{ControlError, ControlSourceIndex},
    strain::triangle,
};
use glam::{DVec2, DVec3, Vec2, Vec3};
use reachin_body::LegSide;
use reachin_core::{
    stitch_chart::{
        ChartError, PatchKind, ReferenceCorner, StitchChart, TriangleReference, UParity,
    },
    strain::{Reference, Strain},
};

/// Local grouping for control extraction only. Never substitutes for the
/// versioned identity and rest pattern on a ReferenceCorner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FaceDomain {
    pub chart: u32,
    pub side: LegSide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldError {
    Chart(ChartError),
    InvalidSource,
    NonAffineChart,
    Outside,
    Ambiguous,
    DegenerateSurface,
}

impl From<ChartError> for FieldError {
    fn from(value: ChartError) -> Self {
        Self::Chart(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Triangle(usize),
    Quad([usize; 2]),
}

#[derive(Debug)]
pub struct Sample {
    pub source: Source,
    pub position_m: DVec3,
    /// Derivatives per relaxed metre, including stretch. Not orthogonalized.
    pub hoop: DVec3,
    pub axial: DVec3,
    pub strain: Strain,
}

#[derive(Debug)]
struct Cell {
    // A material band may clip the physical source face. Rows are the
    // original triangle barycentrics of the three virtual corners.
    clip: Option<Box<[DVec3; 3]>>,
    source: Source,
    ids: [u32; 4],
    origin: ReferenceCorner,
    a: DVec2,
    b: DVec2,
}

/// One field per chart. Source IDs refer to the original posed buffer, even
/// when a consumer uses an entirely different render topology.
pub struct MaterialField<'a> {
    mesh: &'a crate::GeneratedMesh,
    domain: FaceDomain,
    chart: StitchChart,
    cells: Vec<Cell>,
    // Lazy immutable source validation, reused for all sparse quad bindings.
    // Triangle-only fields never need to build this index.
    control_source: Option<Result<ControlSourceIndex, ControlError>>,
    vertex_count: usize,
}

impl<'a> MaterialField<'a> {
    pub fn new(chart: StitchChart, key: u32, mesh: &'a crate::GeneratedMesh) -> Self {
        let side = match chart.identity().side {
            reachin_core::leg_override::LegSide::Left => LegSide::Left,
            reachin_core::leg_override::LegSide::Right => LegSide::Right,
        };
        Self {
            mesh,
            domain: FaceDomain { chart: key, side },
            chart,
            cells: Vec::new(),
            control_source: None,
            vertex_count: mesh.vertices.len(),
        }
    }

    // Subtract integer turns before converting to floating point. In
    // particular, a sample one winding away is never snapped onto this cell.
    fn delta(&self, origin: &ReferenceCorner, target: &ReferenceCorner) -> DVec2 {
        let rest = self.chart.rest();
        let n = f64::from(rest.needles.get());
        let a = &origin.address;
        let b = &target.address;
        let u = f64::from(target.u_winding - origin.u_winding) * n
            + (f64::from(b.needle.index) - f64::from(a.needle.index))
            + (b.needle.fraction - a.needle.fraction);
        let v = (f64::from(b.course.index) - f64::from(a.course.index))
            + (b.course.fraction - a.course.fraction);
        DVec2::new(
            u / n * rest.dimensions.circumference_mm,
            v / f64::from(rest.courses.get()) * rest.dimensions.length_mm,
        ) * 0.001
    }

    fn validate_ids(&self, ids: &[u32]) -> Result<(), FieldError> {
        if ids
            .iter()
            .enumerate()
            .any(|(i, &v)| v as usize >= self.vertex_count || ids[..i].contains(&v))
        {
            return Err(FieldError::InvalidSource);
        }
        Ok(())
    }

    /// Fixed physical triangle fallback, including meshes without any quads.
    pub fn add_triangle(
        &mut self,
        face: usize,
        expected_vertices: [u32; 3],
        domain: FaceDomain,
        reference: &TriangleReference,
    ) -> Result<(), FieldError> {
        let ids = *self
            .mesh
            .indices
            .as_chunks::<3>()
            .0
            .get(face)
            .ok_or(FieldError::InvalidSource)?;
        if domain != self.domain || ids != expected_vertices {
            return Err(FieldError::InvalidSource);
        }
        self.validate_ids(&ids)?;
        self.chart
            .lookup(reference, [1., 0., 0.], UParity::Native)?;
        let [o, u, v] = &reference.corners;
        self.cells.push(Cell {
            clip: None,
            source: Source::Triangle(face),
            ids: [ids[0], ids[1], ids[2], ids[2]],
            origin: o.clone(),
            a: self.delta(o, u),
            b: self.delta(o, v),
        });
        Ok(())
    }

    /// Explicit cyclic control corners only. Q1 interpolation needs a
    /// parallelogram in *material* space; the posed surface may be curved.
    pub fn add_quad(
        &mut self,
        control: &crate::quad_control::ControlQuad,
        corners: &[ReferenceCorner; 4],
    ) -> Result<(), FieldError> {
        // ControlQuad fields are public. Do not trust an old or constructed
        // receipt just because its two face ordinals still match. Recheck
        // exact source incidence, corner order, source geometry and extraction
        // UVs once against the immutable source mesh, not the posed/render
        // UVs later supplied to evaluate().
        let ids = control.corners;
        let faces = control.source_triangles;
        self.validate_ids(&ids)?;
        if control.domain != self.domain {
            return Err(FieldError::InvalidSource);
        }
        let mesh = self.mesh;
        let source = self
            .control_source
            .get_or_insert_with(|| ControlSourceIndex::new(mesh));
        if !source.as_ref().is_ok_and(|source| source.accepts(control)) {
            return Err(FieldError::InvalidSource);
        }
        for tri in [[0, 1, 2], [0, 2, 3], [0, 1, 3], [1, 2, 3]] {
            self.chart.lookup(
                &TriangleReference {
                    patch: PatchKind::SingleLegRegion,
                    corners: tri.map(|i| corners[i].clone()),
                },
                [1., 0., 0.],
                UParity::Native,
            )?;
        }
        let [o, u, w, v] = corners;
        let a = self.delta(o, u);
        let b = self.delta(o, v);
        if (self.delta(o, w) - a - b).length() > 1e-10 * a.length().min(b.length()) {
            return Err(FieldError::NonAffineChart);
        }
        self.cells.push(Cell {
            clip: None,
            source: Source::Quad(faces),
            ids,
            origin: o.clone(),
            a,
            b,
        });
        Ok(())
    }

    /// Bind once per material point, then evaluate repeatedly on the same
    /// source vertex order. Shared edges require explicit ownership by the
    /// caller (restrict the field); never select a face by insertion order.
    pub fn bind(&self, point: &ReferenceCorner) -> Result<Binding<'_>, FieldError> {
        self.chart.project(point)?;
        let mut hit = None;
        for cell in &self.cells {
            let d = self.delta(&cell.origin, point);
            let det = cell.a.perp_dot(cell.b);
            let x = d.perp_dot(cell.b) / det;
            let y = cell.a.perp_dot(d) / det;
            if !det.is_finite() || !x.is_finite() || !y.is_finite() {
                return Err(FieldError::InvalidSource);
            }
            const EPS: f64 = 1e-12;
            if x < -EPS
                || y < -EPS
                || x > 1. + EPS
                || y > 1. + EPS
                || (matches!(cell.source, Source::Triangle(_)) && x + y > 1. + EPS)
            {
                continue;
            }
            if hit.is_some() {
                return Err(FieldError::Ambiguous);
            }
            hit = Some(Binding {
                cell,
                x,
                y,
                vertex_count: self.vertex_count,
            });
        }
        hit.ok_or(FieldError::Outside)
    }
}

#[derive(Debug)]
pub struct Binding<'a> {
    cell: &'a Cell,
    x: f64,
    y: f64,
    vertex_count: usize,
}

impl Binding<'_> {
    pub fn evaluate(&self, posed: &[GarmentVertex]) -> Result<Sample, FieldError> {
        if posed.len() != self.vertex_count {
            return Err(FieldError::InvalidSource);
        }
        let c = self.cell;
        let [p, q, r, s] = c
            .ids
            .map(|i| Vec3::from_array(posed[i as usize].position).as_dvec3());
        let (x, y) = (self.x, self.y);
        let [p, q, r] = match &c.clip {
            Some(rows) => rows.map(|w| p * w.x + q * w.y + r * w.z),
            None => [p, q, r],
        };
        let (position_m, dx, dy) = match c.source {
            Source::Triangle(_) => (p + (q - p) * x + (r - p) * y, q - p, r - p),
            Source::Quad(_) => (
                p.lerp(q, x).lerp(s.lerp(r, x), y),
                (q - p).lerp(r - s, y),
                (s - p).lerp(r - q, x),
            ),
        };
        let det = c.a.perp_dot(c.b);
        let hoop = (dx * c.b.y - dy * c.a.y) / det;
        let axial = (dy * c.a.x - dx * c.b.x) / det;
        let strain = triangle(
            [Vec3::ZERO, hoop.as_vec3(), axial.as_vec3()],
            [Vec2::ZERO, Vec2::X, Vec2::Y],
            Reference {
                metres: [1.; 2],
                frequency: [1.; 2],
            },
        )
        .ok_or(FieldError::DegenerateSurface)?;
        Ok(Sample {
            source: c.source,
            position_m,
            hoop,
            axial,
            strain,
        })
    }
}

#[cfg(test)]
mod tests;
