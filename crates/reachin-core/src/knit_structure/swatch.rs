use super::local::{Action, Cell, Surface};
use super::{Bed, Boundary, Chart, Graph, Operation};
use crate::{
    fabric::{Fabric, Role, Source},
    industrial::Covering,
    mass_ledger::*,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Front,
    Back,
}
#[derive(Debug, Clone, Copy)]
pub enum Extra {
    None,
    Plate(Face),
    Pile {
        face: Face,
        height_mm: f64,
        half: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub course: usize,
    pub role: Role,
    pub points_mm: Vec<[f64; 3]>,
    pub length_mm: f64,
}

/// Additive yarn length by feed, alongside projected area coverage.
#[derive(Debug)]
pub struct Level {
    pub side: usize,
    pub lengths_mm: Vec<[f64; 3]>,
    pub coverage: Vec<f64>,
}
#[derive(Debug)]
pub struct Swatch {
    pub graph: Graph,
    pub routes: Vec<Route>,
    pub size_mm: [f64; 3],
    pub ledger: LedgerReceipt,
    pub mips: Vec<Level>,
}

const ROLES: [Role; 3] = [Role::Ground, Role::Plating, Role::Pile];
const STEPS: usize = 64;
pub(super) const SIDE: usize = 128;

impl Route {
    /// Arc length of each sampled needle span, including its final segment.
    pub fn needle_lengths_mm(&self) -> impl Iterator<Item = f64> + '_ {
        self.points_mm
            .windows(STEPS + 1)
            .step_by(STEPS)
            .map(|span| span.windows(2).map(distance).sum())
    }
}

// One yarn excursion, in unwrapped course coordinates. Stack 0 is the
// original loop; tucks are ordered oldest first by Chart::validate.
#[derive(Clone, Copy)]
struct Span {
    bed: Bed,
    op: Operation,
    courses: usize,
    stack: usize,
}

impl Chart {
    fn spans(&self, graph: &Graph) -> Vec<Span> {
        let h = self.needles.len() / self.wales;
        let mut spans: Vec<_> = self
            .needles
            .iter()
            .enumerate()
            .map(|(i, n)| Span {
                bed: n.bed,
                op: n.op,
                // Finite live loops stay on the needle to the open end, even
                // through trailing misses. Misses themselves carry no loop.
                courses: if n.op == Operation::Miss {
                    0
                } else {
                    h - i / self.wales
                },
                stack: 0,
            })
            .collect();
        let mut incoming = vec![0; self.needles.len()];
        for &(held, consuming) in &graph.links {
            let from = held / self.wales;
            let to = consuming / self.wales;
            // A self-link reaches the next repeat, never a zero-length span.
            spans[held].courses = if to > from { to - from } else { h - from + to };
            spans[held].stack = incoming[consuming];
            incoming[consuming] += 1;
        }
        spans
    }

    /// Pitch is [wale spacing, course spacing]. One optional extra feed per course.
    /// Held loops reach their consuming stitch in the unwrapped repeat.
    pub fn swatch(
        &self,
        fabric: &Fabric,
        pitch: [f64; 2],
        diameter_mm: f64,
        extra: &[Extra],
    ) -> Result<Swatch, String> {
        self.build(fabric, pitch, diameter_mm, extra, None, None)
    }

