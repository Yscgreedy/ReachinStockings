//! Periodic orthographic projection of a continuous weft-knit yarn.
//! The same small, mipmapped unit cells feed the CPU baker and the GPU.
use std::{f32::consts::TAU, sync::OnceLock};

pub const SIZE: u32 = 128;
pub const MIPS: u32 = SIZE.ilog2() + 1;
// 0.75, 1.00, ... 2.75. The second bank stores optical and directional data.
const STEPS: u32 = 9;
const STATES: u32 = 3;
pub const LAYERS: u32 = STEPS * 2 * STATES;
const SEGMENTS: u32 = 128;

struct BilinearFootprint {
    offsets: [usize; 4],
    fx: f32,
    fy: f32,
}

impl BilinearFootprint {
    fn new(mip: u32, uv: [f32; 2]) -> Self {
        let size = (SIZE >> mip) as usize;
        let [x, y] = uv.map(|p| p.rem_euclid(1.0) * size as f32 + size as f32 - 0.5);
        let at = |i: usize, j: usize| 4 * ((j % size) * size + i % size);
        let (i, j) = (x as usize, y as usize);
        Self {
            offsets: [at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)],
            fx: x.fract(),
            fy: y.fract(),
        }
    }

    fn sample(&self, pixels: &[u8]) -> [f32; 4] {
        let Self { offsets, fx, fy } = *self;
        std::array::from_fn(|c| {
            let [a, b, d, e] = offsets.map(|p| pixels[p + c] as f32);
            ((a + fx * (b - a)) * (1.0 - fy) + (d + fx * (e - d)) * fy) / 255.0
        })
    }
}

pub struct KnitAtlas {
    levels: Vec<Vec<u8>>,
}

pub fn atlas() -> &'static KnitAtlas {
    static ATLAS: OnceLock<KnitAtlas> = OnceLock::new();
    ATLAS.get_or_init(KnitAtlas::build)
}

#[derive(Default, Clone, Copy)]
struct Hit {
    z: f32,
    normal: [f32; 2],
    axis: [f32; 2],
    // Union of ray intervals, so overlapping segments of the same yarn
    // never count twice. One bit represents 1/64 stitch pitch in depth.
    occupied: u64,
}

