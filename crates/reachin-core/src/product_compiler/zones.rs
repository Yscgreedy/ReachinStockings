//! Opt-in material-domain compiler. No changes to the V1 recipe or baker.
use crate::{
    fabric::{Fabric, Role},
    knit_structure::{Boundary, Chart, Extra, Pattern},
    product::{Asset, AssetRef},
    sizing::Region,
    stitch_chart::{ReferenceCorner, StitchChart, valid_id as valid_chart_id},
};
use serde::Serialize;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Waistband,
    Panty,
    Gusset,
    Cuff,
    Shaft,
    Knee,
    Ankle,
    Heel,
    Sole,
    Toe,
    Foot,
    Calf,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Domain {
    Leg(StitchChart),
    /// One material domain for both sides. Never invent an anatomical leg.
    Shared {
        piece_id: String,
        chart_id: String,
        mapping_version: u32,
        rest_pattern: AssetRef,
        size_mm: [f64; 2],
        counts: [u32; 2],
    },
}

impl Domain {
    pub fn dimensions(&self) -> ([f64; 2], [u32; 2]) {
        match self {
            Self::Leg(chart) => {
                let r = chart.rest();
                (
                    [r.dimensions.circumference_mm, r.dimensions.length_mm],
                    [r.needles.get(), r.courses.get()],
                )
            }
            Self::Shared {
                size_mm, counts, ..
            } => (*size_mm, *counts),
        }
    }

    fn same_panel(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Leg(a), Self::Leg(b)) => {
                let (a, b) = (a.identity(), b.identity());
                a.piece_id == b.piece_id
                    && a.side == b.side
                    && a.chart_id == b.chart_id
                    && a.region == b.region
            }
            (
                Self::Shared {
                    piece_id: a,
                    chart_id: b,
                    ..
                },
                Self::Shared {
                    piece_id: c,
                    chart_id: d,
                    ..
                },
            ) => a == c && b == d,
            _ => false,
        }
    }
}

