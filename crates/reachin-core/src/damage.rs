//! Editable, chart-bound damage for CPU swatches. No fracture or load solver.
use crate::{
    knit_structure::{Chart, Operation},
    product::AssetRef,
    sizing::RestRegion,
    stitch_chart::{ChartIdentity, CourseEnd, IndexFraction, ReferenceCorner, StitchChart},
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const MAX_MARKS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Snag,
    Run,
    DroppedLoop,
    Hole,
    Thinning,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub kind: Kind,
    /// Centre in relaxed needle/course space.
    pub center: [f64; 2],
    /// From +course towards +needle, in stitch units.
    pub angle_deg: f64,
    pub length: f64,
    pub width: f64,
    pub severity: f64,
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageLayer {
    pub version: u32,
    pub chart: ChartIdentity,
    pub rest_pattern: AssetRef,
    pub rest: RestRegion,
    pub course_end: CourseEnd,
    pub marks: Vec<Mark>,
}

impl DamageLayer {
    pub fn new(chart: &StitchChart) -> Self {
        let origin = chart
            .from_indices(
                0,
                0.,
                IndexFraction {
                    index: 0,
                    fraction: 0.,
                },
            )
            .expect("valid chart origin");
        Self {
            version: 1,
            chart: chart.identity().clone(),
            rest_pattern: origin.address.rest_pattern,
            rest: chart.rest(),
            course_end: chart.course_end(),
            marks: vec![],
        }
    }

    pub fn compile<'a>(&self, chart: &'a StitchChart) -> Result<Field<'a>, String> {
        let expected = Self::new(chart);
        if self.version != 1
            || self.chart != expected.chart
            || self.rest_pattern != expected.rest_pattern
            || self.rest != expected.rest
            || self.course_end != expected.course_end
        {
            return Err("damage chart, course endpoint or rest revision mismatch".into());
        }
        if self.marks.len() > MAX_MARKS {
            return Err("damage mark budget exceeded".into());
        }
        let n = f64::from(self.rest.needles.get());
        let h = f64::from(self.rest.courses.get());
        let mut shapes = Vec::new();
        for &mark in &self.marks {
            let [x, y] = mark.center;
            if !(0.0..n).contains(&x)
                || !(0.0..h).contains(&y)
                || !(-360.0..=360.0).contains(&mark.angle_deg)
                || !(0.125..=n).contains(&mark.width)
                || !(0.125..=n.max(h)).contains(&mark.length)
                || !(0.0..=1.0).contains(&mark.severity)
            {
                return Err("invalid damage mark".into());
            }
            let (sin, cos) = mark.angle_deg.to_radians().sin_cos();
            // Keep the full gathered rim inside a unique periodic lift.
            if 1.5 * (sin.abs() * mark.length + cos.abs() * mark.width) > n {
                return Err("damage mark spans ambiguous U windings".into());
            }
            if mark.severity > 0. {
                let phase = f64::from(mark.seed.wrapping_mul(0x9e3779b9)) / 4294967296.
                    * std::f64::consts::TAU;
                shapes.push(Shape {
                    mark,
                    sin,
                    cos,
                    phase,
                });
            }
        }
        Ok(Field {
            chart,
            shapes,
            n,
            h,
        })
    }

    /// Release held loops backwards from a formed stitch, breadth first.
    /// Each visited consumer releases all its incoming links, including tucks.
    /// Returns (held, consumer) needle indices. Input graph remains reusable.
    pub fn release(
        &mut self,
        chart: &StitchChart,
        knit: &Chart,
        start: usize,
        depth: usize,
        severity: f64,
        seed: u32,
    ) -> Result<Vec<(usize, usize)>, String> {
        self.compile(chart)?;
        if knit.wales != self.rest.needles.get() as usize
            || knit.needles.len() != knit.wales.saturating_mul(self.rest.courses.get() as usize)
            || !(1..=MAX_MARKS).contains(&depth)
            || !(0.0..=1.0).contains(&severity)
            || severity == 0.
            || !matches!(
                knit.needles.get(start).map(|s| s.op),
                Some(Operation::Knit | Operation::Purl)
            )
        {
            return Err("invalid release source, dimensions or depth".into());
        }
        let graph = knit.validate()?;
        let mut held = vec![vec![]; knit.needles.len()];
        for (a, b) in graph.links {
            held[b].push(a);
        }
        let mut seen = vec![false; held.len()];
        let mut queue = VecDeque::from([(start, 0)]);
        let mut links = vec![];
        let mut candidate = self.clone();
        while let Some((i, d)) = queue.pop_front() {
            if seen[i] || d >= depth {
                continue;
            }
            seen[i] = true;
            if candidate.marks.len() >= MAX_MARKS {
                return Err("release exceeds mark budget".into());
            }
            candidate.marks.push(Mark {
                kind: Kind::DroppedLoop,
                center: [(i % knit.wales) as f64 + 0.5, (i / knit.wales) as f64 + 0.5],
                angle_deg: 0.,
                width: 1.,
                length: 1.,
                severity,
                seed: seed.wrapping_add(i as u32),
            });
            for &a in &held[i] {
                links.push((a, i));
                queue.push_back((a, d + 1));
            }
        }
        candidate.compile(chart)?;
        *self = candidate;
        Ok(links)
    }
}

