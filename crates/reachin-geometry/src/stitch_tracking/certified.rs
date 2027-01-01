//! Bounded exact inverse for an already bound face. No tolerance-based snapping.
use super::{PosedFace, Reference};
use reachin_core::stitch_chart::{
    ChartError, MappedSample, ReferenceCorner, UParity, surface_barycentric,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InverseError {
    Invalid(ChartError),
    UnsupportedPatch,
    /// No exact witness within this arithmetic budget. Keep the tracked ID.
    Ambiguous,
}

// Translate finite binary64 values to a common power-of-two lattice per axis.
// Strip powers of two before scaling. checked_shl alone would discard high bits.
fn lattice<const N: usize>(values: [f64; N]) -> Option<[i128; N]> {
    let mut parts = [(0_i128, 0_i32); N];
    let mut min_exp = i32::MAX;
    for (part, x) in parts.iter_mut().zip(values) {
        if !x.is_finite() {
            return None;
        }
        if x == 0. {
            continue;
        }
        let bits = x.to_bits();
        let exp = ((bits >> 52) & 2047) as i32;
        let significand = (bits & ((1 << 52) - 1)) | (u64::from(exp != 0) << 52);
        let zeros = significand.trailing_zeros();
        let integer = i128::from(significand >> zeros);
        let power = exp.max(1) - 1075 + zeros as i32;
        *part = (if x < 0. { -integer } else { integer }, power);
        min_exp = min_exp.min(power);
    }
    let mut result = [0; N];
    for (out, (n, e)) in result.iter_mut().zip(parts) {
        if n != 0 {
            let shift = e - min_exp;
            if shift >= 127 {
                return None;
            }
            *out = n.checked_mul(1_i128 << shift)?;
        }
    }
    Some(result)
}

fn differences([a, b, c, p]: [i128; 4]) -> Option<[i128; 3]> {
    Some([b.checked_sub(a)?, c.checked_sub(a)?, p.checked_sub(a)?])
}

fn det(a: i128, b: i128, c: i128, d: i128) -> Option<i128> {
    a.checked_mul(d)?.checked_sub(b.checked_mul(c)?)
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

// Numerators b1, b2 and common denominator. b0 = 1 - b1 - b2.
#[derive(Clone, Copy)]
struct Weights(i128, i128, i128);

impl Weights {
    fn solve([a, b, p]: [i128; 3], [c, d, q]: [i128; 3]) -> Option<Self> {
        let denom = det(a, b, c, d)?;
        if denom == 0 {
            return None;
        }
        let u = det(p, b, q, d)?.checked_mul(denom.signum())?;
        let v = det(a, p, c, q)?.checked_mul(denom.signum())?;
        let w = denom.checked_abs()?;
        if u < 0 || v < 0 || u.checked_add(v)? > w {
            return None;
        }
        let g = gcd(gcd(u, v), w);
        Some(Self(u / g, v / g, w / g))
    }

    fn proves(self, [a, b, p]: [i128; 3]) -> Option<bool> {
        Some(self.0.checked_mul(a)?.checked_add(self.1.checked_mul(b)?)? == self.2.checked_mul(p)?)
    }

    fn dyadic(self) -> Option<[f64; 3]> {
        // A conservative bound makes integer conversion, division and the
        // chart's sum-to-one normalization exact, including zero weights.
        if self.2 > 1 << 53 || self.2.count_ones() != 1 {
            return None;
        }
        Some([self.2 - self.0 - self.1, self.0, self.1].map(|n| n as f64 / self.2 as f64))
    }
}

fn solve(positions: [[f64; 3]; 3], point: [f64; 3]) -> Option<Weights> {
    let mut axes = [[0; 3]; 3];
    for (i, axis) in axes.iter_mut().enumerate() {
        *axis = differences(lattice([
            positions[0][i],
            positions[1][i],
            positions[2][i],
            point[i],
        ])?)?;
    }
    // Any nonzero exact minor proves uniqueness. A projection alone cannot
    // establish incidence, so also verify all three equations exactly.
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        if let Some(w) = Weights::solve(axes[i], axes[j]) {
            if axes.iter().all(|&axis| w.proves(axis) == Some(true)) {
                return Some(w);
            }
        }
    }
    None
}

// Validate each output component as an exact affine combination, including
// the fractional parts and unwrapped (signed) needle cycle. Roundoff in the
// existing chart arithmetic must never manufacture a boundary witness.
fn proves_axis(w: Weights, axis: [(i128, f64); 4]) -> Option<bool> {
    w.proves(axis_differences(axis)?)
}

fn axis_differences(axis: [(i128, f64); 4]) -> Option<[i128; 3]> {
    let [a, b, c, p] = axis.map(|(_, f)| f);
    let [fa, fb, fc, fp, unit] = lattice([a, b, c, p, 1.])?;
    let mut values = [0; 4];
    for (i, n) in [fa, fb, fc, fp].into_iter().enumerate() {
        values[i] = axis[i]
            .0
            .checked_sub(axis[0].0)?
            .checked_mul(unit)?
            .checked_add(n)?;
    }
    differences(values)
}

fn proves_address(w: Weights, refs: [&ReferenceCorner; 4]) -> bool {
    let u = refs.map(|r| {
        let a = &r.address;
        (
            i128::from(r.u_winding) * i128::from(a.needle_count) + i128::from(a.needle.index),
            a.needle.fraction,
        )
    });
    let v = refs.map(|r| {
        (
            i128::from(r.address.course.index),
            r.address.course.fraction,
        )
    });
    proves_axis(w, u) == Some(true) && proves_axis(w, v) == Some(true)
}

impl PosedFace<'_> {
    /// Opt-in native leg inverse for exact binary64 geometry. The original
    /// surface and chart guards still apply. A point inside the plane tolerance
    /// but lacking exact incidence, an unsupported ratio, overflow or an
    /// inexact material address cannot replace an authoritative forward ID.
    /// Keep the previous track on error. No patch or reflected-U inference.
    pub fn lookup_certified_leg(&self, point: [f64; 3]) -> Result<MappedSample, InverseError> {
        use InverseError::*;
        let Reference::Leg(chart, tri) = &self.binding.reference else {
            return Err(UnsupportedPatch);
        };
        surface_barycentric(self.positions, point).map_err(Invalid)?;
        let w = solve(self.positions, point).ok_or(Ambiguous)?;
        let result = chart
            .lookup(tri, w.dyadic().ok_or(Ambiguous)?, UParity::Native)
            .map_err(|e| {
                if e == ChartError::Unrepresentable {
                    Ambiguous
                } else {
                    Invalid(e)
                }
            })?;
        let [a, b, c] = tri.corners.each_ref();
        if !proves_address(w, [a, b, c, &result.reference]) {
            return Err(Ambiguous);
        }
        Ok(result)
    }
}

