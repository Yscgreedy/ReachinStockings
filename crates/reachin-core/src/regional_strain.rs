//! Explicit reference-domain allocation and surface-map diagnostics (#218).
//! A supplied body dimension or projection never substitutes for a surface path.
use crate::{
    fabric::Source,
    mass_ledger::{Area, AreaBasis, AreaUnit, LedgerReceipt, Length, LengthUnit, Ratio,
        LEDGER_VERSION, CLOSURE_RELATIVE_TOLERANCE},
    product::AssetRef,
    sizing::{Dimensions, Region, RestRegion, SizeChart},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const VERSION: u32 = 1;
const TOL: f64 = CLOSURE_RELATIVE_TOLERANCE;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceInterval {
    /// Half-open interval in the selected region's local relaxed axial mm.
    pub start_mm: f64,
    pub end_mm: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentInput {
    pub reference: ReferenceInterval,
    /// Authored/observed correspondence provenance, not inferred from projection.
    pub source: Source,
    /// Real surface arc lengths of the mapped axial and full hoop directions.
    pub axial_surface: Option<Length>,
    pub hoop_surface: Option<Length>,
    /// Length of the projection of the SAME mapped axial path.
    pub projected_axial: Option<Length>,
    /// Signed normalized dot product of mapped hoop and axial directions (F^T F).
    pub shear_cos: Option<Ratio>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub axial_min: f64,
    pub axial_max: f64,
    pub hoop_min: f64,
    pub hoop_max: f64,
    pub max_abs_shear: f64,
    /// An authored geometric acceptance window, not a physical textile limit.
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AreaSplit {
    Unknown,
    /// Area per relaxed axial mm is explicitly assumed uniform IN this region.
    UniformAxial { source: Source },
    /// Explicit aggregate reference area of the mapped intervals, not worn area.
    ExplicitMapped { area: Area },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionInput {
    pub region: Region,
    pub reference_area: Option<Area>,
    pub area_split: AreaSplit,
    pub segments: Vec<SegmentInput>,
    pub limits: Option<Limits>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionShare {
    /// Fraction of the WHOLE source strand assigned to this reference region.
    pub reference_fraction: f64,
    /// Fraction of that region's assigned strand in the mapped intervals.
    /// None remains unknown unless there is no/full reference coverage.
    pub mapped_fraction: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrandPartition {
    pub feed: usize,
    pub strand: usize,
    pub regions: [RegionShare; 6],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MaterialAllocation {
    Unknown,
    /// Explicit uniform per-strand effective length and retained mass per
    /// reference area across this entire ledger. Not implied by nominal GSM.
    UniformReferenceArea { source: Source },
    /// Caller-established shares of each actual #202 strand row, no duplicate
    /// feed/strand identities and no missing row. Not assumed for mixed yarns.
    Assigned { source: Source, rows: Vec<StrandPartition> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub version: u32,
    pub size: AssetRef,
    pub body: AssetRef,
    pub regions: [RegionInput; 6],
    pub material: MaterialAllocation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitStatus {
    Unknown,
    Below,
    Within,
    Above,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MappingStatus {
    Missing,
    Degenerate,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SegmentReport {
    pub input: SegmentInput,
    pub status: MappingStatus,
    pub reference_mm: f64,
    pub axial_surface_mm: Option<f64>,
    pub hoop_surface_mm: Option<f64>,
    pub projected_axial_mm: Option<f64>,
    /// Surface minus projection, NOT unallocated reference material.
    pub projection_gap_mm: Option<f64>,
    pub axial_stretch: Option<f64>,
    pub hoop_stretch: Option<f64>,
    pub axial_engineering_strain: Option<f64>,
    pub hoop_engineering_strain: Option<f64>,
    pub shear_cos: Option<f64>,
    pub area_ratio: Option<f64>,
    pub axial_limit: LimitStatus,
    pub hoop_limit: LimitStatus,
    pub shear_limit: LimitStatus,
}

/// Constituent totals are optional, and exact zeros are not missing evidence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Split {
    pub reference: Option<f64>,
    pub mapped: Option<f64>,
    pub unresolved: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct StrandReport {
    pub feed: usize,
    pub strand: usize,
    pub effective_length_m: Split,
    pub retained_g: Split,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RegionReport {
    pub rest: RestRegion,
    /// Selected nominal chart body row, not correspondence evidence.
    pub body: Dimensions,
    pub segments: Vec<SegmentReport>,
    pub uncovered_reference: Vec<ReferenceInterval>,
    pub reference_length_mm: Split,
    /// Subsets of mapped reference that still lack valid full strain evidence.
    /// These are diagnostics, never counted again as uncovered material.
    pub mapped_but_missing_surface_mm: f64,
    pub mapped_but_degenerate_mm: f64,
    pub reference_area_m2: Split,
    pub material: Vec<StrandReport>,
    pub effective_length_m: Split,
    pub retained_g: Split,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub input: Input,
    pub body_table: AssetRef,
    pub regions: Vec<RegionReport>,
    /// Original whole-domain #202 receipt (including units and provenance).
    pub material_source: Option<LedgerReceipt>,
    pub reference_length_mm: Split,
    pub reference_area_m2: Split,
    pub effective_length_m: Split,
    pub retained_g: Split,
    pub max_relative_closure_error: f64,
}

fn nonnegative(v: f64) -> Result<f64, String> {
    if v == 0. || (v > 0. && v.is_normal()) { Ok(v) }
    else { Err("expected nonnegative finite normal value or exact zero".into()) }
}

fn positive(v: f64) -> Result<f64, String> {
    if v > 0. && v.is_normal() { Ok(v) }
    else { Err("expected finite positive normal value".into()) }
}

fn length_mm(v: Length) -> Result<f64, String> {
    let scale = match v.unit { LengthUnit::Mm => 1., LengthUnit::Cm => 10., LengthUnit::M => 1000. };
    nonnegative(nonnegative(v.value)? * scale)
}

fn area_m2(v: Area) -> Result<f64, String> {
    if v.basis != AreaBasis::RelaxedMaterial { return Err("expected relaxed material area".into()); }
    let scale = match v.unit { AreaUnit::Mm2 => 1e6, AreaUnit::Cm2 => 1e4, AreaUnit::M2 => 1. };
    positive(positive(v.value)? / scale)
}

fn fraction(v: f64) -> Result<f64, String> {
    if (0. ..=1.).contains(&v) { nonnegative(v) }
    else { Err("fraction outside [0,1]".into()) }
}

fn ratio(num: f64, den: f64) -> Result<f64, String> {
    positive(den)?;
    nonnegative(num)?;
    if num == 0. { Ok(0.) } else { positive(num / den) }
}

fn mul(a: f64, b: f64) -> Result<f64, String> {
    nonnegative(a)?;
    nonnegative(b)?;
    if a == 0. || b == 0. { Ok(0.) } else { positive(a * b) }
}

/// Reject an overflowing known lower bound even if any constituent is unknown.
fn sum(values: impl Iterator<Item=Option<f64>>) -> Result<Option<f64>, String> {
    let (mut total, mut correction) = (0_f64, 0_f64);
    let mut missing = false;
    for value in values {
        let Some(value) = value else { missing = true; continue; };
        let y = nonnegative(value)? - correction;
        let next = nonnegative(total + y)?;
        correction = (next - total) - y;
        total = next;
    }
    Ok((!missing).then_some(total))
}

fn sum_split(rows: impl Iterator<Item=Split> + Clone) -> Result<Split, String> {
    Ok(Split {
        reference: sum(rows.clone().map(|s| s.reference))?,
        mapped: sum(rows.clone().map(|s| s.mapped))?,
        unresolved: sum(rows.map(|s| s.unresolved))?,
    })
}

fn close(expected: f64, actual: f64, maximum: &mut f64) -> Result<(), String> {
    nonnegative(expected)?;
    nonnegative(actual)?;
    let error = if expected == 0. { if actual == 0. { 0. } else { f64::INFINITY } }
        else { (actual / expected - 1.).abs() };
    if !error.is_finite() || error > TOL { return Err(format!("reference ledger closure error {error}")); }
    *maximum = (*maximum).max(error);
    Ok(())
}

fn check(split: Split, maximum: &mut f64) -> Result<(), String> {
    if let Some(total) = split.reference {
        let known = sum([split.mapped, split.unresolved].into_iter().map(|v| Some(v.unwrap_or(0.))))?.unwrap();
        if known > total && (total == 0. || known / total - 1. > TOL) {
            return Err("known mapped/unresolved lower bound exceeds reference".into());
        }
        if split.mapped.is_some() && split.unresolved.is_some() { close(total, known, maximum)?; }
    }
    Ok(())
}

fn portion(value: Option<f64>, share: Option<f64>) -> Result<Option<f64>, String> {
    if let Some(v) = value { nonnegative(v)?; }
    if let Some(s) = share { fraction(s)?; }
    if value == Some(0.) || share == Some(0.) { return Ok(Some(0.)); }
    value.zip(share).map(|(v,s)| mul(v,s)).transpose()
}

fn split(value: Option<f64>, mapped: Option<f64>, unresolved: Option<f64>) -> Result<Split, String> {
    Ok(Split { reference:value, mapped:portion(value,mapped)?, unresolved:portion(value,unresolved)? })
}

fn interval_len(i: ReferenceInterval) -> Result<f64, String> {
    nonnegative(i.start_mm)?;
    positive(i.end_mm)?;
    positive(i.end_mm - i.start_mm)
}

fn limit(value: Option<f64>, range: Option<(f64,f64)>) -> LimitStatus {
    match value.zip(range) {
        None => LimitStatus::Unknown,
        Some((x,(lo,_))) if x < lo => LimitStatus::Below,
        Some((x,(_,hi))) if x > hi => LimitStatus::Above,
        Some(_) => LimitStatus::Within,
    }
}

fn segment(input: SegmentInput, hoop_ref: f64, limits: Option<Limits>) -> Result<SegmentReport, String> {
    let axial_ref = interval_len(input.reference)?;
    let axial = input.axial_surface.map(length_mm).transpose()?;
    let hoop = input.hoop_surface.map(length_mm).transpose()?;
    let projection = input.projected_axial.map(length_mm).transpose()?;
    let shear = input.shear_cos.map(|x| x.value);
    if shear.is_some_and(|s| !(-1. ..=1.).contains(&s)) { return Err("invalid shear cosine".into()); }
    if let Some(s) = shear { nonnegative(s.abs())?; }
    if projection.zip(axial).is_some_and(|(p,a)| p > a) { return Err("projection exceeds its surface path".into()); }
    let degenerate = axial == Some(0.) || hoop == Some(0.) || shear.is_some_and(|s| s.abs() == 1.);
    let status = if degenerate { MappingStatus::Degenerate }
        else if axial.is_some() && hoop.is_some() && shear.is_some() { MappingStatus::Complete }
        else { MappingStatus::Missing };
    let ax = if degenerate { None } else { axial.map(|x| ratio(x,axial_ref)).transpose()? };
    let hu = if degenerate { None } else { hoop.map(|x| ratio(x,hoop_ref)).transpose()? };
    let sh = if degenerate { None } else { shear };
    let projection_gap_mm = axial.zip(projection).map(|(a,p)| nonnegative(a-p)).transpose()?;
    let area_ratio = ax.zip(hu).zip(sh).map(|((a,h),s)| {
        mul(mul(a,h)?, positive(((1.-s)*(1.+s)).sqrt())?)
    }).transpose()?;
    Ok(SegmentReport {
        input,status,reference_mm:axial_ref,axial_surface_mm:axial,hoop_surface_mm:hoop,
        projected_axial_mm:projection,projection_gap_mm,
        axial_stretch:ax,hoop_stretch:hu,
        axial_engineering_strain:ax.map(|x| x-1.),hoop_engineering_strain:hu.map(|x| x-1.),shear_cos:sh,area_ratio,
        axial_limit:limit(ax,limits.map(|l| (l.axial_min,l.axial_max))),
        hoop_limit:limit(hu,limits.map(|l| (l.hoop_min,l.hoop_max))),
        shear_limit:limit(sh.map(f64::abs),limits.map(|l| (0.,l.max_abs_shear))),
    })
}

fn region(input: &RegionInput, rest: RestRegion, body: Dimensions, maximum: &mut f64) -> Result<RegionReport,String> {
    if input.region != rest.dimensions.region { return Err("region identity/order differs from SizeChart".into()); }
    let total = positive(rest.dimensions.length_mm)?;
    let hoop_ref = positive(rest.dimensions.circumference_mm)?;
    if let Some(l) = input.limits
        && (positive(l.axial_min)? > positive(l.axial_max)? || positive(l.hoop_min)? > positive(l.hoop_max)?
            || fraction(l.max_abs_shear)? >= 1.) { return Err("invalid authored geometric limits".into()); }
    let area = input.reference_area.map(area_m2).transpose()?;
    let mut segments = Vec::new();
    let mut gaps = Vec::new();
    let mut previous = 0.;
    for s in &input.segments {
        interval_len(s.reference)?;
        if s.reference.start_mm < previous || s.reference.end_mm > total {
            return Err("unsorted, overlapping or out-of-domain reference interval".into());
        }
        if s.reference.start_mm > previous { gaps.push(ReferenceInterval { start_mm:previous,end_mm:s.reference.start_mm }); }
        segments.push(segment(*s,hoop_ref,input.limits)?);
        previous = s.reference.end_mm;
    }
    if previous < total { gaps.push(ReferenceInterval { start_mm:previous,end_mm:total }); }
    let mapped = sum(segments.iter().map(|s| Some(s.reference_mm)))?.unwrap();
    let unresolved = sum(gaps.iter().map(|g| Some(g.end_mm-g.start_mm)))?.unwrap();
    let length_split = Split { reference:Some(total), mapped:Some(mapped), unresolved:Some(unresolved) };
    check(length_split,maximum)?;
    let area_split = match input.area_split {
        AreaSplit::ExplicitMapped { area: a } => {
            let assigned = area_m2(a)?;
            if mapped == 0. { return Err("positive mapped area without mapped reference".into()); }
            if let Some(full) = area {
                if unresolved == 0. { close(full,assigned,maximum)?; Split { reference:area,mapped:Some(assigned),unresolved:Some(0.) } }
                else {
                    if assigned >= full { return Err("mapped area exhausts a partial reference region".into()); }
                    Split { reference:area,mapped:Some(assigned),unresolved:Some(positive(full-assigned)?) }
                }
            } else if unresolved == 0. {
                // The caller explicitly supplied the entire mapped reference
                // area. Full reference coverage makes this an identity, not a
                // uniform-density assumption or a guessed missing area.
                Split { reference:Some(assigned),mapped:Some(assigned),unresolved:Some(0.) }
            } else { Split { reference:None,mapped:Some(assigned),unresolved:None } }
        }
        AreaSplit::UniformAxial { .. } => split(area,Some(ratio(mapped,total)?),Some(ratio(unresolved,total)?))?,
        AreaSplit::Unknown => split(area,
            if mapped==0. { Some(0.) } else if unresolved==0. { Some(1.) } else { None },
            if unresolved==0. { Some(0.) } else if mapped==0. { Some(1.) } else { None })?,
    };
    check(area_split,maximum)?;
    let missing = sum(segments.iter().filter(|s| s.status==MappingStatus::Missing).map(|s| Some(s.reference_mm)))?.unwrap();
    let degenerate = sum(segments.iter().filter(|s| s.status==MappingStatus::Degenerate).map(|s| Some(s.reference_mm)))?.unwrap();
    Ok(RegionReport { rest,body,segments,uncovered_reference:gaps,reference_length_mm:length_split,
        mapped_but_missing_surface_mm:missing,mapped_but_degenerate_mm:degenerate,
        reference_area_m2:area_split,material:Vec::new(),effective_length_m:Split::default(),retained_g:Split::default() })
}

fn shares(row: RegionShare, reg: &RegionReport) -> Result<(f64,Option<f64>,Option<f64>),String> {
    let assigned = fraction(row.reference_fraction)?;
    let explicit = row.mapped_fraction.map(fraction).transpose()?;
    let fixed = if reg.reference_length_mm.mapped == Some(0.) { Some(0.) }
        else if reg.reference_length_mm.unresolved == Some(0.) { Some(1.) }
        else { None };
    if assigned != 0. && fixed.zip(explicit).is_some_and(|(a,b)| a!=b) {
        return Err("material split contradicts empty/full mapped reference".into());
    }
    let mapped = fixed.or(explicit);
    Ok((assigned,mapped,mapped.map(|x| 1.-x)))
}

#[allow(clippy::too_many_arguments)]
fn make_row(feed:usize,strand:usize,length:Option<f64>,mass:Option<f64>,
    share:Option<f64>,mapped:Option<f64>,unresolved:Option<f64>, maximum:&mut f64) -> Result<StrandReport,String> {
    let l = split(portion(length,share)?,mapped,unresolved)?;
    let g = split(portion(mass,share)?,mapped,unresolved)?;
    check(l,maximum)?;
    check(g,maximum)?;
    Ok(StrandReport { feed,strand,effective_length_m:l,retained_g:g })
}

/// Report a single explicitly selected reference garment domain. No geometry,
/// solver, legacy UV reference, pressure or constitutive model is modified.
pub fn evaluate(chart:&SizeChart,input:&Input,ledger:Option<&LedgerReceipt>) -> Result<Report,String> {
    if input.version != VERSION { return Err("unsupported regional strain version".into()); }
    let c=chart.input();
    let size=c.sizes.iter().find(|s| s.key==input.size).ok_or("unknown/stale rest size key")?;
    let body=c.body_table.data.bodies.iter().find(|b| b.key==input.body).ok_or("unknown/stale body key")?;
    let mut maximum=0.;
    let mut regions=Vec::new();
    for ((r,rest),b) in input.regions.iter().zip(size.data.regions).zip(body.data) {
        regions.push(region(r,rest,b,&mut maximum)?);
    }
    let lengths=sum_split(regions.iter().map(|r| r.reference_length_mm))?;
    let areas=sum_split(regions.iter().map(|r| r.reference_area_m2))?;
    check(lengths,&mut maximum)?;
    check(areas,&mut maximum)?;
    let mut material_source=None;
    let mut effective_length_m=Split::default();
    let mut retained_g=Split::default();
    if let Some(ledger)=ledger {
        if ledger.version != LEDGER_VERSION { return Err("unsupported source mass ledger".into()); }
        let authored=ledger.area_input.map(area_m2).transpose()?;
        match (authored,ledger.area_m2) {
            (Some(a),Some(b)) => close(a,b,&mut maximum)?,
            (None,None) => {},
            _ => return Err("inconsistent source ledger area".into()),
        }
        if let Some(a)=authored {
            if let Some(b)=areas.reference { close(a,b,&mut maximum)?; }
            // Missing full region areas must not mask an impossible known lower bound.
            let mut lower=Vec::new();
            for r in &regions {
                let x=r.reference_area_m2;
                let constituents=sum([x.mapped,x.unresolved].into_iter().map(|v| Some(v.unwrap_or(0.))))?.unwrap();
                lower.push(Some(x.reference.unwrap_or(0.).max(constituents)));
            }
            let known=sum(lower.into_iter())?.unwrap();
            if known>a && known/a-1.>TOL { return Err("known relaxed area lower bound exceeds source ledger".into()); }
        }
        let mut assigned=HashMap::new();
        if let MaterialAllocation::Assigned { rows,.. }=&input.material {
            for row in rows {
                if assigned.insert((row.feed,row.strand),row).is_some() { return Err("duplicate material strand assignment".into()); }
            }
        }
        let mut source=Vec::new();
        for (fi,f) in ledger.feeds.iter().enumerate() {
            if f.strands.is_empty() { return Err("empty source ledger feed".into()); }
            // The source receipt is publicly inspectable/mutable. Check the
            // retained subtotal we consume against its actual leaf quantities.
            // Other source fields are preserved, not re-derived by this API.
            let feed_mass = sum(f.strands.iter().map(|s| s.mass.retained_g))?;
            match (feed_mass, f.mass.retained_g) {
                (Some(a),Some(b)) => close(a,b,&mut maximum)?,
                (None,None) => {},
                _ => return Err(format!("inconsistent source retained mass feed {fi}")),
            }
            for (si,s) in f.strands.iter().enumerate() {
                let length=s.effective_length_m;
                let mass=s.mass.retained_g;
                // An explicitly unused source strand carries zero effective material, not a length observation.
                let length=if matches!(s.input,crate::mass_ledger::StrandInput::Unused {..}) {
                    if length.is_some() || mass!=Some(0.) { return Err("inconsistent explicitly unused strand".into()); }
                    Some(0.)
                } else {
                    // #202 active rows have positive normal effective lengths
                    // and retained masses when known. A zero is reserved for
                    // explicit non-consumption; None remains unknown.
                    if let Some(v)=length { positive(v)?; }
                    if let Some(v)=mass { positive(v)?; }
                    length
                };
                source.push(StrandReport { feed:fi,strand:si,
                    effective_length_m:Split { reference:length,..Split::default() },
                    retained_g:Split { reference:mass,..Split::default() } });
                let explicit=if matches!(&input.material,MaterialAllocation::Assigned {..}) {
                    let row=assigned.remove(&(fi,si)).ok_or("missing material strand assignment")?;
                    let total=sum(row.regions.iter().map(|r| Some(r.reference_fraction)))?.unwrap();
                    close(1.,total,&mut maximum)?;
                    Some(row)
                } else { None };
                for (i,r) in regions.iter_mut().enumerate() {
                    let (share,mapped,unresolved)=match &input.material {
                        MaterialAllocation::Unknown => (None,None,None),
                        MaterialAllocation::Assigned {..} => {
                            let (a,m,u)=shares(explicit.unwrap().regions[i],r)?;
                            (Some(a),m,u)
                        }
                        MaterialAllocation::UniformReferenceArea {..}=> {
                            // The declared homogeneity is only applicable with a complete relaxed area identity.
                            let share=authored.zip(areas.reference).zip(r.reference_area_m2.reference)
                                .map(|((a,_),b)| ratio(b,a)).transpose()?;
                            let m=r.reference_area_m2.mapped.zip(r.reference_area_m2.reference)
                                .map(|(x,a)| ratio(x,a)).transpose()?;
                            let u=r.reference_area_m2.unresolved.zip(r.reference_area_m2.reference)
                                .map(|(x,a)| ratio(x,a)).transpose()?;
                            (share,m,u)
                        }
                    };
                    r.material.push(make_row(fi,si,length,mass,share,mapped,unresolved,&mut maximum)?);
                }
                // Validate explicit complete assignments against each source row, not just combined totals.
                let index=source.len()-1;
                let l=sum_split(regions.iter().map(|r| r.material[index].effective_length_m))?;
                let g=sum_split(regions.iter().map(|r| r.material[index].retained_g))?;
                if let Some((a,b))=length.zip(l.reference) { close(a,b,&mut maximum)?; }
                if let Some((a,b))=mass.zip(g.reference) { close(a,b,&mut maximum)?; }
                check(l,&mut maximum)?;
                check(g,&mut maximum)?;
            }
        }
        if !assigned.is_empty() || source.is_empty() { return Err("unknown material strand assignment or empty source ledger".into()); }
        let source_mass=sum(source.iter().map(|r| r.retained_g.reference))?;
        match (source_mass,ledger.mass.retained_g) {
            (Some(a),Some(b))=>close(a,b,&mut maximum)?,
            (None,None)=>{},
            _=>return Err("inconsistent source retained mass total".into()),
        }
        for r in &mut regions {
            r.effective_length_m=sum_split(r.material.iter().map(|m| m.effective_length_m))?;
            r.retained_g=sum_split(r.material.iter().map(|m| m.retained_g))?;
            check(r.effective_length_m,&mut maximum)?;
            check(r.retained_g,&mut maximum)?;
        }
        // Sum leaves to retain known lower bounds even across partial regions.
        let mut l=sum_split(regions.iter().flat_map(|r| &r.material).map(|m| m.effective_length_m))?;
        let mut g=sum_split(regions.iter().flat_map(|r| &r.material).map(|m| m.retained_g))?;
        let source_length=sum(source.iter().map(|r| r.effective_length_m.reference))?;
        if let Some((a,b))=source_length.zip(l.reference) { close(a,b,&mut maximum)?; }
        if let Some((a,b))=source_mass.zip(g.reference) { close(a,b,&mut maximum)?; }
        l.reference=source_length;
        g.reference=source_mass;
        check(l,&mut maximum)?;
        check(g,&mut maximum)?;
        effective_length_m=l;
        retained_g=g;
        material_source=Some(ledger.clone());
    } else if !matches!(&input.material,MaterialAllocation::Unknown) {
        return Err("material allocation requires a source ledger".into());
    }
    Ok(Report { input:input.clone(),body_table:c.body_table.key.clone(),regions,material_source,
        reference_length_mm:lengths,reference_area_m2:areas,effective_length_m,retained_g,max_relative_closure_error:maximum })
}