struct Shape {
    mark: Mark,
    sin: f64,
    cos: f64,
    phase: f64,
}
pub struct Field<'a> {
    chart: &'a StitchChart,
    shapes: Vec<Shape>,
    n: f64,
    h: f64,
}

/// Independent visual proxies, all in [0,1]. No inferred fatigue or fading.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub opening: f32,
    pub material_loss: f32,
    pub gather: f32,
    pub raised: f32,
    pub rung: f32,
}

impl Field<'_> {
    pub fn at(&self, point: &ReferenceCorner) -> Result<Sample, String> {
        self.chart
            .project(point)
            .map_err(|e| format!("invalid damage address: {e:?}"))?;
        let a = &point.address;
        Ok(self.evaluate(
            f64::from(a.needle.index) + a.needle.fraction,
            f64::from(a.course.index) + a.course.fraction,
        ))
    }

    pub fn course_end(&self) -> CourseEnd {
        self.chart.course_end()
    }

    /// Explicit rectangular swatch only. U wraps; V follows the chart's course endpoint.
    pub fn swatch(&self, u: f64, v: f64) -> Sample {
        let in_course =
            (0.0..1.0).contains(&v) || (v == 1.0 && self.course_end() == CourseEnd::Closed);
        if !u.is_finite() || !in_course {
            return Sample::default();
        }
        self.evaluate(u.rem_euclid(1.) * self.n, v * self.h)
    }

    fn evaluate(&self, x: f64, y: f64) -> Sample {
        let mut out = Sample::default();
        for s in &self.shapes {
            let m = s.mark;
            let dx = (x - m.center[0] + self.n * 0.5).rem_euclid(self.n) - self.n * 0.5;
            let dy = y - m.center[1];
            let along = dx * s.sin + dy * s.cos;
            let t = 2. * along / m.length;
            if t.abs() >= 1.4 {
                continue;
            }
            let across = 2. * (dx * s.cos - dy * s.sin) / m.width;
            let r = ((across + 0.08 * (along * 2. + s.phase).sin()).powi(2) + t * t).sqrt();
            if r >= 1.4 {
                continue;
            }
            let strength = m.severity as f32;
            let core = ((1. - r) * 3.).clamp(0., 1.) as f32 * strength;
            let rim = (1. - (r - 1.).abs() * 2.5).max(0.) as f32 * strength;
            match m.kind {
                Kind::Snag => out.raised = out.raised.max(core),
                Kind::Thinning => out.material_loss = out.material_loss.max(core * 0.8),
                Kind::Hole => {
                    out.opening = out.opening.max(core);
                    out.material_loss = out.material_loss.max(core);
                    out.gather = out.gather.max(rim);
                }
                Kind::Run | Kind::DroppedLoop => {
                    let distance = match m.kind {
                        // One bowed remnant in a released loop, repeated bars in a run.
                        Kind::DroppedLoop => (t + 0.48 - 0.65 * across * across).abs() * 4.,
                        _ => ((along + 0.5).rem_euclid(1.) - 0.5).abs() * 6.,
                    };
                    let rung = (1. - distance).max(0.) as f32;
                    out.rung = out.rung.max(core * rung);
                    out.opening = out.opening.max(core * (1. - 0.85 * rung));
                    out.gather = out.gather.max(rim);
                }
            }
        }
        out
    }
}
