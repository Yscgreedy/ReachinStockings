//! Two physically ordered wear pieces, not components inside one yarn.
//! A bounded, synthetic two-stream reference at one co-registered footprint.
//! Energy is conditional on a yarn hit; geometric holes are a joint event.

use super::Response;

pub mod footprint;

/// Channel-wise linear Rec.709 energy or radiance (never encoded display RGB).
pub type Rgb = [f64; 3];
pub const MAX_ROUND_TRIPS: u16 = 256;
pub const ENERGY_TOLERANCE: f64 = 1e-9;
pub const PACKED_ENERGY_TOLERANCE: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    Synthetic,
    /// Explicit caller coefficients; this module does not validate calibration.
    UncalibratedCaller,
}

/// One incidence side of the yarn. Transmission and reflection are energy
/// fractions, conditional on a hit. Loss is the remaining energy sink.
/// Reflected radiance is a separate first-order, directional response to
/// unit incident illumination; it is not bounded by the energy reflection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YarnFace {
    transmission: Rgb,
    reflection: Rgb,
    loss: Rgb,
    reflected_radiance: Option<Rgb>,
}

fn unit(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}

fn valid_radiance(rgb: Rgb) -> bool {
    rgb.into_iter().all(|value| value.is_finite() && value >= 0.)
}

impl YarnFace {
    pub fn new(
        transmission: Rgb,
        reflection: Rgb,
        reflected_radiance: Option<Rgb>,
    ) -> Result<Self, &'static str> {
        if !transmission.into_iter().all(unit)
            || !reflection.into_iter().all(unit)
            || reflected_radiance.is_some_and(|rgb| !valid_radiance(rgb))
        {
            return Err("invalid yarn energy or radiance");
        }
        let extents: Rgb = std::array::from_fn(|k| transmission[k] + reflection[k]);
        if (0..3).any(|k| {
            extents[k] > 1.
                // Exactly unit transmission/reflection must leave no
                // competing path, even if a tiny positive value would
                // disappear in the rounded f64 sum.
                || (transmission[k] == 1. && reflection[k] != 0.)
                || (reflection[k] == 1. && transmission[k] != 0.)
        }) {
            return Err("yarn reflection plus transmission exceeds one");
        }
        Ok(Self {
            transmission,
            reflection,
            loss: extents.map(|sum| 1. - sum),
            reflected_radiance,
        })
    }

    pub fn transmission(self) -> Rgb {
        self.transmission
    }

    pub fn reflection(self) -> Rgb {
        self.reflection
    }

    pub fn loss(self) -> Rgb {
        self.loss
    }

    fn vacuum() -> Self {
        Self {
            transmission: [1.; 3],
            reflection: [0.; 3],
            loss: [0.; 3],
            reflected_radiance: Some([0.; 3]),
        }
    }
}

/// Front faces the outside viewer; back faces the skin. Both are explicitly
/// supplied. No reciprocity, measured material, or Optics V1 inversion is
/// assumed. The caller provides the actual spatial order and common sampling
/// footprint; no wear identity, geometry, or UV registration is inferred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    hole: f64,
    front: YarnFace,
    back: YarnFace,
    provenance: Provenance,
}

impl Piece {
    pub fn new(
        hole: f64,
        front: YarnFace,
        back: YarnFace,
        provenance: Provenance,
    ) -> Result<Self, &'static str> {
        if !unit(hole) {
            return Err("invalid geometric hole fraction");
        }
        Ok(Self {
            hole,
            front,
            back,
            provenance,
        })
    }

    pub fn hole(self) -> f64 {
        self.hole
    }

    fn faces(self, hole: bool) -> (YarnFace, YarnFace) {
        if hole {
            (YarnFace::vacuum(), YarnFace::vacuum())
        } else {
            (self.front, self.back)
        }
    }

    fn vacuum() -> Self {
        Self {
            hole: 1.,
            front: YarnFace::vacuum(),
            back: YarnFace::vacuum(),
            provenance: Provenance::Synthetic,
        }
    }
}