    pub(super) fn build(
        &self,
        fabric: &Fabric,
        pitch: [f64; 2],
        diameter_mm: f64,
        extra: &[Extra],
        cells: Option<&[Cell]>,
        surface: Option<&mut [Option<Surface>]>,
    ) -> Result<Swatch, String> {
        let graph = self.validate()?;
        let h = self.needles.len() / self.wales;
        let spans = self.spans(&graph);
        if extra.len() != h
            || pitch
                .into_iter()
                .chain([diameter_mm])
                .any(|x| !(0.001..=100.).contains(&x))
        {
            return Err("check course count, pitch and diameter (mm)".into());
        }
        if pitch.iter().any(|&p| diameter_mm > p) {
            return Err("diameter exceeds sample pitch".into());
        }
        let width = pitch[0] * self.wales as f64;
        let height = pitch[1] * h as f64;
        let mut routes = vec![];
        let mut lengths = [0.; 3];
        let mut zmin = f64::INFINITY;
        let mut zmax = f64::NEG_INFINITY;
        for (course, &mode) in extra.iter().enumerate() {
            let mut feeds = vec![(0, 0., 0.)];
            match mode {
                Extra::None => (),
                Extra::Plate(face) => feeds.push((1, sign(face), 0.)),
                Extra::Pile {
                    face,
                    height_mm,
                    half,
                } => {
                    if !(0.0..=100.).contains(&height_mm) {
                        return Err("invalid pile height".into());
                    }
                    if height_mm > 0. {
                        if half
                            && self.boundary == Boundary::Periodic
                            && (!self.wales.is_multiple_of(2) || !h.is_multiple_of(2))
                        {
                            return Err("incomplete half pile repeat".into());
                        }
                        feeds.push((2, sign(face), height_mm));
                    }
                }
            }
            for (channel, side, pile) in feeds {
                // A carrier that forms no loops on this course is not supplied.
                let row = cells.map(|c| &c[course * self.wales..(course + 1) * self.wales]);
                if row.is_some_and(|r| r[0].actions[channel] == Action::Absent) {
                    continue;
                }
                let floats = |x: usize| row.is_some_and(|r| r[x].actions[channel] == Action::Float);
                let mut points_mm = Vec::with_capacity(self.wales * STEPS + 1);
                for x in 0..self.wales {
                    let i = course * self.wales + x;
                    let needle = spans[i];
                    let switch = graph.next[i].is_some_and(|j| self.needles[j].bed != needle.bed);
                    let raised =
                        !matches!(mode, Extra::Pile { half: true, .. }) || (x + course) % 2 == 0;
                    if pile > 0. && needle.op == Operation::Miss && raised {
                        return Err("pile on missed needle".into());
                    }
                    let lift = if raised { pile } else { 0. };
                    let carried = floats(x);
                    let wrap = self.boundary == Boundary::Periodic;
                    let previous =
                        carried && (x > 0 || wrap) && floats((x + self.wales - 1) % self.wales);
                    let next =
                        carried && (x + 1 < self.wales || wrap) && floats((x + 1) % self.wales);
                    for step in 0..STEPS {
                        let t = step as f64 / STEPS as f64;
                        // A missed carrier travels behind the knitted carrier.
                        // Both ends retain the same position and tangent as a
                        // knitted span of this yarn, including across U=0.
                        let local = if carried {
                            let env = (std::f64::consts::PI * t).sin().powi(2);
                            // Stay on the back across consecutive misses,
                            // including a float spanning the periodic seam.
                            let z = if (t < 0.5 && previous) || (t >= 0.5 && next) {
                                -diameter_mm
                            } else {
                                diameter_mm * (side - (side + 1.) * env)
                            };
                            [pitch[0] * t, 0., z]
                        } else {
                            loop_point(needle, t, pitch, diameter_mm, side, lift, switch)
                        };
                        points_mm.push([
                            x as f64 * pitch[0] + local[0],
                            course as f64 * pitch[1] + local[1],
                            local[2],
                        ]);
                        zmin = zmin.min(local[2]);
                        zmax = zmax.max(local[2]);
                    }
                }
                let end_z = if self.boundary == Boundary::Periodic {
                    points_mm[0][2]
                } else {
                    side * diameter_mm
                };
                points_mm.push([width, course as f64 * pitch[1], end_z]);
                let length_mm = points_mm.windows(2).map(distance).sum();
                lengths[channel] += length_mm;
                routes.push(Route {
                    course,
                    role: ROLES[channel],
                    points_mm,
                    length_mm,
                });
            }
        }
        let ledger = account(fabric, width * height, lengths)?;
        let mips = atlas(
            &routes,
            [width, height],
            diameter_mm,
            self.boundary,
            surface,
        );
        Ok(Swatch {
            graph,
            routes,
            size_mm: [width, height, zmax - zmin + diameter_mm],
            ledger,
            mips,
        })
    }
}

fn sign(face: Face) -> f64 {
    if face == Face::Front { 1. } else { -1. }
}

