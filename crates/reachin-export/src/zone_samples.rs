//! Opt-in equivalent process samples. No generated shell or seam geometry.
use glam::{Vec2, Vec3};
pub fn triangle_directions(p: [Vec3; 3], uv: [Vec2; 3]) -> Option<[[f32; 3]; 2]> {
    let a = uv[1] - uv[0];
    let b = uv[2] - uv[0];
    let det = a.perp_dot(b);
    if !det.is_finite() || det.abs() <= 1e-6 * a.length() * b.length() {
        return None;
    }
    let x = p[1] - p[0];
    let y = p[2] - p[0];
    let u = ((x * b.y - y * a.y) / det).try_normalize()?;
    let v = ((y * a.x - x * b.x) / det).try_normalize()?;
    (u.is_finite() && v.is_finite() && u.cross(v).length() > 1e-5)
        .then_some([u.to_array(), v.to_array()])
}

use reachin_core::{
    knit_structure::Extra,
    product::{Asset, AssetRef},
    product_compiler::zones::{
        self, Binding, Domain, Mask, Mode, Panel, Program, Report, Rule, Zone,
    },
    sizing::Region,
    stitch_chart::{MappedSample, TriangleReference, UParity},
};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Process {
    /// Return layer measured from the last retained course toward the foot.
    Fold { courses: u32 },
    /// Symmetric reduction then expansion. Each end turns in by step needles.
    ShortRows {
        start: [u32; 2],
        width: u32,
        turns: u32,
        step: u32,
    },
    /// Half-open pile yarn interval, with an explicit ground-only course at both ends.
    HalfTerry { start: [u32; 2], count: [u32; 2] },
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Representation {
    Disabled,
    Equivalent,
    Unsupported(String),
}

#[derive(Debug, Serialize)]
pub struct Sample {
    process: Option<Process>,
    representation: Representation,
    ledger: Report,
    /// [needle,course] direction of the return layer, partial course or yarn change.
    /// Order matches the non-base rows of the compiled ledger.
    directions: Vec<[i8; 2]>,
}

#[derive(Debug, Serialize)]
pub struct SurfaceHit {
    pub mapped: MappedSample,
    pub triangle_directions: [[f32; 3]; 2],
    pub valid: bool,
    pub weight_u16: u16,
    /// Row in the compiled panel. None for an invalid or masked sample.
    pub process_row: Option<usize>,
}

impl Sample {
    pub fn representation(&self) -> &Representation {
        &self.representation
    }
    pub fn ledger(&self) -> &Report {
        &self.ledger
    }
    pub fn directions(&self) -> &[[i8; 2]] {
        &self.directions
    }

    /// A #50 signed face frame plus a #192 identity-checked material lookup.
    /// Missing chart ownership and degenerate surfaces do not yield a valid hit.
    pub fn lookup(
        &self,
        triangle: &TriangleReference,
        positions: [[f64; 3]; 3],
        point: [f64; 3],
        covered: bool,
    ) -> Option<SurfaceHit> {
        let panel = &self.ledger.panels[0];
        let Domain::Leg(chart) = &panel.panel().domain else {
            return None;
        };
        let mapped = chart
            .lookup_surface(triangle, positions, point, UParity::Native)
            .ok()?;
        let mix = panel.at_address(&mapped.reference, None).ok()?;
        let uv = triangle.corners.each_ref().map(|c| {
            let uv = chart.project(c).ok()?.canonical_uv;
            Some(Vec2::new(
                (uv[0] + f64::from(c.u_winding - triangle.corners[0].u_winding)) as f32,
                uv[1] as f32,
            ))
        });
        let frame = triangle_directions(
            positions.map(|p| Vec3::from_array(p.map(|v| v as f32))),
            [uv[0]?, uv[1]?, uv[2]?],
        )?;
        let valid =
            covered && !mix.cut && !matches!(self.representation, Representation::Unsupported(_));
        let process_row = if valid {
            (1..mix.weights.len()).find(|&i| mix.weights[i] > 0.)
        } else {
            None
        };
        let weight_u16 = process_row.map_or(0, |i| (mix.weights[i] * 65535.).round() as u16);
        Some(SurfaceHit {
            mapped,
            triangle_directions: frame,
            valid,
            weight_u16,
            process_row,
        })
    }
}

/// Build an independent sample from a base-only panel. A missing host capability
/// or unavailable structure keeps the original material and records a reason.
pub fn compile_sample(
    product: &AssetRef,
    base: &Panel,
    programs: &[Asset<Program>],
    requested: Option<(Process, Binding)>,
    host_supports_equivalent: bool,
) -> Result<Sample, String> {
    let Domain::Leg(chart) = &base.domain else {
        return Err("leg chart required".into());
    };
    if !base.rules.is_empty() {
        return Err("expected an independent base-only panel".into());
    }
    let compile =
        |p: &Panel| zones::compile(product, std::slice::from_ref(p), programs, |_, _| None);
    let fallback = |representation, process| {
        Ok(Sample {
            process,
            representation,
            ledger: compile(base)?,
            directions: vec![],
        })
    };
    let Some((process, binding)) = requested else {
        return fallback(Representation::Disabled, None);
    };
    let unsupported = |reason: String| fallback(Representation::Unsupported(reason), Some(process));
    if !host_supports_equivalent {
        return unsupported("host lacks equivalent region support".into());
    }
    let mut panel = base.clone();
    let [n, h] = base.domain.dimensions().1;
    if base.keep_courses.start >= base.keep_courses.end || base.keep_courses.end > h {
        return Err("expected non-empty retained chart".into());
    }
    let mut directions = vec![];
    let mut span = |mode, start, count, axis| {
        panel.rules.push(Rule {
            binding: binding.clone(),
            mode,
            mask: Mask::Band {
                start,
                count,
                feather: [0.; 2],
            },
        });
        directions.push(axis);
    };
    let region = chart.identity().region;
    let keep = &base.keep_courses;
    match process {
        Process::Fold { courses } => {
            if region != Region::Cuff
                || binding.zone != Zone::Cuff
                || courses == 0
                || courses > keep.end - keep.start
            {
                return Err("invalid cuff or return length".into());
            }
            span(Mode::Add, [0, keep.end - courses], [n, courses], [0, -1]);
        }
        Process::ShortRows {
            start: [x, y],
            width,
            turns,
            step,
        } => {
            if region != Region::Foot
                || binding.zone != Zone::Heel
                || x >= n
                || width > n
                || step == 0
                || turns == 0
                || u64::from(n) * u64::from(h) > 64_000_000 / (2 * u64::from(turns) + 1)
                || !keep.contains(&y)
                || turns > (keep.end - y - 1) / 2
                || u64::from(step) * u64::from(turns) * 2 >= u64::from(width)
            {
                return Err("invalid short row turns".into());
            }
            for i in 0..=2 * turns {
                let inset = i.min(2 * turns - i) * step;
                let direction = if i % 2 == 0 { 1 } else { -1 };
                span(
                    Mode::Add,
                    [(x + inset) % n, y + i],
                    [width - 2 * inset, 1],
                    [direction, 0],
                );
            }
        }
        Process::HalfTerry {
            start: [x, y],
            count: [w, l],
        } => {
            if region != Region::Foot
                || binding.zone != Zone::Sole
                || x >= n
                || w == 0
                || w > n
                || l == 0
                || !keep.contains(&y)
                || y == keep.start
                || l >= keep.end - y
            {
                return Err("expected a bounded sole with two ground ends".into());
            }
            let find = |key: &AssetRef| programs.iter().find(|a| a.key == *key).map(|a| &a.data);
            let (Some(ground), Some(terry)) = (find(&base.base.program), find(&binding.program))
            else {
                return unsupported("missing sole program".into());
            };
            let yarn = |p: &Program| {
                p.fabric
                    .uses()
                    .iter()
                    .find(|u| u.role == reachin_core::fabric::Role::Ground)
                    .cloned()
            };
            if !matches!(ground.extra, Extra::None)
                || !matches!(terry.extra,Extra::Pile{half:true,height_mm,..} if height_mm>0.)
                || ground.pattern != terry.pattern
                || ground.diameter_mm != terry.diameter_mm
                || yarn(ground) != yarn(terry)
            {
                return unsupported("half pile must retain the base ground yarn and stitch".into());
            }
            span(Mode::Replace, [x, y], [w, l], [0, 1]);
        }
    }
    let ledger = compile(&panel)?;
    if let Some(reason) = ledger.panels[0]
        .rows()
        .iter()
        .find_map(|r| r.unsupported.clone())
    {
        return unsupported(reason);
    }
    Ok(Sample {
        process: Some(process),
        representation: Representation::Equivalent,
        ledger,
        directions,
    })
}