/// Joint holes are supplied by the co-registered subray mask, not computed
/// by multiplying independently filtered holes. Fractional marginals need an
/// explicitly chosen intersection. A binary ray is a special case.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointCoverage {
    pub both_holes: f64,
    pub outer_hole_only: f64,
    pub inner_hole_only: f64,
    pub both_yarn: f64,
}

impl JointCoverage {
    pub fn new(outer_hole: f64, inner_hole: f64, both_holes: f64) -> Result<Self, &'static str> {
        if ![outer_hole, inner_hole, both_holes].into_iter().all(unit) {
            return Err("invalid joint hole input");
        }
        // Subtract the larger marginal from one first: when one layer is
        // entirely hole, the lower bound is exactly the other marginal.
        // Using (outer_hole + inner_hole) - 1 can round outside that bound.
        let min_hole = outer_hole.min(inner_hole);
        let uncovered_sum = (1. - outer_hole.max(inner_hole)) - min_hole;
        let lower = (-uncovered_sum).max(0.);
        if both_holes < lower || both_holes > min_hole {
            return Err("joint hole intersection conflicts with the marginals");
        }
        let both_yarn = uncovered_sum + both_holes;
        Ok(Self {
            both_holes,
            outer_hole_only: outer_hole - both_holes,
            inner_hole_only: inner_hole - both_holes,
            both_yarn,
        })
    }

    fn patches(self) -> [(bool, bool, f64); 4] {
        [
            (true, true, self.both_holes),
            (true, false, self.outer_hole_only),
            (false, true, self.inner_hole_only),
            (false, false, self.both_yarn),
        ]
    }
}

/// All returned and lost energy is attributed to the physical outer [0] or
/// inner [1] piece. Reflection is attributed to its last reflecting piece,
/// not to intermediate transport. Repeated returns are separate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayerBudget<T> {
    pub first_reflection: [T; 3],
    pub repeated_reflection: [T; 3],
    pub loss: [T; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EnergyBudget<T> {
    /// Both pieces are holes. This is an area fraction shared by RGB.
    pub hole: T,
    /// Zero-internal-bounce transmitted energy that hit at least one yarn.
    pub yarn_direct: [T; 3],
    pub bounced_transmission: [T; 3],
    pub layers: [LayerBudget<T>; 2],
    /// Energy still inside after the finite path cutoff, not absorption.
    pub untracked: [T; 3],
    /// Energy entering an exactly closed reflecting cavity.
    pub trapped: [T; 3],
    /// The cavity round-trip factor is one on a positive-mass patch, even
    /// if the incident direction happened not to inject energy into it.
    pub singular: [bool; 3],
}

fn wide<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

impl<T: Copy + Into<f64>> EnergyBudget<T> {
    pub fn direct_transmission(&self) -> Rgb {
        std::array::from_fn(|k| wide(self.hole) + wide(self.yarn_direct[k]))
    }

    pub fn total_transmission(&self) -> Rgb {
        let direct = self.direct_transmission();
        std::array::from_fn(|k| direct[k] + wide(self.bounced_transmission[k]))
    }

    pub fn total_reflection(&self) -> Rgb {
        std::array::from_fn(|k| {
            self.layers
                .iter()
                .map(|layer| wide(layer.first_reflection[k]) + wide(layer.repeated_reflection[k]))
                .sum()
        })
    }

    pub fn total_loss(&self) -> Rgb {
        std::array::from_fn(|k| self.layers.iter().map(|layer| wide(layer.loss[k])).sum())
    }

    pub fn channel_sums(&self) -> Rgb {
        let (t, r, loss) = (
            self.total_transmission(),
            self.total_reflection(),
            self.total_loss(),
        );
        std::array::from_fn(|k| {
            t[k] + r[k] + loss[k] + wide(self.untracked[k]) + wide(self.trapped[k])
        })
    }
}

impl EnergyBudget<f64> {
    /// Explicit f32 transport packing, with no renormalization. The closure
    /// tolerance for these independently rounded terms is 1e-6.
    pub fn packed(self) -> Result<EnergyBudget<f32>, &'static str> {
        if !closes(&self) {
            return Err("invalid wide energy budget for packing");
        }
        let rgb = |v: Rgb| v.map(|value| value as f32);
        let packed = EnergyBudget {
            hole: self.hole as f32,
            yarn_direct: rgb(self.yarn_direct),
            bounced_transmission: rgb(self.bounced_transmission),
            layers: self.layers.map(|layer| LayerBudget {
                first_reflection: rgb(layer.first_reflection),
                repeated_reflection: rgb(layer.repeated_reflection),
                loss: rgb(layer.loss),
            }),
            untracked: rgb(self.untracked),
            trapped: rgb(self.trapped),
            singular: self.singular,
        };
        if !packed.channel_sums().into_iter().all(|sum| {
            sum.is_finite() && (sum - 1.).abs() <= PACKED_ENERGY_TOLERANCE
        }) {
            return Err("packed energy partition did not close");
        }
        Ok(packed)
    }
}

