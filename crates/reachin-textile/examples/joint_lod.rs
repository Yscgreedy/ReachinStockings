//! Fixed CPU experiment for #216. See docs/JOINT_LOD.md.
use reachin_textile::optics::ordered_wear::{
    Piece, Provenance, YarnFace,
    footprint::{Layer, PeriodicChart, PlanarFootprint, RayMaterial, UnknownReason, refine},
    sample_single, sample_two,
};
use std::{f64::consts::TAU, time::Instant};

const MM: f64 = 0.001;
const N: usize = 64;
const FRAMES: usize = 33;
const LIMIT: f64 = 0.02;
const CAP: usize = 32 * 1024 * 1024;
const WHITE: [f64; 3] = [1.; 3];
const DARK: [f64; 3] = [0.; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pattern {
    Net,
    Knit,
    Single,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Scene {
    pattern: Pattern,
    slope: f64,
    gap: f64,
} // gap in mm

#[derive(Clone, Copy)]
struct Pixel {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn face() -> YarnFace {
    YarnFace::new([0.08; 3], [0.12; 3], Some([0.12; 3])).unwrap()
}
fn piece(hole: bool) -> Piece {
    Piece::new(u8::from(hole) as f64, face(), face(), Provenance::Synthetic).unwrap()
}

// Exactly four binary common-ray states for these constant materials. Cache
// whole responses, never multiply the two footprint-averaged transparencies.
fn states(pattern: Pattern) -> [f64; 4] {
    std::array::from_fn(|k| {
        let (a, b) = (k & 2 != 0, k & 1 != 0);
        let response = if pattern == Pattern::Single {
            sample_single(piece(a), DARK, WHITE)
        } else {
            sample_two(piece(a), piece(b), u8::from(a && b) as f64, 2, DARK, WHITE)
        };
        response.unwrap().radiance.background_direct[0]
    })
}

fn hole(pattern: Pattern, u: f64, v: f64) -> bool {
    // A stepped jacquard opening, wider through the first quarter.
    u < 0.5 && v < 0.5 || pattern == Pattern::Knit && (0.5..0.75).contains(&u) && v < 0.25
}

fn fraction(x: f64) -> f64 {
    x - x.floor()
}

impl Scene {
    fn ray(self, x: f64, y: f64) -> usize {
        let a = hole(Pattern::Net, fraction(x), fraction(y));
        let x = x + self.slope * self.gap;
        let b = hole(
            self.pattern,
            fraction((15. * x + y) / 16. + 0.13),
            fraction((15. * y - x) / 16. + 0.07),
        );
        2 * a as usize + b as usize
    }

    // Independent footprint-local midpoint grid (no lookup into either SAT).
    fn reference(self, p: Pixel, side: usize, lut: [f64; 4]) -> f64 {
        let mut counts = [0usize; 4];
        // Project via angle and period independently of the SAT's rational matrix.
        let (sin, cos) = 1f64.atan2(15.).sin_cos();
        let period = 16. / 226f64.sqrt();
        for j in 0..side {
            let y = p.y + p.h * ((j as f64 + 0.5) / side as f64 - 0.5);
            for i in 0..side {
                let x = p.x + p.w * ((i as f64 + 0.5) / side as f64 - 0.5);
                let outer = hole(Pattern::Net, fraction(x), fraction(y));
                let shifted = x + self.slope * self.gap;
                let inner = hole(
                    self.pattern,
                    fraction((cos * shifted + sin * y) / period + 0.13),
                    fraction((cos * y - sin * shifted) / period + 0.07),
                );
                counts[2 * outer as usize + inner as usize] += 1;
            }
        }
        (0..4).map(|k| lut[k] * counts[k] as f64).sum::<f64>() / (side * side) as f64
    }

    // Exercise #209's chart projection, parallax, full optical solver and
    // convergence guard separately from the specialized four-state path.
    fn probe(self, p: Pixel) -> Result<f64, UnknownReason> {
        let material = |hole| {
            Ok(RayMaterial {
                hole,
                front: face(),
                back: face(),
            })
        };
        let net = |[u, v]: [f64; 2]| material(hole(Pattern::Net, u, v));
        let inner = |[u, v]: [f64; 2]| material(hole(self.pattern, u, v));
        let outer = Layer {
            id: "net",
            chart: PeriodicChart {
                origin_m: [0.; 2],
                period_m: [MM; 2],
                phase_cycles: [0.; 2],
                rotation_rad: 0.,
                strain: [[1., 0.], [0., 1.]],
                mirror: [false; 2],
            },
            provenance: Provenance::Synthetic,
            minimum_feature_cycles: 0.5,
            sample: &net,
        };
        let second = Layer {
            id: "inner",
            chart: PeriodicChart {
                period_m: [16. * MM / 226f64.sqrt(); 2],
                rotation_rad: 1f64.atan2(15.),
                phase_cycles: [0.13, 0.07],
                ..outer.chart
            },
            minimum_feature_cycles: 0.25,
            sample: &inner,
            provenance: Provenance::Synthetic,
        };
        let view = PlanarFootprint {
            center_m: [p.x * MM, p.y * MM],
            axes_m: [[p.w * MM, 0.], [0., p.h * MM]],
            separation_m: self.gap * MM,
            ray_direction: [self.slope, 0., 1.],
        };
        let pair = self.pattern != Pattern::Single;
        Ok(refine(
            view,
            &outer,
            pair.then_some(&second),
            96,
            if pair { 2 } else { 0 },
            DARK,
            WHITE,
        )?
        .mean
        .response
        .radiance
        .background_direct[0])
    }
}

// Fixed domain [-4,20] x [-4,4] mm. Prefix sums at vertices integrate
// piecewise constant cells exactly via bilinear fractional corner queries.
struct Table {
    stride: usize,
    scale: f64,
    data: Vec<f64>,
}
impl Table {
    fn build(scene: Scene, n: usize, lut: [f64; 4]) -> Self {
        let stride = 24 * n + 1;
        let mut data = vec![0.; stride * (8 * n + 1)];
        let scale = n as f64;
        for j in 1..=8 * n {
            let mut row = 0.;
            for i in 1..stride {
                let coord = |k: usize| (k as f64 - 0.5) / scale - 4.;
                row += lut[scene.ray(coord(i), coord(j))];
                let k = j * stride + i;
                data[k] = data[k - stride] + row;
            }
        }
        Self {
            stride,
            scale,
            data,
        }
    }
    fn corner(&self, x: f64, y: f64) -> f64 {
        let (u, v) = ((x + 4.) * self.scale, (y + 4.) * self.scale);
        // Adding the domain offset can round an interior query onto the last vertex.
        let i = (u.floor() as usize).min(self.stride - 2);
        let j = (v.floor() as usize).min(self.data.len() / self.stride - 2);
        let k = j * self.stride + i;
        let line = |offset: usize| blend(self.data[offset], self.data[offset + 1], u - i as f64);
        blend(line(k), line(k + self.stride), v - j as f64)
    }
    fn mean(&self, p: Pixel) -> f64 {
        let edge = |y| self.corner(p.x + p.w / 2., y) - self.corner(p.x - p.w / 2., y);
        (edge(p.y + p.h / 2.) - edge(p.y - p.h / 2.)) / (p.w * p.h * self.scale * self.scale)
    }
}
fn blend(a: f64, b: f64, t: f64) -> f64 {
    a * (1. - t) + b * t
}

struct Lod {
    scene: Scene,
    fine: Table,
    coarse: Table,
}
impl Lod {
    fn build(scene: Scene) -> Option<Self> {
        if ![0., 4.].contains(&scene.slope)
            || ![0., 0.1].contains(&scene.gap)
            || scene.pattern == Pattern::Single && scene.gap != 0.
        {
            return None;
        }
        let lut = states(scene.pattern);
        let start = Instant::now();
        let fine = Table::build(scene, 128, lut);
        let coarse = Table::build(scene, 64, lut);
        let bytes = (fine.data.len() + coarse.data.len()) * 8;
        assert!(bytes <= CAP);
        println!(
            "{scene:?} build={:?} payload_bytes={bytes}",
            start.elapsed()
        );
        Some(Self {
            scene,
            fine,
            coarse,
        })
    }
    fn query(&self, scene: Scene, p: Pixel) -> Option<f64> {
        if scene != self.scene
            || !(0.5..=5.).contains(&p.w)
            || !(0.5..=4.).contains(&p.h)
            || !(p.x.abs() + p.w / 2. < 20. && p.x - p.w / 2. > -4. && p.y.abs() + p.h / 2. < 4.)
        {
            return None;
        }
        let t = ((p.w.min(p.h) - 1.) / 0.75).clamp(0., 1.);
        Some(blend(
            self.fine.mean(p),
            self.coarse.mean(p),
            t * t * (3. - 2. * t),
        ))
    }
}

fn pixel(frame: usize, i: usize, res: f64, slope: f64) -> Pixel {
    let t = frame as f64 / 32.;
    let h = (1. + 2.5 * t) / res;
    Pixel {
        x: i as f64 / 4. + 0.031 + 0.18 * t,
        y: 0.21 - 0.12 * t,
        w: h * (1. + 0.1 * slope),
        h,
    }
}

// Fundamental of the 16 mm spatial repeat. Sample four times per outer
// period so the two carriers are separate from the difference frequency.
fn beat(line: &[f64; N]) -> f64 {
    let (mut c, mut s) = (0., 0.);
    for (i, x) in line.iter().enumerate() {
        let (sin, cos) = (TAU * i as f64 / N as f64).sin_cos();
        c += x * cos;
        s += x * sin;
    }
    2. * c.hypot(s) / N as f64
}

fn sweep(lod: &Lod, res: f64) -> (Vec<u64>, usize) {
    let scene = lod.scene;
    let mut bits = Vec::new();
    let mut errors = Vec::new();
    let mut previous = [0.; N];
    let mut jump = 0f64;
    let mut peak = 0f64;
    let mut approx_peak = 0f64;
    let mut worst_ratio = 0f64;
    let mut rejected = 0u64;
    let mut probe_max = 0f64;
    let mut query_ns = 0;
    let lut = states(scene.pattern);
    for f in 0..FRAMES {
        let at = |i| pixel(f, i, res, scene.slope);
        let start = Instant::now();
        let line: [f64; N] = std::array::from_fn(|i| lod.query(scene, at(i)).unwrap());
        query_ns += start.elapsed().as_nanos();
        let reference = std::array::from_fn(|i| scene.reference(at(i), 509, lut));
        match scene.probe(at(0)) {
            Ok(x) => {
                probe_max = probe_max.max((x - reference[0]).abs());
            }
            Err(UnknownReason::Unconverged { .. }) => rejected |= 1 << f,
            Err(e) => panic!("{scene:?} frame {f}: {e:?}"),
        }
        for i in 0..N {
            let e = line[i] - reference[i];
            assert!(e.is_finite());
            if f != 0 {
                jump = jump.max((e - previous[i]).abs())
            }
            previous[i] = e;
            errors.push(e.abs());
            bits.push(line[i].to_bits());
        }
        let (a, b) = (beat(&reference), beat(&line));
        peak = peak.max(a);
        approx_peak = approx_peak.max(b);
        let tolerance = if a <= 0.01 { 0.01 } else { 0.1 * a };
        worst_ratio = worst_ratio.max((b - a).abs() / tolerance);
    }
    errors.sort_by(f64::total_cmp);
    let accepted = FRAMES - rejected.count_ones() as usize;
    let probe_error = (accepted > 0).then_some(probe_max);
    let p95 = errors[(95 * errors.len()).div_ceil(100) - 1];
    println!(
        "res={res} p95={p95:.7} jump={jump:.7} beat_ref={peak:.7} beat_lod={approx_peak:.7} worst_beat_budget={worst_ratio:.5} refine_ok={accepted}/33 unconverged_mask={rejected:#x} refine_max_error={probe_error:.7?} ns_per_line={} logical_bytes_per_line={}",
        query_ns / FRAMES as u128,
        N * 2 * 4 * 4 * 8
    );
    assert!(
        peak > 0.01
            && (peak - approx_peak).abs() <= 0.1 * peak
            && worst_ratio <= 1.
            && p95 <= LIMIT
            && jump <= LIMIT
            && probe_max <= LIMIT
    );
    (bits, accepted)
}

fn main() {
    let start = Instant::now();
    for pattern in [Pattern::Net, Pattern::Knit] {
        let scene = Scene {
            pattern,
            slope: 0.,
            gap: 0.1,
        };
        let mut first = Vec::new();
        for slope in [0., 4.] {
            let lod = Lod::build(Scene { slope, ..scene }).unwrap();
            let mut successes = 0;
            for res in [1., 2.] {
                let (bits, count) = sweep(&lod, res);
                successes += count;
                if slope == 0. {
                    first.extend(bits)
                }
            }
            assert!(
                successes > 0,
                "no accepted #209 probes for {pattern:?} slope {slope}"
            );
        }
        let replay = Lod::build(scene).unwrap();
        let mut index = 0;
        for res in [1., 2.] {
            for f in 0..FRAMES {
                for i in 0..N {
                    assert_eq!(
                        first[index],
                        replay.query(scene, pixel(f, i, res, 0.)).unwrap().to_bits()
                    );
                    index += 1;
                }
            }
        }
        println!("A/B/A bitwise replay {index} samples");
    }
    for pattern in [Pattern::Single, Pattern::Net] {
        let scene = Scene {
            pattern,
            slope: 4.,
            gap: 0.,
        };
        let lod = Lod::build(scene).unwrap();
        let p = Pixel {
            x: 0.,
            y: 0.,
            w: 2.,
            h: 2.,
        };
        let value = lod.query(scene, p).unwrap();
        assert!((value - scene.reference(p, 509, states(pattern))).abs() < LIMIT);
        if pattern == Pattern::Single {
            assert!((value - scene.probe(p).unwrap()).abs() < 1e-9)
        }
        assert!(lod.query(Scene { slope: 0., ..scene }, p).is_none());
        for bad in [
            Pixel { x: 20., ..p },
            Pixel { w: 0.01, ..p },
            Pixel { y: f64::NAN, ..p },
        ] {
            assert!(lod.query(scene, bad).is_none());
        }
        assert!(
            Lod::build(Scene {
                slope: 2000.,
                ..scene
            })
            .is_none()
        );
    }
    println!(
        "single, zero gap and unsupported guards passed; CPU only elapsed={:?}",
        start.elapsed()
    );
}
