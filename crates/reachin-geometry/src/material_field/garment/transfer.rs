use super::*;
use crate::material_field::Source;
use crate::stitch_tracking::MaterialPoint;

/// A point on a raw output triangle. Exact means identical material
/// provenance, not identical post-contact positions at different LODs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Destination {
    pub face: usize,
    pub weights: [f64; 3],
    pub exact: bool,
}

/// Reuse the target fields across queries. Searches are linear within one
/// band and intended for sparse samples. Unrelated panel islands never match.
pub struct Transfer<'a> {
    pub(super) garment: &'a Garment,
    pub(super) target: Level,
    pub(super) incident: Vec<Vec<usize>>,
    fields: Vec<MaterialField<'a>>,
}

impl Garment {
    pub fn transfer(&self, target: Level) -> Result<Transfer<'_>, FieldError> {
        let fields = (0..self.charts.len())
            .map(|i| self.field(target, i, None))
            .collect::<Result<_, _>>()?;
        let mesh = self.mesh(target);
        let mut incident = vec![Vec::new(); mesh.vertices.len()];
        for (i, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            for &id in tri {
                incident[id as usize].push(i);
            }
        }
        Ok(Transfer {
            incident,
            garment: self,
            target,
            fields,
        })
    }
}

impl Transfer<'_> {
    /// Lookup from an LOD0 face. Approximation is opt-in and requires
    /// exactly one hit on the same versioned chart with the same U lift.
    pub fn map(
        &self,
        source: usize,
        weights: [f64; 3],
        allow_approximate: bool,
    ) -> Result<Destination, FieldError> {
        let g = self.garment;
        let address = g.lookup(Level::Base, source, weights)?;
        if self.target == Level::Base {
            return Ok(Destination {
                face: source,
                weights,
                exact: true,
            });
        }
        if let Some(FaceRetention::Retained { output_triangle }) = g.fate(self.target, source) {
            return Ok(Destination {
                face: output_triangle as usize,
                weights,
                exact: true,
            });
        }
        if !allow_approximate {
            return Err(FieldError::Outside);
        }
        let sample = match address {
            MaterialPoint::Leg(sample) => sample,
            MaterialPoint::Patch(p) => return self.panel(&p),
        };
        let field = self
            .fields
            .iter()
            .find(|f| *f.chart.identity() == sample.reference.address.chart)
            .ok_or(FieldError::Outside)?;
        let binding = field.bind(&sample.reference)?;
        let Source::Triangle(face) = binding.cell.source else {
            return Err(FieldError::InvalidSource);
        };
        let [a, b, c] = **binding
            .cell
            .clip
            .as_ref()
            .ok_or(FieldError::InvalidSource)?;
        let w = (a * (1. - binding.x - binding.y) + b * binding.x + c * binding.y).max(DVec3::ZERO);
        let weights = (w / w.element_sum()).to_array();
        // At cuts only the designated band owns the point. Recheck the
        // material address after converting back to physical coordinates.
        let MaterialPoint::Leg(check) = g.lookup(self.target, face, weights)? else {
            return Err(FieldError::Outside);
        };
        if check.reference.address.chart != sample.reference.address.chart
            || check.reference.u_winding != sample.reference.u_winding
            || DVec2::from_array(check.canonical_uv)
                .distance(DVec2::from_array(sample.canonical_uv))
                > 1e-9
        {
            return Err(FieldError::Outside);
        }
        Ok(Destination {
            face,
            weights,
            exact: false,
        })
    }

    fn panel(&self, p: &Address) -> Result<Destination, FieldError> {
        let mut hit = None;
        for (face, f) in self.garment.faces(self.target).iter().enumerate() {
            let Coverage::Panel(c) = &f.coverage else {
                continue;
            };
            if c[0].chart != p.chart {
                continue;
            }
            let [a, b, d] = c.each_ref().map(|v| DVec2::from_array(v.canonical_uv));
            let v = DVec2::from_array(p.canonical_uv) - a;
            let det = (b - a).perp_dot(d - a);
            let x = v.perp_dot(d - a) / det;
            let y = (b - a).perp_dot(v) / det;
            let w = DVec3::new(1. - x - y, x, y);
            if !w.is_finite() || w.min_element() < -1e-12 {
                continue;
            }
            if hit.is_some() {
                return Err(FieldError::Ambiguous);
            }
            let w = w.max(DVec3::ZERO);
            let weights = (w / w.element_sum()).to_array();
            let check = p.chart.lookup(c, weights, UParity::Native)?;
            if DVec2::from_array(check.canonical_uv).distance(DVec2::from_array(p.canonical_uv))
                > 1e-9
            {
                return Err(FieldError::Outside);
            }
            hit = Some(Destination {
                face,
                weights,
                exact: false,
            });
        }
        hit.ok_or(FieldError::Outside)
    }
}