/// Exterior first-order radiance only, with no directional multi-scatter
/// reconstruction. None means the necessary directional response is unknown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radiance {
    pub outer_reflection: Option<Rgb>,
    pub inner_reflection: Option<Rgb>,
    pub background_direct: Rgb,
    pub combined_first_order: Option<Rgb>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StackResponse {
    pub joint: JointCoverage,
    /// Requested number of additional cavity round trips.
    pub round_trips: u16,
    /// Unit incident energy arriving from outside toward the skin.
    pub inward: EnergyBudget<f64>,
    /// Unit incident energy arriving from the skin side toward the viewer.
    pub outward: EnergyBudget<f64>,
    pub radiance: Radiance,
    /// Positional sources (outer, inner); a single specimen has no inner piece.
    pub sources: [Option<Provenance>; 2],
}

fn trace_patch(
    budget: &mut EnergyBudget<f64>,
    near_front: YarnFace,
    near_back: YarnFace,
    far_front: YarnFace,
    near_index: usize,
    mass: f64,
    round_trips: u16,
) {
    let far_index = 1 - near_index;
    for k in 0..3 {
        budget.layers[near_index].first_reflection[k] += mass * near_front.reflection[k];
        budget.layers[near_index].loss[k] += mass * near_front.loss[k];
        let mut toward_far = mass * near_front.transmission[k];
        if near_back.reflection[k] == 1. && far_front.reflection[k] == 1. {
            budget.singular[k] = true;
            budget.trapped[k] += toward_far;
            continue;
        }
        // Index zero is the direct trip and first inner return. Each
        // subsequent iteration is one additional round trip in the gap.
        for trip in 0..=round_trips {
            let through = toward_far * far_front.transmission[k];
            if trip == 0 {
                budget.yarn_direct[k] += through;
            } else {
                budget.bounced_transmission[k] += through;
            }
            budget.layers[far_index].loss[k] += toward_far * far_front.loss[k];
            let toward_near = toward_far * far_front.reflection[k];
            let returned = toward_near * near_back.transmission[k];
            if trip == 0 {
                budget.layers[far_index].first_reflection[k] += returned;
            } else {
                budget.layers[far_index].repeated_reflection[k] += returned;
            }
            budget.layers[near_index].loss[k] += toward_near * near_back.loss[k];
            toward_far = toward_near * near_back.reflection[k];
            if toward_far == 0. {
                break;
            }
        }
        budget.untracked[k] += toward_far;
    }
}

