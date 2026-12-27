//! Optional fixed-stretch caliper law. Runtime quantities use SI units.
use crate::fabric::Source;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constituent {
    pub retained_kg: f64,
    pub density_kg_m3: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Knot {
    pub pressure_pa: f64,
    /// Closure divided by free thickness.
    pub load: f64,
    pub unload: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThicknessProfile {
    pub version: u32,
    pub source: Source,
    pub provenance: String,
    pub reference_area_m2: f64,
    pub constituents: Vec<Constituent>,
    pub caliper_mm: f64,
    pub reference_pressure_pa: f64,
    /// Course and wale stretch ranges and linear thinning coefficients.
    pub domain: [[f64; 2]; 2],
    pub thinning: [f64; 2],
    pub curve: Vec<Knot>,
}

impl ThicknessProfile {
    /// Replace the entire synthetic material budget using one relaxed domain.
    /// Each strand contributes retained (not supplied) mass exactly once.
    pub fn with_ledger(
        mut self,
        fabric: &crate::fabric::Fabric,
        input: &crate::mass_ledger::LedgerInput,
    ) -> Result<Self, String> {
        use crate::mass_ledger::{AreaBasis, evaluate};
        if input.area.map(|a| a.basis) != Some(AreaBasis::RelaxedMaterial) {
            return Err("expected relaxed material area".into());
        }
        let ledger = evaluate(fabric, input)?;
        self.reference_area_m2 = ledger.area_m2.ok_or("missing reference area")?;
        self.constituents.clear();
        for (feed, receipt) in fabric.uses().iter().zip(ledger.feeds) {
            for (strand, item) in feed.yarn.strands.iter().zip(receipt.strands) {
                let kg = item.mass.retained_g.ok_or("unknown retained mass")? * 0.001;
                if kg == 0. {
                    continue;
                }
                self.add_strand(strand, kg)?;
            }
        }
        Ok(self)
    }

    fn add_strand(&mut self, strand: &crate::fabric::Strand, kg: f64) -> Checked<()> {
        for fiber in &strand.fibers {
            let density = fiber
                .density
                .as_ref()
                .filter(|d| d.source != Source::Unknown)
                .ok_or("unknown fiber density")?;
            self.constituents.push(Constituent {
                retained_kg: kg * fiber.mass_fraction,
                density_kg_m3: density.kg_m3,
            });
        }
        Ok(())
    }

    /// Bind one weighted, retained material domain. Added layers own separate
    /// profiles. The program must be the same revision used to compile the panel.
    pub fn with_zone(
        mut self,
        panel: &crate::product_compiler::zones::CompiledPanel,
        index: usize,
        program: &crate::product::Asset<crate::product_compiler::zones::Program>,
    ) -> Checked<Self> {
        let row = panel.rows().get(index).ok_or("missing zone")?;
        if panel.missing_craft_cells != 0 || panel.rows().iter().any(|r| r.unsupported.is_some()) {
            return Err("incomplete panel material assignment");
        }
        let feeds = program.data.fabric.uses();
        if program.key != row.binding.program || feeds.len() != row.kept.feeds.len() {
            return Err("zone program mismatch");
        }
        self.reference_area_m2 = row.kept.area_mm2 * 1e-6;
        if !positive(self.reference_area_m2) {
            return Err("empty retained zone");
        }
        self.constituents.clear();
        for (feed, usage) in feeds.iter().zip(&row.kept.feeds) {
            let [strand] = feed.yarn.strands.as_slice() else {
                return Err("expected single-strand zone feed");
            };
            if feed.role != usage.role || strand.count.tex() != usage.tex {
                return Err("zone feed mismatch");
            }
            if usage.mass_g > 0. {
                self.add_strand(strand, usage.mass_g * 0.001)?;
            }
        }
        if self.constituents.is_empty() {
            return Err("no active retained yarn");
        }
        Ok(self)
    }

    /// Numerical controls only, in order silk, plain cotton, half and full terry.
    pub fn coupons(hysteretic: bool) -> [Self; 4] {
        [(0.15, 0.20), (0.6, 0.25), (1.2, 0.20), (2., 0.15)].map(|(mm, phi)| Self {
            version: 1,
            source: Source::Nominal,
            provenance: format!("synthetic-249-{mm}mm"),
            reference_area_m2: 0.01,
            constituents: vec![Constituent {
                retained_kg: 0.01 * mm * 0.001 * phi * 1200.,
                density_kg_m3: 1200.,
            }],
            caliper_mm: mm,
            reference_pressure_pa: 0.,
            domain: [[1., 2.]; 2],
            thinning: [0.1, 0.15],
            curve: vec![
                Knot {
                    pressure_pa: 0.,
                    load: 0.,
                    unload: 0.,
                },
                Knot {
                    pressure_pa: 1000.,
                    load: 0.2,
                    unload: if hysteretic { 0.3 } else { 0.2 },
                },
                Knot {
                    pressure_pa: 10000.,
                    load: 0.5,
                    unload: 0.5,
                },
            ],
        })
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    PressurePa(f64),
    ClosureM(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Receipt {
    pub area_m2: f64,
    pub mass_kg: f64,
    pub solid_volume_m3: f64,
    pub solid_thickness_m: f64,
    pub pressure_pa: f64,
    pub thickness_m: f64,
    pub closure_m: f64,
    pub filling: f64,
    /// Peak on the active loading branch. A complete recovery starts a new branch.
    pub peak_pa: f64,
    pub maximum_closure_m: f64,
    pub peak_closure_m: f64,
    pub residual_m: f64,
    pub rebound_m: f64,
    pub work_j_m2: f64,
    pub unloading: bool,
    pub knots: usize,
}

#[derive(Clone, Debug)]
pub struct Session {
    profile: ThicknessProfile,
    free_m: f64,
    accepted: Receipt,
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}
type Checked<T> = Result<T, &'static str>;

// Exact trapezoids along a piecewise linear branch, including crossed knots.
fn evaluate(points: &[(f64, f64)], control: Control) -> Checked<(f64, f64, f64)> {
    let mut work = 0.;
    for w in points.windows(2) {
        let ((p0, d0), (p1, d1)) = (w[0], w[1]);
        if p1 <= p0 || d1 <= d0 {
            return Err("unstable branch");
        }
        let (p, d) = match control {
            Control::PressurePa(p) if (p0..=p1).contains(&p) => (
                p,
                if p == p1 {
                    d1
                } else {
                    d0 + (p - p0) / (p1 - p0) * (d1 - d0)
                },
            ),
            Control::ClosureM(d) if (d0..=d1).contains(&d) => (
                if d == d1 {
                    p1
                } else {
                    p0 + (d - d0) / (d1 - d0) * (p1 - p0)
                },
                d,
            ),
            _ => {
                work += (p0 + p1) * 0.5 * (d1 - d0);
                continue;
            }
        };
        return Ok((p, d, work + (p0 + p) * 0.5 * (d - d0)));
    }
    Err("control outside branch")
}

impl Session {
    /// Use an evaluated local material metric, including shear in J.
    /// The caller supplies the relaxed mass and area of the same patch.
    pub fn for_segment(
        profile: ThicknessProfile,
        segment: &crate::regional_strain::SegmentReport,
    ) -> Checked<Self> {
        let stretch = [
            segment.hoop_stretch.ok_or("unknown hoop stretch")?,
            segment.axial_stretch.ok_or("unknown axial stretch")?,
        ];
        let j = segment.area_ratio.ok_or("unknown surface area ratio")?;
        let shear = segment.shear_cos.ok_or("unknown shear")?;
        let expected = stretch[0] * stretch[1] * (1. - shear * shear).sqrt();
        if !positive(expected) || !positive(j) || (expected - j).abs() > 1e-9 * j {
            return Err("inconsistent surface metric");
        }
        Self::at_area(profile, stretch, j)
    }

    pub fn new(profile: ThicknessProfile, stretch: [f64; 2]) -> Checked<Self> {
        Self::at_area(profile, stretch, stretch[0] * stretch[1])
    }
    fn at_area(profile: ThicknessProfile, stretch: [f64; 2], j: f64) -> Checked<Self> {
        let p = &profile;
        if p.version != 1
            || p.provenance.trim().is_empty()
            || !positive(p.reference_area_m2)
            || !positive(p.caliper_mm)
            || p.curve.len() < 2
        {
            return Err("invalid thickness profile");
        }
        let first = &p.curve[0];
        let last = p.curve.last().unwrap();
        if first.pressure_pa != 0.
            || first.load != 0.
            || last.load != last.unload
            || p.curve.iter().any(|k| {
                !k.pressure_pa.is_finite()
                    || !(0.0..1.).contains(&k.load)
                    || !(k.load..1.).contains(&k.unload)
            })
            || p.curve.windows(2).any(|w| {
                w[0].pressure_pa >= w[1].pressure_pa
                    || w[0].load >= w[1].load
                    || w[0].unload >= w[1].unload
            })
        {
            return Err("unstable or negative dissipation curve");
        }
        let mut factor = 1.;
        for (i, x) in stretch.into_iter().enumerate() {
            let [lo, hi] = p.domain[i];
            if !positive(lo)
                || !positive(hi)
                || !(lo..=hi).contains(&x)
                || !(lo..=hi).contains(&1.)
                || p.thinning[i] < 0.
            {
                return Err("invalid stretch domain");
            }
            factor -= p.thinning[i] * (x - 1.);
        }
        let loading: Vec<_> = p.curve.iter().map(|k| (k.pressure_pa, k.load)).collect();
        let (_, reference, _) = evaluate(&loading, Control::PressurePa(p.reference_pressure_pa))?;
        let free_m = p.caliper_mm * 0.001 / (1. - reference) * factor;
        let area = p.reference_area_m2 * j;
        let mut mass = 0.;
        let mut volume = 0.;
        for c in &p.constituents {
            if !positive(c.retained_kg)
                || !positive(c.density_kg_m3)
                || !positive(c.retained_kg / c.density_kg_m3)
            {
                return Err("missing solid data");
            }
            mass += c.retained_kg;
            volume += c.retained_kg / c.density_kg_m3;
        }
        let solid = volume / area;
        if ![mass, volume, area, solid, free_m]
            .into_iter()
            .all(positive)
            || free_m - free_m * last.load < solid
            || p.curve.windows(2).any(|w| {
                [w[1].load - w[0].load, w[1].unload - w[0].unload]
                    .into_iter()
                    .any(|d| !positive((w[1].pressure_pa - w[0].pressure_pa) / (d * free_m)))
            })
        {
            return Err("infeasible solid volume or slope");
        }
        let accepted = Receipt {
            area_m2: area,
            mass_kg: mass,
            solid_volume_m3: volume,
            solid_thickness_m: solid,
            thickness_m: free_m,
            filling: solid / free_m,
            knots: p.curve.len(),
            ..Default::default()
        };
        Ok(Self {
            profile,
            free_m,
            accepted,
        })
    }
    pub fn accepted(&self) -> Receipt {
        self.accepted
    }
    pub fn profile(&self) -> &ThicknessProfile {
        &self.profile
    }

    /// Hold accepted pressure and branch across a change of orthogonal stretch.
    pub fn restretch(&mut self, stretch: [f64; 2]) -> Checked<Receipt> {
        self.handoff(Self::new(self.profile.clone(), stretch)?)
    }

    /// As for restretch, using the new surface metric of the same material patch.
    pub fn restretch_segment(
        &mut self,
        segment: &crate::regional_strain::SegmentReport,
    ) -> Checked<Receipt> {
        self.handoff(Self::for_segment(self.profile.clone(), segment)?)
    }

    fn handoff(&mut self, mut next: Self) -> Checked<Receipt> {
        let old = self.accepted;
        // Reconstruct the normalized branch, including permanent set. A fully
        // rebounded zero-residual state restarts on the primary loading branch
        // at 0 Pa. The virtual replay contributes no work to the step ledger.
        if old.unloading {
            next.apply(Control::PressurePa(old.peak_pa))?;
        }
        next.apply(Control::PressurePa(old.pressure_pa))?;
        let r = &mut next.accepted;
        r.work_j_m2 = old.work_j_m2 * (old.area_m2 / r.area_m2);
        if !r.work_j_m2.is_finite() {
            return Err("compression work overflow");
        }
        // Only the current closure was actually reached at the new metric.
        r.maximum_closure_m = old.maximum_closure_m.max(r.closure_m);
        *self = next;
        Ok(self.accepted)
    }

    // Anchor unloading at the actual peak. Clip each knot's excess
    // closure in proportion to the remaining travel to that peak.
    fn release(&self, peak_pa: f64, peak_m: f64) -> Vec<(f64, f64)> {
        let max = self.profile.curve.last().unwrap().load * self.free_m;
        let mut points: Vec<_> = self
            .profile
            .curve
            .iter()
            .take_while(|k| k.pressure_pa < peak_pa)
            .map(|k| {
                let d = k.load * self.free_m;
                (
                    k.pressure_pa,
                    d + (k.unload - k.load) * self.free_m * ((peak_m - d) / (max - d)),
                )
            })
            .collect();
        points.push((peak_pa, peak_m));
        points
    }

    pub fn apply(&mut self, control: Control) -> Checked<Receipt> {
        let old = self.accepted;
        let load: Vec<_> = self
            .profile
            .curve
            .iter()
            .map(|k| (k.pressure_pa, k.load * self.free_m))
            .collect();
        let below = match control {
            Control::PressurePa(x) => x < old.peak_pa,
            Control::ClosureM(x) => x < old.peak_closure_m,
        };
        let mut work = old.work_j_m2;
        let mut start = old.pressure_pa;
        let mut peak = (old.peak_pa, old.peak_closure_m);
        let mut returning = old.unloading
            || match control {
                Control::PressurePa(x) => x < start,
                Control::ClosureM(x) => x < old.closure_m,
            };
        if returning && !below && peak.0 > 0. {
            let path = self.release(peak.0, peak.1);
            work += evaluate(&path, Control::PressurePa(peak.0))?.2
                - evaluate(&path, Control::PressurePa(start))?.2;
            start = peak.0;
            returning = false;
        }
        let branch = if returning {
            self.release(peak.0, peak.1)
        } else {
            load
        };
        let (p, d, w) = evaluate(&branch, control)?;
        work += w - evaluate(&branch, Control::PressurePa(start))?.2;
        let t = self.free_m - d;
        if !positive(t)
            || t < old.solid_thickness_m
            || !work.is_finite()
            || !p.is_finite()
            || (p > 0. && d <= 0.)
        {
            return Err("invalid compression step");
        }
        if !returning {
            peak = (p, d)
        }
        let residual = self.release(peak.0, peak.1)[0].1;
        self.accepted = Receipt {
            pressure_pa: p,
            closure_m: d,
            thickness_m: t,
            filling: old.solid_thickness_m / t,
            peak_pa: peak.0,
            maximum_closure_m: old.maximum_closure_m.max(d),
            peak_closure_m: peak.1,
            rebound_m: peak.1 - d,
            residual_m: residual,
            work_j_m2: work,
            unloading: returning && d > 0.,
            ..old
        };
        Ok(self.accepted)
    }
}