fn encode(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

// A course advances one pitch per period. The lateral return creates the
// neck, the vertical excursion catches the next course and the Z excursion
// passes the loop head behind the legs of its neighbour.
pub fn center(t: f32, width: f32) -> [f32; 3] {
    let p = TAU * t;
    [
        width * t + 0.215 * width.sqrt() * (2.0 * p).sin(),
        0.78 * p.cos(),
        -0.155 * (2.0 * p).cos(),
    ]
}

/// A periodic course. Coordinates use row pitch as length unit.
pub struct LoopPath {
    pub points: Vec<[f32; 3]>,
    pub radius: f32,
    pub aspect: f32,
}

impl LoopPath {
    pub fn point(&self, t: f32) -> [f32; 3] {
        let f = t.clamp(0., 1.) * SEGMENTS as f32;
        if f >= SEGMENTS as f32 {
            return self.points[SEGMENTS as usize];
        }
        let i = f as usize;
        // Periodic cubic tangents avoid a kink in the filament frame at each knot.
        let n = SEGMENTS as usize;
        let u = f - i as f32;
        std::array::from_fn(|k| {
            let period = self.points[n][k] - self.points[0][k];
            let a = if i == 0 {
                self.points[n - 1][k] - period
            } else {
                self.points[i - 1][k]
            };
            let b = self.points[i][k];
            let c = self.points[i + 1][k];
            let d = if i + 2 > n {
                self.points[1][k] + period
            } else {
                self.points[i + 2][k]
            };
            b + 0.5
                * u
                * ((c - a) + u * ((2. * a - 5. * b + 4. * c - d) + u * (3. * (b - c) + d - a)))
        })
    }
}

/// Redistribute arc length between crown and legs, then project periodic
/// crossing contacts. Between fixed stitch centres the yarn can slide.
pub fn loop_path(opening: f32, load: f32) -> LoopPath {
    let width = opening.clamp(0.75, 2.75).sqrt();
    let load = load.clamp(0., 1.);
    let n = SEGMENTS as usize;
    let base = 0.154 / width.sqrt();
    let flatten = 1. - 0.24 * load;
    let radius = base / flatten.sqrt();
    let mut points: Vec<_> = (0..n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let [x, y, z] = center(t, width);
            [
                x + load * 0.048 * (2. * TAU * t).sin(),
                y * (1. - 0.09 * load),
                z * flatten,
            ]
        })
        .collect();
    if load > 0. {
        let anchor = points.clone();
        for iteration in 0..68 {
            if iteration < 44 {
                let old = points.clone();
                for (i, p) in points.iter_mut().enumerate() {
                    let a = old[(i + n - 1) % n];
                    let b = old[(i + 1) % n];
                    for k in 0..3 {
                        let wrap = if k != 0 {
                            0.
                        } else if i == 0 {
                            -width
                        } else if i == n - 1 {
                            width
                        } else {
                            0.
                        };
                        let mobility = if k == 2 { 0.4 } else { 0.24 };
                        p[k] += mobility * (a[k] + b[k] + wrap - 2. * p[k])
                            + 0.04 * (anchor[i][k] - p[k]);
                    }
                }
            }
            // Nearest periodic image. Skip neighbours along the same strand.
            for i in 0..n {
                for j in i + 1..n {
                    let dx = points[j][0] - points[i][0];
                    let dy = points[j][1] - points[i][1];
                    let col = (dx / width).round();
                    let row = dy.round();
                    if row == 0. && ((j - i) as f32 - col * n as f32).abs() < n as f32 * 0.19 {
                        continue;
                    }
                    let h2 =
                        (2. * radius).powi(2) - (dx - col * width).powi(2) - (dy - row).powi(2);
                    if h2 <= 0. {
                        continue;
                    }
                    let dz = points[j][2] - points[i][2];
                    let separation = flatten * h2.sqrt();
                    if dz.abs() < separation {
                        let shift = 0.5 * (separation - dz.abs()) * dz.signum();
                        points[i][2] -= shift;
                        points[j][2] += shift;
                    }
                }
            }
        }
    }
    let [x, y, z] = points[0];
    points.push([x + width, y, z]);
    LoopPath {
        points,
        radius,
        aspect: flatten,
    }
}

#[cfg(test)]
fn project(stretch: f32) -> Vec<Hit> {
    project_loaded(stretch, 0.)
}