/// Multiply positive binary64 factors without losing a tiny attenuation
/// before a later large radiance factor. Keep mantissas in [1,2) and carry
/// their power-of-two scale separately. Only an actual zero factor means a
/// blocked path; an unrepresentable positive final result is an error.
fn radiance_product(factors: &[f64]) -> Result<f64, &'static str> {
    if factors.contains(&0.) {
        return Ok(0.);
    }
    let (mut mantissa, mut exponent) = (1_f64, 0_i32);
    for &factor in factors {
        let (value, adjustment) = if factor.is_subnormal() {
            // Even the smallest positive subnormal becomes normal at 2^54.
            (factor * (1_u64 << 54) as f64, -54)
        } else {
            (factor, 0)
        };
        let bits = value.to_bits();
        let power = ((bits >> 52) & 0x7ff) as i32 - 1023;
        let significand = f64::from_bits((1023_u64 << 52) | (bits & ((1_u64 << 52) - 1)));
        mantissa *= significand;
        exponent += power + adjustment;
        if mantissa >= 2. {
            mantissa *= 0.5;
            exponent += 1;
        }
    }
    let scale = match exponent {
        -1074..=-1023 => f64::from_bits(1_u64 << (exponent + 1074)),
        -1022..=1023 => f64::from_bits(((exponent + 1023) as u64) << 52),
        _ => return Err("unrepresentable positive radiance product"),
    };
    let result = mantissa * scale;
    if result.is_finite() && result > 0. {
        Ok(result)
    } else {
        Err("unrepresentable positive radiance product")
    }
}

fn accumulate_radiance(
    sum: &mut Option<Rgb>,
    radiance: Option<Rgb>,
    mass: f64,
    ingress: Rgb,
    egress: Rgb,
    light: Rgb,
) -> Result<(), &'static str> {
    // Missing directional data causes an unknown term unless every RGB
    // channel has a mathematically exact zero factor. Rounded tiny products
    // must never make unknown radiance look black.
    if (0..3).all(|k| mass == 0. || ingress[k] == 0. || egress[k] == 0. || light[k] == 0.) {
        return Ok(());
    }
    let Some(radiance) = radiance else {
        *sum = None;
        return Ok(());
    };
    if let Some(existing) = sum {
        for k in 0..3 {
            existing[k] += radiance_product(&[
                mass, ingress[k], egress[k], light[k], radiance[k],
            ])?;
        }
        if !valid_radiance(*existing) {
            return Err("non-finite composed radiance");
        }
    }
    Ok(())
}

fn closes(budget: &EnergyBudget<f64>) -> bool {
    let fraction = |value: f64| (0. ..=1. + ENERGY_TOLERANCE).contains(&value);
    unit(budget.hole)
        && [
            budget.yarn_direct,
            budget.bounced_transmission,
            budget.layers[0].first_reflection,
            budget.layers[0].repeated_reflection,
            budget.layers[0].loss,
            budget.layers[1].first_reflection,
            budget.layers[1].repeated_reflection,
            budget.layers[1].loss,
            budget.untracked,
            budget.trapped,
        ]
        .into_iter()
        .flatten()
        .all(fraction)
        && budget
            .channel_sums()
            .into_iter()
            .all(|sum| sum.is_finite() && (sum - 1.).abs() <= ENERGY_TOLERANCE)
}