// Analytic needle span. The envelope and its derivative vanish at both
// ends, leaving a common course tangent for every operation and bed.
fn loop_point(
    needle: Span,
    t: f64,
    [dx, dy]: [f64; 2],
    d: f64,
    side: f64,
    lift: f64,
    switch: bool,
) -> [f64; 3] {
    use std::f64::consts::PI;
    let env = (PI * t).sin().powi(2);
    let wave = (2. * PI * t).sin();
    let bed = if needle.bed == Bed::Front { 1. } else { -1. };
    let (bend, rise, depth) = match needle.op {
        Operation::Miss => (0., 0., -d),
        Operation::Knit | Operation::Purl => (0.32, 1.25, bed * d * (1. + 1.5 * wave)),
        // A tuck is an open bight, without the neck of a knocked-over loop.
        // Reserve a second diameter for an optional companion yarn.
        Operation::Tuck => (0.12, 1.25, bed * d * (1. + 2. * needle.stack as f64)),
        _ => unreachable!("validated swatch geometry"),
    };
    // Lengthen both legs without stretching the head or moving the
    // sinker endpoints. Smoothstep has zero slope at both joins.
    let u = ((t.min(1. - t) - 0.0625) / 0.1875).clamp(0., 1.);
    let extension = needle.courses.saturating_sub(1) as f64 * u * u * (3. - 2. * u);
    let bump = if t >= 0.75 {
        (4. * PI * (t - 0.75)).sin().powi(2)
    } else {
        0.
    };
    // Extra sinker excursion to the opposite bed. The pile leans
    // along the wale, bounded to a quarter course even for tall loops.
    let sinker = if switch { bed * d * bump } else { 0. };
    [
        dx * (t + bend * wave * env),
        dy * rise * env + dy * extension - lift.min(dy * 0.25) * bump,
        depth * env + sinker + side * (d + lift * bump),
    ]
}