impl PosedFace<'_> {
    /// Verify a native bounded-patch observation against an authoritative
    /// forward address on an already bound face. Never choose a face by XYZ.
    /// Coincident layers with identical authored addresses are indistinguishable
    /// here. Keep the original binding and address on any error.
    pub fn verify_patch_point(
        &self,
        point: [f64; 3],
        expected: &super::Address,
    ) -> Result<(), InverseError> {
        use InverseError::*;
        let Reference::Patch(chart, corners) = &self.binding.reference else {
            return Err(Invalid(ChartError::UnsupportedPatch));
        };
        if *chart != &expected.chart {
            return Err(Invalid(ChartError::IdentityMismatch));
        }
        surface_barycentric(self.positions, point).map_err(Invalid)?;
        let w = solve(self.positions, point).ok_or(Ambiguous)?;
        let actual = chart
            .lookup(corners, w.dyadic().ok_or(Ambiguous)?, UParity::Native)
            .map_err(|e| match e {
                ChartError::Unrepresentable => Ambiguous,
                _ => Invalid(e),
            })?;
        let [a, b, c] = corners.each_ref();
        let refs = [a, b, c, &actual];
        for axis in [refs.map(|r| r.needle), refs.map(|r| r.course)] {
            if proves_axis(w, axis.map(|v| (i128::from(v.index), v.fraction))) != Some(true) {
                return Err(Ambiguous);
            }
        }
        if &actual != expected {
            return Err(Invalid(ChartError::InvalidCoordinate));
        }
        Ok(())
    }
}

mod query;
pub use query::{PatchHit, PatchQueryError, locate_patch};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stitch_tracking::{Binding, Level, MaterialPoint, Outcome};
    use reachin_core::{
        product::AssetRef,
        stitch_chart::patch::{Identity, Owner, PatchChart},
    };

    #[test]
    fn shared_fold_requires_incidence_and_the_original_stitch() {
        let chart = PatchChart::new(
            Identity {
                piece_id: "pantyhose".into(),
                owner: Owner::SharedCrotch,
                chart_id: "saddle".into(),
                mapping_version: 1,
                rest_pattern: AssetRef {
                    id: "rest".into(),
                    revision: 1,
                },
            },
            [8, 16],
            [32., 48.],
        )
        .unwrap();
        // The original sheet has needle = 1 + 4x, course = 2 + 8y
        // in unit triangle coordinates. A folded neighbour shares its
        // hypotenuse but has a different opposite material corner.
        let expected = chart.from_indices([3.5, 4.]).unwrap();
        let scale = 1. / 32.;
        let point = [scale * 0.625, scale * 0.25, 0.];
        for (opposite, z) in [
            ([1., 2.], 0.),
            ([5., 10.], 0.),
            ([1., 2.], scale / 4294967296.),
            // One ULP at the first corner disappears in the rounded sample.
            ([1. + f64::EPSILON, 2.], 0.),
            ([1., 2. + 2. * f64::EPSILON], 0.),
        ] {
            let corners = [opposite, [5., 2.], [1., 10.]].map(|p| chart.from_indices(p).unwrap());
            let binding = Binding {
                source_triangle: 0,
                vertices: [0, 1, 2],
                reference: Reference::Patch(&chart, &corners),
            };
            let face = PosedFace {
                binding: &binding,
                level: Level::Lod1,
                output_triangle: 0,
                positions: [[0., 0., z], [scale, 0., z], [0., scale, z]],
            };
            let Outcome::Mapped {
                material: MaterialPoint::Patch(sample),
                ..
            } = face.lookup(point, UParity::Native).unwrap()
            else {
                panic!("expected a local projection")
            };
            let result = face.verify_patch_point(point, &expected);
            if opposite == [5., 10.] {
                assert_eq!(sample, chart.from_indices([4., 5.]).unwrap());
                assert_eq!(
                    result,
                    Err(InverseError::Invalid(ChartError::InvalidCoordinate))
                );
            } else if z != 0. || opposite != [1., 2.] {
                assert_eq!(sample, expected);
                assert_eq!(result, Err(InverseError::Ambiguous));
            } else {
                assert_eq!(sample, expected);
                assert_eq!(result, Ok(()));
            }
        }
    }
}