fn project_loaded(stretch: f32, load: f32) -> Vec<Hit> {
    let width = stretch.sqrt();
    let path = loop_path(stretch, load);
    let radius = path.radius;
    let mut hits = vec![Hit::default(); (SIZE * SIZE) as usize];
    let n = SIZE as f32;
    for i in 0..SEGMENTS {
        let [x, y, z] = path.points[i as usize];
        let [ex, ey, ez] = path.points[i as usize + 1];
        let (dx, dy, dz) = (ex - x, ey - y, (ez - z) / path.aspect);
        let inv = (dx * dx + dy * dy).recip();
        // Store the double angle: opposite directions of a yarn have
        // identical reflectance and must not cancel during mip filtering.
        let axis = [(dx * dx - dy * dy) * inv, 2.0 * dx * dy * inv];
        let bounds = |a: f32, b: f32, scale: f32| {
            ((a.min(b) - radius) * scale).floor() as i32
                ..((a.max(b) + radius) * scale).ceil() as i32
        };
        for j in bounds(y, ey, n) {
            let py = (j as f32 + 0.5) / n - y;
            for k in bounds(x, ex, n / width) {
                let px = (k as f32 + 0.5) * width / n - x;
                // Intersect a vertical ray with the swept sphere. The high
                // and low points need different parameters on a sloped yarn.
                let t = (px * dx + py * dy) * inv;
                let d2 = (px - t * dx).powi(2) + (py - t * dy).powi(2);
                if d2 >= radius * radius {
                    continue;
                }
                let offset = dz * inv * ((radius * radius - d2) / (1.0 + dz * dz * inv)).sqrt();
                let front = (t + offset).clamp(0.0, 1.0);
                let back = (t - offset).clamp(0.0, 1.0);
                let chord2 =
                    |s: f32| radius * radius - (px - s * dx).powi(2) - (py - s * dy).powi(2);
                if chord2(front) < 0.0 || chord2(back) < 0.0 {
                    continue;
                }
                let upper = 0.5 + z + path.aspect * (front * dz + chord2(front).sqrt());
                let lower = 0.5 + z + path.aspect * (back * dz - chord2(back).sqrt());
                let row = j.rem_euclid(SIZE as i32) as u32;
                let col = k.rem_euclid(SIZE as i32) as u32;
                let hit = &mut hits[(row * SIZE + col) as usize];
                let lo = (lower * 64.0) as u32;
                let hi = (upper * 64.0).ceil() as u32;
                let mask = |end: u32| u64::MAX.checked_shl(end).unwrap_or(0);
                hit.occupied |= mask(lo) & !mask(hi);
                if upper > hit.z {
                    hit.z = upper;
                    hit.normal = [(px - front * dx) / radius, (py - front * dy) / radius];
                    hit.axis = axis;
                }
            }
        }
    }
    hits
}

// CPU and WGSL decode RG as (byte - 128) / 127. Keep opposite
// moments symmetric around the empty texel, including at the endpoints.
fn encode_axis(moment: [f32; 2]) -> [u8; 2] {
    moment.map(|v| (128.0 + (127.0 * v.clamp(-1.0, 1.0)).round()) as u8)
}

impl KnitAtlas {
    fn build() -> Self {
        let mut levels = vec![Vec::new(); (LAYERS * MIPS) as usize];
        for cell in 0..STEPS * STATES {
            let step = cell % STEPS;
            let state = cell / STEPS;
            let hits = project_loaded(0.75 + step as f32 * 0.25, state as f32 / 2.);
            let mean = hits.iter().map(|h| h.occupied.count_ones()).sum::<u32>() as f32
                / hits.len() as f32;
            for bank in 0..2 {
                let base = ((step + (bank + 2 * state) * STEPS) * MIPS) as usize;
                let mut pixels = Vec::with_capacity(hits.len() * 4);
                for h in &hits {
                    let rg = if bank == 0 {
                        h.normal.map(|v| encode(0.5 + 0.5 * v))
                    } else {
                        encode_axis(h.axis)
                    };
                    let data = if bank == 0 {
                        [h.z, f32::from(h.occupied != 0)]
                    } else {
                        // Relative optical mass, including multiple yarns along a ray.
                        [h.occupied.count_ones() as f32 / (4.0 * mean), 0.0]
                    };
                    pixels.extend([rg[0], rg[1], encode(data[0]), encode(data[1])]);
                }
                levels[base] = pixels;
                // Reduce unquantized moments in place. Repeated byte rounding
                // would bias weak directions as the footprint grows.
                let mut moments =
                    (bank == 1).then(|| hits.iter().map(|h| h.axis).collect::<Vec<_>>());
                for mip in 1..MIPS {
                    let size = (SIZE >> mip) as usize;
                    let src = &levels[base + mip as usize - 1];
                    let mut dst = Vec::with_capacity(size * size * 4);
                    for y in 0..size {
                        for x in 0..size {
                            let top = 2 * (y * size * 2 + x);
                            let bottom = top + 2 * size;
                            let first_byte = if let Some(rg) = &mut moments {
                                let mean = std::array::from_fn(|c| {
                                    0.25 * (rg[top][c]
                                        + rg[top + 1][c]
                                        + rg[bottom][c]
                                        + rg[bottom + 1][c])
                                });
                                rg[y * size + x] = mean;
                                dst.extend(encode_axis(mean));
                                2
                            } else {
                                0
                            };
                            for c in first_byte..4 {
                                let a = 4 * top + c;
                                let b = 4 * bottom + c;
                                let sum = src[a] as u16
                                    + src[a + 4] as u16
                                    + src[b] as u16
                                    + src[b + 4] as u16;
                                dst.push(((sum + 2) / 4) as u8);
                            }
                        }
                    }
                    levels[base + mip as usize] = dst;
                }
            }
        }
        Self { levels }
    }