fn distance(pair: &[[f64; 3]]) -> f64 {
    (0..3)
        .map(|i| (pair[1][i] - pair[0][i]).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn account(fabric: &Fabric, area: f64, mut lengths: [f64; 3]) -> Result<LedgerReceipt, String> {
    let mut feeds = vec![];
    for feed in fabric.uses() {
        let role = feed.role;
        let covering = feed.yarn.covering;
        let index = ROLES
            .iter()
            .position(|&r| r == role)
            .ok_or("unsupported swatch feed")?;
        if covering != Covering::Plain || feeds.iter().any(|f: &FeedInput| f.role == role) {
            return Err("expected one plain yarn per role".into());
        }
        let value = std::mem::take(&mut lengths[index]);
        let source = Source::Nominal;
        let input = if value == 0. {
            StrandInput::Unused { source }
        } else {
            StrandInput::Active {
                boundary: MassBoundary::Retained,
                count: CountBasis::AuthoredFinished,
                length: LengthBasis::Plain {
                    effective: Some(Length {
                        value,
                        unit: LengthUnit::Mm,
                        source,
                    }),
                },
                losses: Losses::default(),
            }
        };
        feeds.push(FeedInput {
            role,
            covering,
            strands: vec![input],
        });
    }
    if lengths.iter().any(|&l| l > 0.) {
        return Err("missing yarn for active route".into());
    }
    evaluate(
        fabric,
        &LedgerInput {
            version: LEDGER_VERSION,
            feeds,
            area: Some(Area {
                value: area,
                unit: AreaUnit::Mm2,
                basis: AreaBasis::RelaxedMaterial,
                source: Source::Nominal,
            }),
        },
    )
}

fn atlas(
    routes: &[Route],
    size: [f64; 2],
    diameter: f64,
    boundary: Boundary,
    mut surface: Option<&mut [Option<Surface>]>,
) -> Vec<Level> {
    let mut base = Level {
        side: SIDE,
        lengths_mm: vec![[0.; 3]; SIDE * SIDE],
        coverage: vec![0.; SIDE * SIDE],
    };
    let index = |v: f64, n: f64| {
        let u = v / n;
        let u = if boundary == Boundary::Periodic {
            u.rem_euclid(1.)
        } else {
            u.clamp(0., 1.)
        };
        ((u * SIDE as f64) as usize).min(SIDE - 1)
    };
    for route in routes {
        let channel = ROLES.iter().position(|&r| r == route.role).unwrap();
        for segment in route.points_mm.windows(2) {
            let [a, b] = [segment[0], segment[1]];
            let i = index((a[0] + b[0]) / 2., size[0]) + SIDE * index((a[1] + b[1]) / 2., size[1]);
            base.lengths_mm[i][channel] += distance(segment);
            // Union of projected capsules, sampled at texel centres.
            let r = diameter / 2.;
            let cell = size.map(|v| v / SIDE as f64);
            let range = |k: usize| {
                let lo = ((a[k].min(b[k]) - r) / cell[k]).floor() as i32;
                let hi = ((a[k].max(b[k]) + r) / cell[k]).floor() as i32;
                lo..=hi
            };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            for y in range(1) {
                for x in range(0) {
                    let u = (x as f64 + 0.5) * cell[0];
                    let v = (y as f64 + 0.5) * cell[1];
                    if boundary == Boundary::Finite
                        && (u < 0. || v < 0. || u >= size[0] || v >= size[1])
                    {
                        continue;
                    }
                    let (sx, sy) = (u - a[0], v - a[1]);
                    let t = ((sx * dx + sy * dy) / (dx * dx + dy * dy).max(f64::MIN_POSITIVE))
                        .clamp(0., 1.);
                    let d2 = (sx - t * dx).powi(2) + (sy - t * dy).powi(2);
                    if d2 <= r * r {
                        let pixel = index(u, size[0]) + SIDE * index(v, size[1]);
                        base.coverage[pixel] = 1.;
                        if let Some(hits) = surface.as_deref_mut() {
                            let z_mm = a[2] + t * (b[2] - a[2]) + (r * r - d2).sqrt();
                            if hits[pixel].is_none_or(|s| s.z_mm < z_mm) {
                                hits[pixel] = Some(Surface {
                                    role: route.role,
                                    z_mm,
                                    axis_rad: dy.atan2(dx),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    let mut levels = vec![base];
    while let Some(prev) = levels.last().filter(|l| l.side > 1) {
        let side = prev.side / 2;
        let mut next = Level {
            side,
            lengths_mm: vec![[0.; 3]; side * side],
            coverage: vec![0.; side * side],
        };
        for (i, lengths) in prev.lengths_mm.iter().enumerate() {
            let j = i / prev.side / 2 * side + i % prev.side / 2;
            for (total, value) in next.lengths_mm[j].iter_mut().zip(lengths) {
                *total += value
            }
            next.coverage[j] += prev.coverage[i] * 0.25;
        }
        levels.push(next);
    }
    levels
}

#[test]
fn needle_seams_have_common_position_and_tangent() {
    for (op, bed, courses, stack) in [
        (Operation::Knit, Bed::Front, 1, 0),
        (Operation::Purl, Bed::Back, 3, 0),
        (Operation::Miss, Bed::Front, 0, 0),
        (Operation::Tuck, Bed::Front, 2, 1),
        (Operation::Tuck, Bed::Back, 4, 2),
    ] {
        let span = Span {
            op,
            bed,
            courses,
            stack,
        };
        let point = |t| loop_point(span, t, [1., 1.], 0.2, -1., 3., true);
        for (t, dt) in [(0., 1e-8), (1., -1e-8)] {
            for k in 0..3 {
                assert!((point(t)[k] - [t, 0., -0.2][k]).abs() < 1e-10);
                assert!(((point(t + dt)[k] - point(t)[k]) / dt - [1., 0., 0.][k]).abs() < 1e-5);
            }
        }
        // Both internal joins on each leg and the start of the pile bump.
        for t in [0.0625, 0.25, 0.75, 0.9375] {
            let dt = 1e-5;
            for k in 0..3 {
                let slope = |h: f64| {
                    (-3. * point(t)[k] + 4. * point(t + h)[k] - point(t + 2. * h)[k]) / (2. * h)
                };
                assert!((slope(dt) - slope(-dt)).abs() < 1e-5);
            }
        }
    }
}
