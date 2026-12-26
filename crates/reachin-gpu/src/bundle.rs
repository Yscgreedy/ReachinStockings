//! Build direction groups for the optional Studio preview and CPU audit.
use glam::DVec3;
use reachin_core::{
    covered::{Bundle, directions::Directions},
    industrial::IndustrialSpec,
};
use reachin_geometry::yarn::visibility::{Record, Reference};

pub mod footprint;

pub type Groups = [[f32; 4]; 3];

/// Full per-filament modes and a three-layer compression for the same geometry.
/// The record must come from this bundle. Angles are unrolled helical inclinations.
pub fn modes(bundle: &Bundle, record: &Record) -> Option<(Vec<[f32; 4]>, Groups)> {
    let dirs = Directions::new(bundle)?;
    let hit = record.observed.first.iter().sum::<f64>();
    if hit <= 0. {
        return None;
    }
    let core = record.observed.first[0] / hit;
    let mut groups = [[0.; 4]; 3];
    for (i, l) in record.layers.iter().enumerate() {
        let escape = |a: f64, b: f64| {
            if b > 0. {
                (a / b).clamp(0., 1.) as f32
            } else {
                0.
            }
        };
        let weight = if i == 0 {
            core
        } else {
            (1. - core) * l.cover_weight
        };
        groups[i] = [
            0.,
            weight as f32,
            escape(l.joint, l.incoming),
            escape(l.outgoing, 1. - l.back_out),
        ];
    }
    let mut full = vec![groups[0]];
    let mut sums = [0.; 3];
    for s in dirs.at(record.stretch, record.phase_mm)? {
        let mut m = groups[s.layer];
        m[0] = s.tilt as f32;
        m[1] = ((1. - core) * s.weight) as f32;
        sums[s.layer] += s.weight;
        groups[s.layer][0] += (s.tilt * s.weight) as f32;
        full.push(m);
    }
    for i in 1..3 {
        if (sums[i] - record.layers[i].cover_weight).abs() > 1e-8 {
            return None;
        }
        if sums[i] > 0. {
            groups[i][0] /= sums[i] as f32;
        }
    }
    Some((full, groups))
}

/// Three layer rows followed by per-layer R escape at 30/60 degrees
/// along/across the yarn. The first three T and mass entries use normal view.
pub type Preview = [[f32; 4]; 6];

pub fn preview(spec: &IndustrialSpec) -> Option<Preview> {
    let b = Bundle::from_spec(spec)?;
    let geometry = Reference::new(&b, None, 1., 0.)?;
    let mut table = Preview::default();
    let normal = geometry.query(DVec3::Z, DVec3::Z, 512)?;
    table[..3].copy_from_slice(&modes(&b, &normal)?.1);
    for (k, d) in [DVec3::X, DVec3::Y].into_iter().enumerate() {
        for (j, angle) in [30_f64, 60.].into_iter().enumerate() {
            let (x, z) = angle.to_radians().sin_cos();
            let r = geometry.query(d * x + DVec3::Z * z, -d * x + DVec3::Z * z, 512)?;
            for (i, m) in modes(&b, &r)?.1.iter().enumerate() {
                table[3 + i][2 * k + j] = m[2];
            }
        }
    }
    Some(table)
}

/// Local X is the yarn axis. Interpolate in projected half-difference.
pub fn lookup(table: &Preview, view: [f32; 3], light: [f32; 3]) -> Groups {
    let x = (view[0] - light[0]) * 0.5;
    let y = (view[1] - light[1]) * 0.5;
    let h = x.hypot(y);
    let t = y * y / (h * h).max(1e-8);
    std::array::from_fn(|i| {
        let mut m = table[i];
        let [a, b, c, d] = table[i + 3];
        let mid = a + (c - a) * t;
        let far = b + (d - b) * t;
        m[2] = if h < 0.5 {
            m[2] + (mid - m[2]) * (2. * h)
        } else {
            mid + (far - mid) * ((h - 0.5) / 0.3660254).min(1.)
        };
        m
    })
}