    pub fn pixels(&self, layer: u32, mip: u32) -> &[u8] {
        &self.levels[(layer * MIPS + mip) as usize]
    }

    pub fn sample(&self, uv: [f32; 2], stretch: f32, footprint: f32) -> Stitch {
        self.sample_loaded(uv, stretch, footprint, 0.)
    }

    pub fn sample_loaded(&self, uv: [f32; 2], stretch: f32, footprint: f32, load: f32) -> Stitch {
        let layer = ((stretch - 0.75) * 4.0).clamp(0.0, (STEPS - 1) as f32);
        let lo = layer as u32;
        let hi = (lo + 1).min(STEPS - 1);
        let mip = (footprint * SIZE as f32)
            .max(1.0)
            .log2()
            .round()
            .min((MIPS - 1) as f32) as u32;
        let bilinear = BilinearFootprint::new(mip, uv);
        let sample = |bank| -> [f32; 4] {
            let a = bilinear.sample(self.pixels(lo + bank, mip));
            let b = bilinear.sample(self.pixels(hi + bank, mip));
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * layer.fract())
        };
        let read = |bank: u32| {
            let w = 2. * load.clamp(0., 1.);
            let offset = bank + 2 * STEPS * w.floor() as u32;
            let a = sample(offset);
            if w.fract() == 0. {
                return a;
            }
            let b = sample(offset + 2 * STEPS);
            std::array::from_fn(|k| a[k] + w.fract() * (b[k] - a[k]))
        };
        let [x, y, z, coverage] = read(0);
        let [a, b, density, _] = read(STEPS);
        Stitch {
            normal: [x, y].map(|c| (c * 255.0 - 128.0) / 127.0),
            height: z - 0.5 * coverage,
            coverage,
            mass: density * 4.0,
            axis2: [a, b].map(|c| (c * 255.0 - 128.0) / 127.0),
        }
    }
}

pub struct Stitch {
    pub normal: [f32; 2],
    pub height: f32,
    pub coverage: f32,
    pub mass: f32,
    /// Filtered, coverage-weighted (cos 2theta, sin 2theta) in the loop plane.
    pub axis2: [f32; 2],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaded_periodic_crossings_and_mass() {
        for step in 0..STEPS {
            let opening = 0.75 + step as f32 * 0.25;
            for load in [0.5, 1.] {
                let p = loop_path(opening, load);
                let width = opening.sqrt();
                assert_eq!(p.point(0.)[1..], p.point(1.)[1..]);
                assert!((p.point(1.)[0] - p.point(0.)[0] - width).abs() < 1e-5);
                assert!((p.radius.powi(2) * p.aspect - 0.154f32.powi(2) / width).abs() < 1e-6);
                let mut contacts = 0;
                for a in &p.points {
                    for b in &p.points {
                        let dy = a[1] - b[1];
                        if dy.round() != 1. {
                            continue;
                        }
                        let dx = a[0] - b[0];
                        let dist2 = (dx - width * (dx / width).round()).powi(2)
                            + (dy - 1.).powi(2)
                            + ((a[2] - b[2]) / p.aspect).powi(2);
                        if dist2 < 4.1 * p.radius.powi(2) {
                            contacts += 1;
                        }
                        assert!(
                            dist2.sqrt() > 2. * p.radius - 0.002,
                            "{opening} {load} {}",
                            dist2.sqrt() - 2. * p.radius
                        );
                    }
                }
                assert!(contacts > 0);
                let m = atlas().sample_loaded([0.5; 2], opening, 1., load);
                assert!((m.mass - 1.).abs() < 0.05);
            }
        }
    }

