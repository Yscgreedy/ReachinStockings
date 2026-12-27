//! Separate bounded material charts for authored caps and shared saddle panels.
//! Neither axis wraps. A hard join must be split before assigning a face.
use super::{
    AssetRef, ChartError, IndexFraction, LegSide, MAX_COUNT, STITCH_CHART_SCHEMA_VERSION, UParity,
    surface_barycentric, valid_id, weights,
};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Toe(LegSide),
    SharedCrotch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Identity {
    pub piece_id: String,
    pub chart_id: String,
    pub mapping_version: u32,
    pub rest_pattern: AssetRef,
    pub owner: Owner,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PatchChart {
    identity: Identity,
    counts: [u32; 2],
    size_mm: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Address {
    pub schema_version: u32,
    pub chart: PatchChart,
    pub needle: IndexFraction,
    pub course: IndexFraction,
    pub canonical_uv: [f64; 2],
    pub declared_rest_mm: [f64; 2],
}

impl PatchChart {
    pub fn new(
        identity: Identity,
        counts: [u32; 2],
        size_mm: [f64; 2],
    ) -> Result<Self, ChartError> {
        if !valid_id(&identity.piece_id)
            || !valid_id(&identity.chart_id)
            || !valid_id(&identity.rest_pattern.id)
            || identity.rest_pattern.revision == 0
            || identity.mapping_version == 0
            || counts.iter().any(|&n| !(1..=MAX_COUNT).contains(&n))
            || size_mm
                .iter()
                .zip(counts)
                .any(|(&mm, n)| !mm.is_finite() || mm / f64::from(n) <= 0.)
        {
            return Err(ChartError::InvalidChart);
        }
        Ok(Self {
            identity,
            counts,
            size_mm,
        })
    }
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    /// Both terminal edges are distinct from zero. Units are patch-local.
    pub fn from_indices(&self, indices: [f64; 2]) -> Result<Address, ChartError> {
        let mut uv = [0.; 2];
        let mut mm = [0.; 2];
        for k in 0..2 {
            let n = f64::from(self.counts[k]);
            let x = indices[k];
            if !(0.0..=n).contains(&x) {
                return Err(ChartError::InvalidCoordinate);
            }
            uv[k] = x / n;
            mm[k] = uv[k] * self.size_mm[k];
            if x > 0. && x < n && (mm[k] <= 0. || mm[k] >= self.size_mm[k]) {
                return Err(ChartError::Unrepresentable);
            }
        }
        let [needle, course] = indices.map(|x| IndexFraction {
            index: x.floor() as u32,
            fraction: x.fract(),
        });
        Ok(Address {
            schema_version: STITCH_CHART_SCHEMA_VERSION,
            chart: self.clone(),
            needle,
            course,
            canonical_uv: uv,
            declared_rest_mm: mm,
        })
    }

    pub fn from_declared_rest_mm(&self, mm: [f64; 2]) -> Result<Address, ChartError> {
        let mut indices = [0.; 2];
        for k in 0..2 {
            let n = f64::from(self.counts[k]);
            if !(0.0..=self.size_mm[k]).contains(&mm[k]) {
                return Err(ChartError::InvalidCoordinate);
            }
            indices[k] = mm[k] / self.size_mm[k] * n;
            if mm[k] > 0. && mm[k] < self.size_mm[k] && (indices[k] == 0. || indices[k] == n) {
                return Err(ChartError::Unrepresentable);
            }
        }
        self.from_indices(indices)
    }

    /// Identity, counts, dimensions and all derived values must still agree.
    fn check(&self, a: &Address) -> Result<(), ChartError> {
        if a.chart != *self || a.schema_version != STITCH_CHART_SCHEMA_VERSION {
            return Err(ChartError::IdentityMismatch);
        }
        let expected =
            self.from_indices([a.needle, a.course].map(|v| f64::from(v.index) + v.fraction))?;
        if expected != *a {
            return Err(ChartError::InvalidCoordinate);
        }
        Ok(())
    }

    pub fn lookup(
        &self,
        corners: &[Address; 3],
        barycentric: [f64; 3],
        parity: UParity,
    ) -> Result<Address, ChartError> {
        for a in corners {
            self.check(a)?
        }
        let b = weights(barycentric)?;
        let uv = corners
            .each_ref()
            .map(|a| [a.canonical_uv[0], a.canonical_uv[1], 0.]);
        // Reuse the scale-aware degeneracy test in the chart plane.
        surface_barycentric(uv, uv[0]).map_err(|_| ChartError::DegenerateReference)?;
        let mut indices = [0.; 2];
        for k in 0..2 {
            let n = f64::from(self.counts[k]);
            let coords = corners
                .each_ref()
                .map(|a| if k == 0 { a.needle } else { a.course })
                .map(|v| f64::from(v.index) + v.fraction);
            let first = b
                .iter()
                .position(|&w| w > 0.)
                .ok_or(ChartError::InvalidWeights)?;
            let origin = coords[first];
            let x = origin + (0..3).map(|i| b[i] * (coords[i] - origin)).sum::<f64>();
            let value = if k == 0 && parity == UParity::ReflectU {
                n - x
            } else {
                x
            };
            if (value == 0. || value == n)
                && ((x != 0. && x != n) || (0..3).any(|i| b[i] > 0. && coords[i] != x))
            {
                return Err(ChartError::Unrepresentable);
            }
            indices[k] = value;
        }
        self.from_indices(indices)
    }
}
