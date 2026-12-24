//! Periodic orthographic projection of a continuous weft-knit yarn.
//! The same small, mipmapped unit cells feed the CPU baker and the GPU.
use std::{f32::consts::TAU, sync::OnceLock};

pub const SIZE: u32 = 128;
pub const MIPS: u32 = SIZE.ilog2() + 1;
// 0.75, 1.00, ... 2.75. The second bank stores optical and directional data.
const STEPS: u32 = 9;
pub const LAYERS: u32 = STEPS * 2;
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

fn project(stretch: f32) -> Vec<Hit> {
    let width = stretch.sqrt();
    let radius = 0.154 / width.sqrt();
    let mut hits = vec![Hit::default(); (SIZE * SIZE) as usize];
    let n = SIZE as f32;
    for i in 0..SEGMENTS {
        let [x, y, z] = center(i as f32 / SEGMENTS as f32, width);
        let [ex, ey, ez] = center((i + 1) as f32 / SEGMENTS as f32, width);
        let (dx, dy, dz) = (ex - x, ey - y, ez - z);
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
                let upper = 0.5 + z + front * dz + chord2(front).sqrt();
                let lower = 0.5 + z + back * dz - chord2(back).sqrt();
                let row = j.rem_euclid(SIZE as i32) as u32;
                let col = k.rem_euclid(SIZE as i32) as u32;
                let hit = &mut hits[(row * SIZE + col) as usize];
                let lo = (lower * 64.0) as u32;
                let hi = (upper * 64.0).ceil() as u32;
                hit.occupied |= (1u64 << hi) - (1u64 << lo);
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

impl KnitAtlas {
    fn build() -> Self {
        let mut levels = vec![Vec::new(); (LAYERS * MIPS) as usize];
        for step in 0..STEPS {
            let hits = project(0.75 + step as f32 * 0.25);
            let mean = hits.iter().map(|h| h.occupied.count_ones()).sum::<u32>() as f32
                / hits.len() as f32;
            for bank in 0..2 {
                let base = ((step + bank * STEPS) * MIPS) as usize;
                let mut pixels = Vec::with_capacity(hits.len() * 4);
                for h in &hits {
                    let pair = if bank == 0 { h.normal } else { h.axis };
                    let data = if bank == 0 {
                        [h.z, f32::from(h.occupied != 0)]
                    } else {
                        // Relative optical mass, including multiple yarns along a ray.
                        [h.occupied.count_ones() as f32 / (4.0 * mean), 0.0]
                    };
                    pixels.extend([
                        encode(0.5 + 0.5 * pair[0]),
                        encode(0.5 + 0.5 * pair[1]),
                        encode(data[0]),
                        encode(data[1]),
                    ]);
                }
                levels[base] = pixels;
                for mip in 1..MIPS {
                    let size = (SIZE >> mip) as usize;
                    let src = &levels[base + mip as usize - 1];
                    let mut dst = Vec::with_capacity(size * size * 4);
                    for y in 0..size {
                        for x in 0..size {
                            for c in 0..4 {
                                let a = 8 * (y * size * 2 + x) + c;
                                let b = a + 8 * size;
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
        let layer = ((stretch - 0.75) * 4.0).clamp(0.0, (STEPS - 1) as f32);
        let lo = layer as u32;
        let hi = (lo + 1).min(STEPS - 1);
        let mip = (footprint * SIZE as f32)
            .max(1.0)
            .log2()
            .round()
            .min((MIPS - 1) as f32) as u32;
        let bilinear = BilinearFootprint::new(mip, uv);
        let read = |bank| -> [f32; 4] {
            let a = bilinear.sample(self.pixels(lo + bank, mip));
            let b = bilinear.sample(self.pixels(hi + bank, mip));
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * layer.fract())
        };
        let [x, y, z, coverage] = read(0);
        let mass = read(STEPS)[2] * 4.0;
        Stitch {
            normal: [x, y].map(|c| (c * 255.0 - 128.0) / 127.0),
            height: z - 0.5 * coverage,
            coverage,
            mass,
        }
    }
}

pub struct Stitch {
    pub normal: [f32; 2],
    pub height: f32,
    pub coverage: f32,
    pub mass: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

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