    #[test]
    fn bilinear_footprint_wraps_both_uv_axes() {
        let pixels = [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30];
        let mip = MIPS - 2;
        let sample = |uv| BilinearFootprint::new(mip, uv).sample(&pixels);
        let rgba = |values: [u8; 4]| values.map(|v| v as f32 / 255.0);

        assert_eq!(sample([0.25, 0.25]), rgba([0, 2, 4, 6]));
        assert_eq!(sample([-0.25, 1.25]), rgba([8, 10, 12, 14]));
        assert_eq!(sample([0.0, 0.25]), rgba([4, 6, 8, 10]));
        assert_eq!(sample([1.0, -0.75]), sample([0.0, 0.25]));
        assert_eq!(sample([0.75, 0.0]), rgba([16, 18, 20, 22]));
    }

    #[test]
    fn knit_axis_matches_direct_box_average_at_every_mip() {
        // Compare the public sampler with one f64 sum over the visible
        // segments, including empty rays. Allow just one RG8 quantization.
        for (stretch, load) in [(1.0, 0.0), (1.75, 0.5), (2.75, 1.0)] {
            let hits = project_loaded(stretch, load);
            for mip in 0..MIPS {
                let span = 1usize << mip;
                let size = SIZE as usize / span;
                for y in 0..size {
                    for x in 0..size {
                        let mut sum = [0.0_f64; 2];
                        for row in y * span..(y + 1) * span {
                            let start = row * SIZE as usize + x * span;
                            for hit in &hits[start..start + span] {
                                sum[0] += f64::from(hit.axis[0]);
                                sum[1] += f64::from(hit.axis[1]);
                            }
                        }
                        let uv = [x, y].map(|i| (i as f32 + 0.5) / size as f32);
                        let sample = atlas().sample_loaded(uv, stretch, 1.0 / size as f32, load);
                        for (actual, total) in sample.axis2.into_iter().zip(sum) {
                            let expected = total / (span * span) as f64;
                            assert!(
                                (f64::from(actual) - expected).abs() <= 0.5 / 127.0 + 1e-6,
                                "mip={mip} uv={uv:?} {actual} vs {expected}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn tension_opens_pores_and_mipmaps_preserve_optical_mass() {
        let mut previous = 1.0;
        for step in 0..STEPS {
            let hits = project(0.75 + step as f32 * 0.25);
            let covered = hits.iter().filter(|h| h.occupied != 0).count();
            let coverage = covered as f32 / hits.len() as f32;
            assert!(coverage < previous && coverage > 0.35);
            previous = coverage;
            // Some rays must hit two separate yarns at loop crossings.
            assert!(
                hits.iter()
                    .any(|h| (h.occupied & !(h.occupied << 1)).count_ones() > 1)
            );
            let averaged = atlas().pixels(step, MIPS - 1);
            assert!((averaged[3] as f32 / 255.0 - coverage).abs() < 0.02);
            let mass = atlas().pixels(step + STEPS, MIPS - 1)[2] as f32 * 4.0 / 255.0;
            assert!((mass - 1.0).abs() < 0.05);
        }
    }

    #[test]
    fn samples_are_continuous_across_tension_layers() {
        for i in 1..STEPS - 1 {
            let lambda = 0.75 + 0.25 * i as f32;
            for x in 0..32 {
                let uv = [x as f32 / 32.0, 0.42];
                let a = atlas().sample(uv, lambda - 0.0001, 0.025);
                let b = atlas().sample(uv, lambda + 0.0001, 0.025);
                assert!((a.coverage - b.coverage).abs() < 0.001);
                assert!((a.mass - b.mass).abs() < 0.004);
                assert!((a.height - b.height).abs() < 0.001);
            }
        }
    }
}