/// One versioned program binds the stitch repeat to its ordered yarn slots.
pub struct Program {
    pub fabric: Fabric,
    pub pattern: Pattern,
    pub extra: Extra,
    pub diameter_mm: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Binding {
    pub zone: Zone,
    pub program: AssetRef,
    pub craft: AssetRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Mode {
    Replace,
    Add,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Mask {
    /// Half-open [start, start+count). U wraps, V never wraps.
    Band {
        start: [u32; 2],
        count: [u32; 2],
        feather: [f64; 2],
    },
    /// Mapped Craft Regions V1 toe/heel or legacy gusset channel.
    Reinforcement,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Rule {
    pub binding: Binding,
    pub mode: Mode,
    pub mask: Mask,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Panel {
    pub domain: Domain,
    pub base: Binding,
    /// Low to high priority. Later replacements take precedence.
    pub rules: Vec<Rule>,
    pub keep_courses: Range<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CraftSample {
    pub toe_heel: [f32; 2],
    pub gusset: f32,
    pub directions: [[f32; 3]; 2],
}

impl CraftSample {
    pub fn valid(&self) -> bool {
        let [a, b] = self.directions;
        let dot = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
        let cross = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        self.toe_heel.iter().all(|w| (0.0..=1.).contains(w))
            && (0.0..=1.).contains(&self.gusset)
            && (dot(a, a) - 1.).abs() < 1e-4
            && (dot(b, b) - 1.).abs() < 1e-4
            && dot(cross, cross) > 1e-10
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Mix {
    /// Base first, then one entry per rule. Additions do not reduce the base.
    pub weights: Vec<f64>,
    pub cut: bool,
    pub craft: Option<CraftSample>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Usage {
    pub role: Role,
    pub tex: f64,
    pub length_mm: f64,
    pub mass_g: f64,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Amount {
    pub weighted_stitches: f64,
    pub area_mm2: f64,
    pub feeds: Vec<Usage>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Row {
    pub binding: Binding,
    pub mode: Mode,
    pub unsupported: Option<String>,
    pub kept: Amount,
    pub cut: Amount,
}

#[derive(Clone, Debug, Serialize)]
pub struct CompiledPanel {
    panel: Panel,
    rows: Vec<Row>,
    pub missing_craft_cells: u64,
}
impl CompiledPanel {
    pub fn panel(&self) -> &Panel {
        &self.panel
    }
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Check full chart identity, rest revision and stitch counts before lookup.
    pub fn at_address(
        &self,
        reference: &ReferenceCorner,
        craft: Option<CraftSample>,
    ) -> Result<Mix, String> {
        let Domain::Leg(chart) = &self.panel.domain else {
            return Err("shared panel has no leg address".into());
        };
        chart
            .project(reference)
            .map_err(|e| format!("invalid zone address: {e:?}"))?;
        let a = &reference.address;
        self.at_cell([a.needle.index, a.course.index], craft)
    }

    pub fn at_cell(&self, cell: [u32; 2], craft: Option<CraftSample>) -> Result<Mix, String> {
        let (_, counts) = self.panel.domain.dimensions();
        if cell[0] >= counts[0] || cell[1] >= counts[1] {
            return Err("outside material cells".into());
        }
        let mut weights = vec![0.; self.rows.len()];
        let craft = craft.filter(CraftSample::valid);
        self.resolve(cell, counts, craft, &mut weights);
        Ok(Mix {
            weights,
            cut: !self.panel.keep_courses.contains(&cell[1]),
            craft,
        })
    }

    fn resolve(
        &self,
        cell: [u32; 2],
        counts: [u32; 2],
        craft: Option<CraftSample>,
        weights: &mut [f64],
    ) {
        let mut remainder = 1.;
        for (i, rule) in self.panel.rules.iter().enumerate().rev() {
            let mask = if self.rows[i + 1].unsupported.is_some() {
                0.
            } else {
                match rule.mask {
                    Mask::Reinforcement => craft.map_or(0., |s| {
                        f64::from(match rule.binding.zone {
                            Zone::Toe => s.toe_heel[0],
                            Zone::Heel => s.toe_heel[1],
                            Zone::Gusset => s.gusset,
                            _ => unreachable!("validated channel"),
                        })
                    }),
                    Mask::Band {
                        start,
                        count,
                        feather,
                    } => {
                        let mut weight = 1.;
                        for k in 0..2 {
                            if k == 0 && count[0] == counts[0] {
                                continue;
                            }
                            let mut t = f64::from(cell[k]) + 0.5 - f64::from(start[k]);
                            if k == 0 {
                                t = t.rem_euclid(f64::from(counts[0]))
                            }
                            let edge = t.min(f64::from(count[k]) - t);
                            if edge <= 0. {
                                weight = 0.;
                                break;
                            }
                            if feather[k] > 0. {
                                weight *= (edge / feather[k]).min(1.)
                            }
                        }
                        weight
                    }
                }
            };
            weights[i + 1] = match rule.mode {
                Mode::Add => mask,
                Mode::Replace => {
                    let take = remainder * mask;
                    remainder -= take;
                    take
                }
            };
        }
        weights[0] = remainder;
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub version: u32,
    pub product: AssetRef,
    pub panels: Vec<CompiledPanel>,
    pub totals: Vec<ProgramTotal>,
}

/// Material totals keep additions separate from replacement coverage.
#[derive(Debug, Serialize)]
pub struct ProgramTotal {
    pub program: AssetRef,
    pub mode: Mode,
    pub kept: Amount,
    pub cut: Amount,
}

impl Report {
    fn record(&mut self, row: &Row) -> Result<(), String> {
        if row.unsupported.is_some() {
            return Ok(());
        }
        if let Some(total) = self
            .totals
            .iter_mut()
            .find(|t| t.program == row.binding.program && t.mode == row.mode)
        {
            for (sum, amount) in [(&mut total.kept, &row.kept), (&mut total.cut, &row.cut)] {
                sum.weighted_stitches += amount.weighted_stitches;
                sum.area_mm2 += amount.area_mm2;
                for (a, b) in sum.feeds.iter_mut().zip(&amount.feeds) {
                    a.length_mm += b.length_mm;
                    a.mass_g += b.mass_g;
                    if !a.mass_g.is_finite() {
                        return Err("product mass overflow".into());
                    }
                }
            }
        } else {
            self.totals.push(ProgramTotal {
                program: row.binding.program.clone(),
                mode: row.mode,
                kept: row.kept.clone(),
                cut: row.cut.clone(),
            });
        }
        Ok(())
    }
}

fn base_matches_region(zone: Zone, region: Region) -> bool {
    match region {
        Region::Foot => matches!(zone, Zone::Foot | Zone::Toe | Zone::Heel | Zone::Sole),
        Region::Ankle => zone == Zone::Ankle,
        Region::Calf => zone == Zone::Calf,
        Region::Knee => zone == Zone::Knee,
        Region::Shaft => zone == Zone::Shaft,
        Region::Cuff => zone == Zone::Cuff,
    }
}

fn validate(panel: &Panel) -> Result<(), String> {
    let (size, [n, h]) = panel.domain.dimensions();
    if let Domain::Shared {
        piece_id,
        chart_id,
        mapping_version,
        rest_pattern,
        ..
    } = &panel.domain
        && (!valid_chart_id(piece_id)
            || !valid_chart_id(chart_id)
            || *mapping_version == 0
            || !valid_chart_id(&rest_pattern.id)
            || rest_pattern.revision == 0)
    {
        return Err("invalid shared panel identity".into());
    }
    if n == 0
        || h == 0
        || u64::from(n) * u64::from(h) > 16_000_000
        || size.iter().any(|v| !v.is_finite() || *v <= 0.)
        || panel.keep_courses.start > panel.keep_courses.end
        || panel.keep_courses.end > h
    {
        return Err("invalid panel dimensions or cut".into());
    }
    for b in std::iter::once(&panel.base).chain(panel.rules.iter().map(|r| &r.binding)) {
        if !b.program.has_valid_identity() || !b.craft.has_valid_identity() {
            return Err("invalid binding".into());
        }
        let shared = matches!(b.zone, Zone::Waistband | Zone::Panty | Zone::Gusset);
        if shared != matches!(panel.domain, Domain::Shared { .. }) {
            return Err("zone ownership mismatch".into());
        }
    }
    // Rules name explicit craft applications; only the base assigns the
    // whole chart's anatomical material domain.
    if let Domain::Leg(chart) = &panel.domain
        && !base_matches_region(panel.base.zone, chart.identity().region)
    {
        return Err(format!(
            "base zone {:?} does not match chart region {:?}",
            panel.base.zone,
            chart.identity().region
        ));
    }
    for rule in &panel.rules {
        match rule.mask {
            Mask::Reinforcement
                if !matches!(rule.binding.zone, Zone::Toe | Zone::Heel | Zone::Gusset) =>
            {
                return Err("expected toe/heel/gusset".into());
            }
            Mask::Band {
                start: [x, y],
                count: [w, l],
                feather,
            } if x >= n
                || w == 0
                || w > n
                || y >= h
                || l == 0
                || l > h - y
                || feather.iter().any(|f| !f.is_finite() || *f < 0.) =>
            {
                return Err("invalid zone band".into());
            }
            _ => (),
        }
    }
    Ok(())
}

// All supported stitch and half-pile patterns close on a 4x4 repeat.
// Preserve the phase of individual needle spans at cuts and transitions.
#[derive(Clone)]
struct FeedRepeat {
    role: Role,
    length_mm: [f64; 16],
    tex: f64,
}
fn repeat(program: &Program, pitch: [f64; 2]) -> Result<Vec<FeedRepeat>, String> {
    let chart = Chart::repeat(program.pattern, 4, 4, Boundary::Periodic)?;
    let sample = chart.swatch(
        &program.fabric,
        pitch,
        program.diameter_mm,
        &[program.extra; 4],
    )?;
    let mut feeds = Vec::new();
    for entry in sample.ledger.feeds {
        let mut length_mm = [0.; 16];
        for route in sample.routes.iter().filter(|r| r.role == entry.role) {
            for (x, length) in route.needle_lengths_mm().enumerate() {
                length_mm[route.course * 4 + x] = length;
            }
        }
        let tex = entry.strands[0].authored_count.tex();
        feeds.push(FeedRepeat {
            role: entry.role,
            length_mm,
            tex,
        });
    }
    Ok(feeds)
}

impl Amount {
    fn empty(feeds: &[FeedRepeat]) -> Self {
        Self {
            feeds: feeds
                .iter()
                .map(|f| Usage {
                    role: f.role,
                    tex: f.tex,
                    length_mm: 0.,
                    mass_g: 0.,
                })
                .collect(),
            ..Self::default()
        }
    }
    fn accumulate(&mut self, weight: f64, phase: usize, feeds: &[FeedRepeat]) {
        self.weighted_stitches += weight;
        for (usage, feed) in self.feeds.iter_mut().zip(feeds) {
            usage.length_mm += weight * feed.length_mm[phase];
        }
    }
    fn finish(&mut self, area: f64, feeds: &[FeedRepeat]) -> Result<(), String> {
        self.area_mm2 = self.weighted_stitches * area;
        for (usage, feed) in self.feeds.iter_mut().zip(feeds) {
            usage.mass_g = usage.length_mm * 1e-6 * feed.tex;
            if !usage.mass_g.is_finite() {
                return Err("zone mass overflow".into());
            }
        }
        Ok(())
    }
}

/// Compile one product/size. The caller maps panel cells to legacy garment UV
/// and coverage/directions, only when a reinforcement mask requests them.
pub fn compile(
    product: &AssetRef,
    panels: &[Panel],
    programs: &[Asset<Program>],
    craft: impl Fn(&Domain, [u32; 2]) -> Option<CraftSample>,
) -> Result<Report, String> {
    if !product.has_valid_identity() || panels.is_empty() {
        return Err("missing product or panels".into());
    }
    for (i, p) in programs.iter().enumerate() {
        if !p.key.has_valid_identity() || programs[..i].iter().any(|a| a.key == p.key) {
            return Err("invalid or duplicate program key".into());
        }
    }
    let mut report = Report {
        version: 1,
        product: product.clone(),
        panels: vec![],
        totals: vec![],
    };
    for panel in panels {
        validate(panel)?;
        if let Some(prev) = report
            .panels
            .iter()
            .find(|p| p.panel.domain.same_panel(&panel.domain))
        {
            if matches!(panel.domain, Domain::Shared { .. }) && &prev.panel == panel {
                continue;
            }
            return Err("duplicate or conflicting panel identity".into());
        }
        let (size, counts) = panel.domain.dimensions();
        let pitch = [
            size[0] / f64::from(counts[0]),
            size[1] / f64::from(counts[1]),
        ];
        let mut compiled = CompiledPanel {
            panel: panel.clone(),
            rows: vec![],
            missing_craft_cells: 0,
        };
        let mut repeats = Vec::new();
        // Short rows can reference the same stitch program many times.
        // Repeat geometry depends on this panel's pitch, not the rule mask.
        let mut cache = std::collections::BTreeMap::new();
        let bindings = std::iter::once((&panel.base, Mode::Replace))
            .chain(panel.rules.iter().map(|r| (&r.binding, r.mode)));
        for (binding, mode) in bindings {
            let result = cache
                .entry((&binding.program.id, binding.program.revision))
                .or_insert_with(|| {
                    programs
                        .iter()
                        .find(|p| p.key == binding.program)
                        .ok_or_else(|| format!("unresolved program {:?}", binding.program))
                        .and_then(|p| repeat(&p.data, pitch))
                })
                .clone();
            let (feeds, unsupported) = match result {
                Ok(f) => (f, None),
                Err(e) if compiled.rows.is_empty() => return Err(format!("invalid base: {e}")),
                Err(e) => (Vec::new(), Some(e)),
            };
            compiled.rows.push(Row {
                binding: binding.clone(),
                mode,
                unsupported,
                kept: Amount::empty(&feeds),
                cut: Amount::empty(&feeds),
            });
            repeats.push(feeds);
        }
        let needs_craft = panel
            .rules
            .iter()
            .any(|r| matches!(r.mask, Mask::Reinforcement));
        let mut weights = vec![0.; compiled.rows.len()];
        for y in 0..counts[1] {
            let keep = panel.keep_courses.contains(&y);
            for x in 0..counts[0] {
                let sample = if needs_craft {
                    craft(&panel.domain, [x, y]).filter(CraftSample::valid)
                } else {
                    None
                };
                if needs_craft && sample.is_none() {
                    compiled.missing_craft_cells += 1
                }
                compiled.resolve([x, y], counts, sample, &mut weights);
                let phase = ((y % 4) * 4 + x % 4) as usize;
                for ((row, &weight), feeds) in compiled.rows.iter_mut().zip(&weights).zip(&repeats)
                {
                    if weight == 0. {
                        continue;
                    }
                    let amount = if keep { &mut row.kept } else { &mut row.cut };
                    amount.accumulate(weight, phase, feeds);
                }
            }
        }
        for (row, feeds) in compiled.rows.iter_mut().zip(&repeats) {
            row.kept.finish(pitch[0] * pitch[1], feeds)?;
            row.cut.finish(pitch[0] * pitch[1], feeds)?;
            report.record(row)?;
        }
        report.panels.push(compiled);
    }
    Ok(report)
}
