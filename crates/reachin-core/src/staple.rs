//! Opt-in V1 synthetic 100 mm straight yarn coupon. See validation/staple-v1.
use crate::fabric::{Construction, Fabric, Role, Source};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

const BODY_SAMPLES: usize = 64;
const SPAN_MM: f64 = 100.0;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Nominal,
    Derived,
    Measured,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Uniform {
    pub min: f64,
    pub max: f64,
    pub source: Origin,
}

impl Uniform {
    fn check(self, low: f64, high: f64) -> bool {
        low <= self.min && self.min <= self.max && self.max <= high
    }

    fn draw(self, rng: &mut Stream) -> f64 {
        self.min + (self.max - self.min) * rng.next()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub version: u32,
    pub length_mm: Uniform,
    pub diameter_um: Uniform,
    pub twist_turns_m: Uniform,
    pub crimp_rad: Uniform,
    pub hair_mm: Uniform,
    pub hairs_per_mm: Uniform,
}

#[derive(Debug, PartialEq)]
pub struct Path {
    pub points_mm: Vec<[f64; 3]>,
    pub diameter_um: f64,
    /// Representative mass including the quadrature weight for body samples.
    pub mass_ug: f64,
}

#[derive(Debug, PartialEq)]
pub struct Coupon {
    pub source: Origin,
    pub body: Vec<Path>,
    pub hairs: Vec<Path>,
    pub ground_ug: f64,
    pub plating_ug: f64,
}

// SplitMix64. No screen coordinates, UV, tessellation or traversal state.
struct Stream(u64);
impl Stream {
    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn next(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn area_mm2(diameter_um: f64) -> f64 {
    PI * (diameter_um / 2000.).powi(2)
}

/// Supply a canonical material-space coupon ID shared by all seam/LOD copies.
/// Feed order is plain spun ground, optionally followed by plain filament plating.
pub fn generate(
    fabric: &Fabric,
    profile: &Profile,
    seed: u64,
    material_id: u64,
) -> Result<Coupon, &'static str> {
    let p = profile;
    if p.version != 1
        || !p.length_mm.check(1., 90.)
        || !p.diameter_um.check(1., 100.)
        || !p.twist_turns_m.check(-2000., 2000.)
        || !p.crimp_rad.check(0., 0.7)
        || !p.hair_mm.check(0., 10.)
        || !p.hairs_per_mm.check(0., 10.)
        || (p.hairs_per_mm.max > 0. && (p.hair_mm.min < 0.01 || p.hair_mm.max >= p.length_mm.min))
    {
        return Err("invalid or unsupported V1 staple distribution");
    }
    let feeds = fabric.uses();
    if feeds.len() > 2 || feeds[0].role != Role::Ground {
        return Err("expected ground and optional plating");
    }
    for feed in feeds {
        let [s] = feed.yarn.strands.as_slice() else {
            return Err("requires plain yarn");
        };
        if !matches!(s.source, Source::Nominal | Source::Measured)
            || !(0.01..=1000.).contains(&s.count.tex())
        {
            return Err("requires sourced count within V1 bounds");
        }
    }
    let plating_ug = if let Some(feed) = feeds.get(1) {
        let s = &feed.yarn.strands[0];
        if feed.role != Role::Plating || !matches!(s.construction, Construction::Filament { .. }) {
            return Err("only filament plating supported");
        }
        s.count.tex() * SPAN_MM
    } else {
        0.
    };
    let s = &feeds[0].yarn.strands[0];
    let Construction::Spun {
        staple_length_mm: Some(mean),
    } = s.construction
    else {
        return Err("requires spun ground with length");
    };
    if (mean - (p.length_mm.min + p.length_mm.max) * 0.5).abs() > 1e-9 {
        return Err("length distribution disagrees with strand");
    }
    let [fiber] = s.fibers.as_slice() else {
        return Err("requires one ground material");
    };
    let density = fiber.density.as_ref().ok_or("missing ground density")?;
    let rho = density.kg_m3; // also micrograms per cubic millimetre
    if !matches!(density.source, Source::Nominal | Source::Measured)
        || !(1.0..=10000.).contains(&rho)
    {
        return Err("requires sourced ground density within V1 bounds");
    }

    let ground_ug = s.count.tex() * SPAN_MM;
    let radius = (s.count.tex() / (PI * rho)).sqrt();
    let mut key = Stream(seed);
    let mut rng = Stream(key.bits() ^ material_id);
    let mut body = Vec::with_capacity(BODY_SAMPLES);
    let mut raw_ug = 0.;
    for _ in 0..BODY_SAMPLES {
        let length = p.length_mm.draw(&mut rng);
        let diameter_um = p.diameter_um.draw(&mut rng);
        let turns = p.twist_turns_m.draw(&mut rng) / 1000.;
        let crimp = p.crimp_rad.draw(&mut rng);
        let phase = TAU * rng.next();
        let r = radius * rng.next().sqrt();
        let angle = (TAU * r * turns).atan();
        let steps = (length * 32.).ceil() as usize;
        let ds = length / steps as f64;
        let mut points_mm = Vec::with_capacity(steps + 1);
        let mut point = [
            rng.next() * (SPAN_MM - length),
            r * phase.cos(),
            r * phase.sin(),
        ];
        points_mm.push(point);
        for i in 0..steps {
            // Rotate the unit helix tangent toward the radial direction.
            let t = ds * (i as f64 + 0.5);
            let a = phase + TAU * turns * t * angle.cos();
            let offset = crimp * (PI * t).sin();
            let radial = ds * offset.sin();
            let tangent = ds * offset.cos() * angle.sin();
            point[0] += ds * offset.cos() * angle.cos();
            point[1] += radial * a.cos() - tangent * a.sin();
            point[2] += radial * a.sin() + tangent * a.cos();
            points_mm.push(point);
        }
        let mass_ug = rho * area_mm2(diameter_um) * length;
        raw_ug += mass_ug;
        body.push(Path {
            points_mm,
            diameter_um,
            mass_ug,
        });
    }
    let n = (p.hairs_per_mm.draw(&mut rng) * SPAN_MM).round() as usize;
    let mut hairs = Vec::with_capacity(n);
    let mut hair_ug = 0.;
    for _ in 0..n {
        let length = p.hair_mm.draw(&mut rng);
        let diameter_um = p.diameter_um.draw(&mut rng);
        let points = &body[(rng.next() * BODY_SAMPLES as f64) as usize].points_mm;
        let root = points[(rng.next() * points.len() as f64) as usize];
        let a = root[2].atan2(root[1]);
        let tip = [
            root[0],
            root[1] + length * a.cos(),
            root[2] + length * a.sin(),
        ];
        let mass_ug = rho * area_mm2(diameter_um) * length;
        hair_ug += mass_ug;
        hairs.push(Path {
            points_mm: vec![root, tip],
            diameter_um,
            mass_ug,
        });
    }
    if hair_ug >= ground_ug {
        return Err("hairs exhaust ground mass");
    }
    for path in &mut body {
        path.mass_ug *= (ground_ug - hair_ug) / raw_ug;
    }
    Ok(Coupon {
        source: Origin::Derived,
        body,
        hairs,
        ground_ug,
        plating_ug,
    })
}
