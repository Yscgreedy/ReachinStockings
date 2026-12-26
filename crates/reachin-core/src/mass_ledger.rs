//! Checked, nominal material mass accounting from typed yarns and explicit
//! lengths. No inference from the optical areal-density estimate or geometry.

use crate::{
    fabric::{Fabric, Role, Source},
    industrial::Covering,
    yarn_count::{Basis, PlySpec, YarnCount},
};
use serde::{Deserialize, Serialize};

pub const LEDGER_VERSION: u32 = 1;
pub const CLOSURE_RELATIVE_TOLERANCE: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Mm,
    Cm,
    M,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Length {
    pub value: f64,
    pub unit: LengthUnit,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AreaUnit {
    Mm2,
    Cm2,
    M2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AreaBasis {
    RelaxedMaterial,
    WornMaterialSurface,
}

/// Explicit material surface area, not a projected body/image area.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub value: f64,
    pub unit: AreaUnit,
    pub basis: AreaBasis,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ratio {
    pub value: f64,
    pub source: Source,
}

/// The stage at which the input length and effective count describe a mass.
/// Applying loss to a retained length again would discard material twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MassBoundary {
    Supplied,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CountBasis {
    /// The typed strand count is the supplied/retained path count as
    /// authored. No upstream plying operation is included in this ledger.
    AuthoredFinished,
    /// The count must match that of the typed strand. The #197 specification
    /// resolves the ideal, equal-ply finished count without a second ply multiplier.
    EqualPly { specification: PlySpec, source: Source },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LengthBasis {
    Plain { effective: Option<Length> },
    /// A core length already expressed in its source (undrafted) count state.
    CoreEffective { effective: Option<Length> },
    /// Delivered assembled path / explicitly supplied draft ratio.
    CoreDrafted { drafted_length: Option<Length>, draft: Option<Ratio> },
    /// Actual supplied cover yarn length in its count state, not the core
    /// length or a guessed geometric helical length.
    CoverFeed { feed: Option<Length> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Losses {
    /// Fraction lost during modeled plying, before subsequent processing.
    /// None is unknown for a multi-ply operation, N/A for an authored finished
    /// count or a single yarn.
    pub plying: Option<Ratio>,
    /// Fraction of the mass remaining after plying lost during processing.
    /// None is unknown; explicitly supply zero to assert no processing loss.
    pub processing: Option<Ratio>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StrandInput {
    Active {
        boundary: MassBoundary,
        count: CountBasis,
        length: LengthBasis,
        #[serde(default)]
        losses: Losses,
    },
    /// Explicitly not consumed by this material domain; not a missing length.
    Unused { source: Source },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedInput {
    /// Same order and role as the checked Fabric's feeds.
    pub role: Role,
    pub covering: Covering,
    pub strands: Vec<StrandInput>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerInput {
    pub version: u32,
    pub area: Option<Area>,
    pub feeds: Vec<FeedInput>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StrandKind {
    Plain,
    Core,
    ScyCover,
    DcyInnerCover,
    DcyOuterCover,
    AcyCover,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Masses {
    pub supplied_g: Option<f64>,
    pub plying_loss_g: Option<f64>,
    pub after_plying_g: Option<f64>,
    pub processing_loss_g: Option<f64>,
    pub retained_g: Option<f64>,
}

impl Masses {
    fn unused() -> Self {
        Self {
            supplied_g: Some(0.),
            plying_loss_g: Some(0.),
            after_plying_g: Some(0.),
            processing_loss_g: Some(0.),
            retained_g: Some(0.),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StrandReceipt {
    pub kind: StrandKind,
    pub authored_count: YarnCount,
    pub count_source: Source,
    /// Original units, process choices, and evidence for this row.
    pub input: StrandInput,
    pub effective_tex: Option<f64>,
    pub effective_length_m: Option<f64>,
    pub modeled_plying: bool,
    pub mass: Masses,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FeedReceipt {
    pub role: Role,
    pub covering: Covering,
    pub strands: Vec<StrandReceipt>,
    pub mass: Masses,
}

/// Numerical derivation, not a calibrated fabric measurement. Unknown masses
/// stay absent even at aggregation; there is no silent subtotal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LedgerReceipt {
    pub version: u32,
    pub area_input: Option<Area>,
    pub area_m2: Option<f64>,
    pub feeds: Vec<FeedReceipt>,
    pub mass: Masses,
    /// Retained grams per explicitly supplied material area (never clamped).
    pub retained_gsm: Option<f64>,
    pub missing_inputs: Vec<String>,
    pub max_closure_relative_error: Option<f64>,
}

fn positive(value: f64, path: &str) -> Result<f64, String> {
    if value > 0. && value.is_normal() {
        Ok(value)
    } else {
        Err(format!("{path}: expected a finite positive normal f64"))
    }
}

fn length_m(length: Length, path: &str) -> Result<f64, String> {
    let divisor = match length.unit {
        LengthUnit::Mm => 1000.,
        LengthUnit::Cm => 100.,
        LengthUnit::M => 1.,
    };
    positive(positive(length.value, path)? / divisor, path)
}

fn area_m2(area: Area) -> Result<f64, String> {
    let divisor = match area.unit {
        AreaUnit::Mm2 => 1_000_000.,
        AreaUnit::Cm2 => 10_000.,
        AreaUnit::M2 => 1.,
    };
    positive(positive(area.value, "area.value")? / divisor, "area.m2")
}

fn loss_fraction(evidence: Ratio, path: &str) -> Result<f64, String> {
    let v = evidence.value;
    if (0. ..1.).contains(&v) && (v == 0. || v.is_normal()) {
        Ok(v)
    } else {
        Err(format!("{path}: expected zero or a normal loss fraction below one"))
    }
}

fn draft_ratio(evidence: Ratio, path: &str) -> Result<f64, String> {
    let value = positive(evidence.value, path)?;
    if value >= 1. {
        Ok(value)
    } else {
        Err(format!("{path}: draft ratio must be at least one"))
    }
}

fn optional<T, U>(
    value: Option<T>,
    path: &str,
    missing: &mut Vec<String>,
    convert: impl FnOnce(T, &str) -> Result<U, String>,
) -> Result<Option<U>, String> {
    match value {
        Some(value) => convert(value, path).map(Some),
        None => {
            missing.push(path.to_owned());
            Ok(None)
        }
    }
}

fn kind(covering: Covering, index: usize) -> Result<StrandKind, String> {
    match (covering, index) {
        (Covering::Plain, 0) => Ok(StrandKind::Plain),
        (Covering::SCY | Covering::DCY | Covering::ACY, 0) => Ok(StrandKind::Core),
        (Covering::SCY, 1) => Ok(StrandKind::ScyCover),
        (Covering::DCY, 1) => Ok(StrandKind::DcyInnerCover),
        (Covering::DCY, 2) => Ok(StrandKind::DcyOuterCover),
        (Covering::ACY, 1) => Ok(StrandKind::AcyCover),
        _ => Err("invalid strand in checked fabric".into()),
    }
}

fn resolve_length(
    basis: LengthBasis,
    kind: StrandKind,
    path: &str,
    missing: &mut Vec<String>,
) -> Result<Option<f64>, String> {
    match (kind, basis) {
        (StrandKind::Plain, LengthBasis::Plain { effective })
        | (StrandKind::Core, LengthBasis::CoreEffective { effective }) => {
            optional(effective, &format!("{path}.effective"), missing, length_m)
        }
        (StrandKind::Core, LengthBasis::CoreDrafted { drafted_length, draft }) => {
            let drafted = optional(
                drafted_length, &format!("{path}.drafted_length"), missing, length_m,
            )?;
            let ratio = optional(draft, &format!("{path}.draft"), missing, draft_ratio)?;
            drafted.zip(ratio).map(|(m, d)| positive(m / d, path)).transpose()
        }
        (
            StrandKind::ScyCover | StrandKind::DcyInnerCover | StrandKind::DcyOuterCover | StrandKind::AcyCover,
            LengthBasis::CoverFeed { feed },
        ) => optional(feed, &format!("{path}.feed"), missing, length_m),
        _ => Err(format!("{path}: length basis does not match the strand's physical role")),
    }
}

fn recorded_mass(tex: f64, metres: f64, path: &str) -> Result<f64, String> {
    // tex = g/km. Divide the larger factor first to avoid unnecessary
    // overflow/underflow of an otherwise representable positive mass.
    let scaled = positive(tex.max(metres) / 1000., path)?;
    positive(scaled * tex.min(metres), path)
}

fn lost_mass(before: f64, p: f64, path: &str) -> Result<f64, String> {
    positive(before * p, path)
}

// Every modeled loss fraction is defined relative to the incoming mass.
fn forward(
    before: Option<f64>,
    p: Option<f64>,
    path: &str,
) -> Result<(Option<f64>, Option<f64>), String> {
    if p == Some(0.) {
        return Ok((before, Some(0.)));
    }
    if let Some((before, p)) = before.zip(p) {
        Ok((Some(positive(before * (1. - p), path)?), Some(lost_mass(before, p, path)?)))
    } else {
        Ok((None, None))
    }
}

fn backward(
    after: Option<f64>,
    p: Option<f64>,
    path: &str,
) -> Result<(Option<f64>, Option<f64>), String> {
    if p == Some(0.) {
        return Ok((after, Some(0.)));
    }
    if let Some((after, p)) = after.zip(p) {
        let before = positive(after / (1. - p), path)?;
        Ok((Some(before), Some(lost_mass(before, p, path)?)))
    } else {
        Ok((None, None))
    }
}

fn masses(
    boundary: MassBoundary,
    input_mass: Option<f64>,
    plying: Option<f64>,
    processing: Option<f64>,
    path: &str,
) -> Result<Masses, String> {
    match boundary {
        MassBoundary::Supplied => {
            let (after_plying_g, plying_loss_g) = forward(input_mass, plying, path)?;
            let (retained_g, processing_loss_g) = forward(after_plying_g, processing, path)?;
            Ok(Masses {
                supplied_g: input_mass, plying_loss_g, after_plying_g, processing_loss_g, retained_g,
            })
        }
        MassBoundary::Retained => {
            let (after_plying_g, processing_loss_g) = backward(input_mass, processing, path)?;
            let (supplied_g, plying_loss_g) = backward(after_plying_g, plying, path)?;
            Ok(Masses {
                supplied_g, plying_loss_g, after_plying_g, processing_loss_g, retained_g: input_mass,
            })
        }
    }
}

fn strand_receipt(
    input: StrandInput,
    authored: YarnCount,
    source: Source,
    kind: StrandKind,
    path: &str,
    missing: &mut Vec<String>,
) -> Result<StrandReceipt, String> {
    let StrandInput::Active { boundary, count, length, losses } = input else {
        return Ok(StrandReceipt {
            kind, authored_count: authored, count_source: source, input,
            effective_tex: None, effective_length_m: None, modeled_plying: false, mass: Masses::unused(),
        });
    };
    let (mut tex, modeled_plying, derived_from_singles) = match count {
        CountBasis::AuthoredFinished => (Some(authored.tex()), false, false),
        CountBasis::EqualPly { specification, .. } => {
            let ply = specification.authored();
            if ply.count != authored {
                return Err(format!("{path}.count: ply count differs from the typed strand count"));
            }
            let multiple = ply.plies > 1;
            let finished = specification.finished_tex();
            if finished.is_none() {
                missing.push(format!("{path}.count.equal_ply.finished_tex"));
            }
            (finished, multiple, multiple && ply.basis == Basis::Single)
        }
    };
    let plying = if modeled_plying {
        optional(losses.plying, &format!("{path}.losses.plying"), missing, loss_fraction)?
    } else {
        if losses.plying.is_some() {
            return Err(format!("{path}.losses.plying: no plying operation in this row"));
        }
        // Identity for the explicitly unmodeled stage, not measured zero
        // factory loss of a yarn purchased at an authored finished count.
        Some(0.)
    };
    if boundary == MassBoundary::Retained && derived_from_singles {
        match plying {
            Some(value) if value == 0. => {}
            Some(_) => {
                return Err(format!(
                    "{path}.count: lossless single-based ply density cannot be a retained count with plying loss; supply finished count or supplied boundary"
                ));
            }
            None => {
                tex = None;
                missing.push(format!("{path}.count.retained_finished_tex"));
            }
        }
    }
    let processing = optional(
        losses.processing, &format!("{path}.losses.processing"), missing, loss_fraction,
    )?;
    let effective_m = resolve_length(length, kind, &format!("{path}.length"), missing)?;
    let input_mass = tex.zip(effective_m)
        .map(|(tex, m)| recorded_mass(tex, m, &format!("{path}.mass_g")))
        .transpose()?;
    Ok(StrandReceipt {
        kind, authored_count: authored, count_source: source, input,
        effective_tex: tex, effective_length_m: effective_m, modeled_plying,
        mass: masses(boundary, input_mass, plying, processing, &format!("{path}.mass_g"))?,
    })
}

/// Compensated sum of positive masses. A missing row means the total is
/// unknown, not the sum of the rows that happened to have lengths. Scan
/// every known mass anyway: the known subtotal is a nonnegative lower bound
/// that must remain representable independently of missing-row positions.
fn total_known(values: impl Iterator<Item = Option<f64>>, path: &str) -> Result<Option<f64>, String> {
    let (mut sum, mut correction) = (0_f64, 0_f64);
    let mut has_unknown = false;
    for value in values {
        let Some(value) = value else {
            has_unknown = true;
            continue;
        };
        let y = value - correction;
        let next = sum + y;
        if !next.is_finite() {
            return Err(format!("{path}: mass total overflow"));
        }
        correction = (next - sum) - y;
        sum = next;
    }
    if sum != 0. {
        positive(sum, path)?;
    }
    Ok((!has_unknown).then_some(sum))
}

fn sum_masses(rows: &[&Masses], path: &str) -> Result<Masses, String> {
    macro_rules! sum {
        ($field:ident) => {
            total_known(rows.iter().map(|m| m.$field), path)?
        };
    }
    Ok(Masses {
        supplied_g: sum!(supplied_g),
        plying_loss_g: sum!(plying_loss_g),
        after_plying_g: sum!(after_plying_g),
        processing_loss_g: sum!(processing_loss_g),
        retained_g: sum!(retained_g),
    })
}

fn closure_check(
    mass: Masses,
    maximum: &mut Option<f64>,
    path: &str,
) -> Result<(), String> {
    let total_loss = mass.plying_loss_g.zip(mass.processing_loss_g).map(|(p, q)| p + q);
    for (before, after, lost) in [
        (mass.supplied_g, mass.after_plying_g, mass.plying_loss_g),
        (mass.after_plying_g, mass.retained_g, mass.processing_loss_g),
        (mass.supplied_g, mass.retained_g, total_loss),
    ] {
        if let (Some(before), Some(after), Some(lost)) = (before, after, lost) {
            if before == 0. && after == 0. && lost == 0. {
                continue;
            }
            let reconstructed = after + lost;
            let error = (reconstructed / before - 1.).abs();
            if !error.is_finite() || error > CLOSURE_RELATIVE_TOLERANCE {
                return Err(format!("{path}: mass closure error {error}"));
            }
            *maximum = Some((*maximum).map_or(error, |max| max.max(error)));
        }
    }
    Ok(())
}

/// Validate the accounting input against the ordered, checked #201 fabric.
/// No process parameter, fibre density, or missing feed is inferred.
/// Derived mass refers only to the supplied count, length state and stated
/// losses, not a new legacy geometry or visual-density estimate.
pub fn evaluate(fabric: &Fabric, input: &LedgerInput) -> Result<LedgerReceipt, String> {
    if input.version != LEDGER_VERSION {
        return Err(format!("unsupported mass ledger version {}", input.version));
    }
    if fabric.uses().len() != input.feeds.len() {
        return Err("mass ledger must match every fabric feed, in order".into());
    }
    let mut missing = Vec::new();
    let area_m2 = if let Some(area) = input.area {
        Some(area_m2(area)?)
    } else {
        missing.push("area".into());
        None
    };
    let mut maximum = None;
    let mut active = false;
    let mut feeds = Vec::with_capacity(input.feeds.len());
    for (i, (fabric_feed, feed_input)) in fabric.uses().iter().zip(&input.feeds).enumerate() {
        let path = format!("feeds[{i}]");
        if fabric_feed.role != feed_input.role || fabric_feed.yarn.covering != feed_input.covering
            || fabric_feed.yarn.strands.len() != feed_input.strands.len()
        {
            return Err(format!("{path}: role, covering or strand count differs from the fabric"));
        }
        let mut strands = Vec::with_capacity(feed_input.strands.len());
        for (j, (strand, &accounting)) in fabric_feed.yarn.strands.iter().zip(&feed_input.strands).enumerate() {
            let path = format!("{path}.strands[{j}]");
            active |= matches!(accounting, StrandInput::Active { .. });
            let receipt = strand_receipt(accounting, strand.count, strand.source,
                kind(feed_input.covering, j)?, &path, &mut missing)?;
            closure_check(receipt.mass, &mut maximum, &path)?;
            strands.push(receipt);
        }
        let mass = sum_masses(&strands.iter().map(|r| &r.mass).collect::<Vec<_>>(), &path)?;
        closure_check(mass, &mut maximum, &path)?;
        feeds.push(FeedReceipt { role: feed_input.role, covering: feed_input.covering, strands, mass });
    }
    if !active {
        return Err("mass ledger needs at least one active strand".into());
    }
    // Use leaves rather than partial feed totals: a feed whose total is
    // unknown can still contribute a known lower bound to the material sum.
    let mass = sum_masses(&feeds.iter().flat_map(|f| &f.strands).map(|r| &r.mass)
        .collect::<Vec<_>>(), "material")?;
    closure_check(mass, &mut maximum, "material")?;
    let retained_gsm = mass.retained_g.zip(area_m2)
        .map(|(g, area)| positive(g / area, "retained_gsm")).transpose()?;
    if let (Some(gsm), Some(area), Some(g)) = (retained_gsm, area_m2, mass.retained_g) {
        let error = ((gsm * area) / g - 1.).abs();
        if !error.is_finite() || error > CLOSURE_RELATIVE_TOLERANCE {
            return Err(format!("material mass/area closure error {error}"));
        }
        maximum = Some(maximum.map_or(error, |max| max.max(error)));
    }
    Ok(LedgerReceipt {
        version: LEDGER_VERSION, area_input: input.area, area_m2, feeds, mass,
        retained_gsm, missing_inputs: missing, max_closure_relative_error: maximum,
    })
}