/// Evaluate two ordered, explicit pieces at the same footprint. Round trips
/// are additional gap round trips after the first traversal/return; an
/// untracked remainder is always reported. Background is independent emitted
/// radiance at the skin boundary, with no skin reflection feedback. Its
/// direct contribution uses the outward (back-to-front) coefficients.
/// Lighting is the external incident RGB for the first-order radiance only;
/// the two energy budgets are normalized independently of illumination.
pub fn sample_two(
    outer: Piece,
    inner: Piece,
    both_holes: f64,
    round_trips: u16,
    external_light: Rgb,
    skin_background: Rgb,
) -> Result<StackResponse, &'static str> {
    if round_trips > MAX_ROUND_TRIPS {
        return Err("round-trip limit exceeded");
    }
    if !valid_radiance(external_light) || !valid_radiance(skin_background) {
        return Err("invalid illumination or background radiance");
    }
    let joint = JointCoverage::new(outer.hole, inner.hole, both_holes)?;
    let mut inward = EnergyBudget::<f64> {
        hole: joint.both_holes,
        ..Default::default()
    };
    let mut outward = inward;
    let (mut outer_radiance, mut inner_radiance) = (Some([0.; 3]), Some([0.; 3]));
    let mut background_direct = [0.; 3];
    for (outer_hole, inner_hole, mass) in joint.patches() {
        if mass == 0. {
            continue;
        }
        let (of, ob) = outer.faces(outer_hole);
        let (inf, inb) = inner.faces(inner_hole);
        // Compute the skin radiance with all direct-path factors together.
        // Its energy-only attenuation may be below the representable range
        // even when the product with a large skin radiance is representable.
        for k in 0..3 {
            background_direct[k] += radiance_product(&[
                mass, inb.transmission[k], ob.transmission[k], skin_background[k],
            ])?;
        }
        if outer_hole && inner_hole {
            continue;
        }
        trace_patch(&mut inward, of, ob, inf, 0, mass, round_trips);
        trace_patch(&mut outward, inb, inf, ob, 1, mass, round_trips);

        accumulate_radiance(
            &mut outer_radiance,
            of.reflected_radiance,
            mass,
            [1.; 3],
            [1.; 3],
            external_light,
        )?;
        accumulate_radiance(
            &mut inner_radiance,
            inf.reflected_radiance,
            mass,
            of.transmission,
            ob.transmission,
            external_light,
        )?;
    }
    if !closes(&inward) || !closes(&outward) {
        return Err("two-stream energy partition did not close");
    }
    let combined_first_order = outer_radiance.zip(inner_radiance).map(|(a, b)| {
        std::array::from_fn(|k| a[k] + b[k] + background_direct[k])
    });
    if !valid_radiance(background_direct)
        || combined_first_order.is_some_and(|rgb| !valid_radiance(rgb))
    {
        return Err("non-finite composed radiance");
    }
    Ok(StackResponse {
        joint,
        round_trips,
        inward,
        outward,
        radiance: Radiance {
            outer_reflection: outer_radiance,
            inner_reflection: inner_radiance,
            background_direct,
            combined_first_order,
        },
        sources: [Some(outer.provenance), Some(inner.provenance)],
    })
}

/// The transparent identity for the absent inner piece is mathematical,
/// not an additional wear instance or material.
pub fn sample_single(
    piece: Piece,
    external_light: Rgb,
    skin_background: Rgb,
) -> Result<StackResponse, &'static str> {
    let mut result = sample_two(
        piece,
        Piece::vacuum(),
        piece.hole,
        0,
        external_light,
        skin_background,
    )?;
    result.sources[1] = None;
    Ok(result)
}

/// Compatibility receipt for a #62 single-sided probe. The inherited
/// residual is not relabeled as physical absorption; the directional field
/// remains separate. No reverse coefficient or physical partition is
/// inferred from Optics V1, fixed overrides, or this one-sided receipt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LegacySingleView {
    pub hole: f64,
    pub yarn: f64,
    pub reflected: f64,
    pub residual: f64,
    pub directional: Option<f64>,
}

pub fn legacy_single_view(response: Response) -> Result<LegacySingleView, &'static str> {
    let values = [
        response.view.hole,
        response.view.yarn,
        response.view.reflected,
        response.view.residual,
    ]
    .map(f64::from);
    let directional = response.directional.map(f64::from);
    if !values.into_iter().all(unit)
        || (values.iter().sum::<f64>() - 1.).abs() > PACKED_ENERGY_TOLERANCE
        || directional.is_some_and(|v| !v.is_finite() || v < 0.)
    {
        return Err("invalid single-sided legacy energy or directional response");
    }
    Ok(LegacySingleView {
        hole: values[0],
        yarn: values[1],
        reflected: values[2],
        residual: values[3],
        directional,
    })
}
