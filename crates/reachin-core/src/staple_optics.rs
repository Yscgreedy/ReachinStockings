//! Opt-in synthetic straight-yarn CPU reference. See validation/staple-optics-v1.
//! No OpenPBR terms should be added to this closed budget.
use crate::staple::{Coupon, Origin, Path};

pub const SIDE: usize = 512;
pub const PITCH_MM: f64 = 0.002;
const SCALE: f64 = (1_u64 << 32) as f64;
// Exact Q32 prefixes can be as large as SIDE*SCALE. Fractional prefix
// subtraction and up to SIDE row additions can accumulate binary64 error.
// This budget (~1.82e-12) is still much smaller than one Q32 unit; it is
// only for representation roundoff, never a physical energy tolerance.
const PARTITION_ROUNDOFF: f64 = 16. * SIDE as f64 * f64::EPSILON;

fn bounded_unit(value: f64) -> Result<f64, &'static str> {
    if !(-PARTITION_ROUNDOFF..=1. + PARTITION_ROUNDOFF).contains(&value) {
        return Err("invalid optical partition");
    }
    Ok(value.clamp(0., 1.))
}

/// Reconcile only tiny interpolation roundoff in the shared B/H/open budget.
/// A materially invalid aggregate refuses; valid values retain their original
/// operation order. Never manufacture a second independent hair budget.
fn bounded_partition(mean: [f64; 3]) -> Result<[f64; 4], &'static str> {
    let mut p = [
        bounded_unit(mean[0])?,
        bounded_unit(mean[1])?,
        bounded_unit(mean[2])?,
    ];
    let raw_total = mean[0] + mean[1] + mean[2];
    let total = p[0] + p[1] + p[2];
    if raw_total > 1. + PARTITION_ROUNDOFF || total > 1. + PARTITION_ROUNDOFF {
        return Err("invalid optical partition");
    }
    if total > 1. {
        p = p.map(|v| v / total);
    }
    let [body, hair, open] = p;
    let remainder = 1. - body;
    // The final subtraction is the authoritative representable remainder;
    // cap only the already validated, roundoff-sized residual overshoot.
    if hair > remainder + PARTITION_ROUNDOFF {
        return Err("invalid optical partition");
    }
    let hair = hair.min(remainder);
    let transmission = remainder - hair;
    if open > transmission + PARTITION_ROUNDOFF {
        return Err("invalid optical partition");
    }
    Ok([body, hair, open.min(transmission), transmission])
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Response {
    pub source: Origin,
    /// Geometrically empty fraction, already included in transmission.
    pub gap: f64,
    pub primary: [f64; 3],
    pub geometry: [f64; 3],
    pub fuzz: [f64; 3],
    pub transmission: f64,
    pub absorbed: [f64; 3],
}

impl Response {
    pub fn reflection(self) -> [f64; 3] {
        std::array::from_fn(|i| self.primary[i] + self.geometry[i] + self.fuzz[i])
    }
}

/// Orthographic crop centered on (x_mm, 0), rotated about the yarn axis.
/// Each row stores prefix sums of body and hair interception and uncovered area, in Q32.
/// Even an entirely full row sums exactly in f64, preserving empty intervals.
pub struct Tile {
    rows: Vec<[f64; 3]>,
    cosine: f64,
}

#[derive(Default, Clone)]
struct Cell {
    depth: [f64; 2],
    last: usize,
}

impl Tile {
    /// Uses only V1 sized paths. Optional 1F plating is a straight axial
    /// cylinder with caller-supplied density in kg/m³ (µg/mm³).
    pub fn project(
        c: &Coupon,
        x_mm: f64,
        angle_rad: f64,
        plating_density: Option<f64>,
    ) -> Result<Self, &'static str> {
        if !(0.0..=100.).contains(&x_mm)
            || !(0.0..=std::f64::consts::FRAC_PI_2).contains(&angle_rad)
            || c.body.len() != 64
            || c.hairs.len() > 1000
            || c.source != Origin::Derived
            || !(1.0..=100000.).contains(&c.ground_ug)
        {
            return Err("unsupported crop or V1 coupon");
        }
        let plate = match (c.plating_ug, plating_density) {
            (0., None) => None,
            (m, Some(rho)) if (1.0..=100000.).contains(&m) && (1.0..=10000.).contains(&rho) => {
                Some(Path {
                    points_mm: vec![[0.; 3], [100., 0., 0.]],
                    diameter_um: 2000. * (m / (100. * rho * std::f64::consts::PI)).sqrt(),
                    mass_ug: m,
                })
            }
            _ => return Err("plating mass and density must agree"),
        };
        let mass: f64 = c.body.iter().chain(&c.hairs).map(|p| p.mass_ug).sum();
        if (mass - c.ground_ug).abs() > 1e-7 {
            return Err("ground mass mismatch");
        }
        let (sin, cosine) = angle_rad.sin_cos();
        let project = |[x, y, z]: [f64; 3]| {
            [
                (x - x_mm) / PITCH_MM + SIDE as f64 * 0.5,
                (y * cosine - z * sin) / PITCH_MM + SIDE as f64 * 0.5,
            ]
        };
        let mut cells = vec![Cell::default(); SIDE * SIDE];
        let mut budget = 8_000_000usize;
        let paths = c
            .body
            .iter()
            .map(|p| (p, false, 2881, 100.))
            .chain(c.hairs.iter().map(|p| (p, true, 2, 100.)))
            .chain(plate.iter().map(|p| (p, false, 2, 50000.)));
        for (id, (path, hair, max_points, max_diameter)) in paths.enumerate() {
            if !(2..=max_points).contains(&path.points_mm.len())
                || !(1.0..=max_diameter).contains(&path.diameter_um)
                || !(path.mass_ug > 0. && path.mass_ug <= 100000.)
                || path
                    .points_mm
                    .iter()
                    .flatten()
                    .any(|v| v.abs() > 200. || !v.is_finite())
            {
                return Err("invalid path");
            }
            let length: f64 = path
                .points_mm
                .windows(2)
                .map(|p| {
                    let [x, y, z] = std::array::from_fn(|i| p[1][i] - p[0][i]);
                    (x * x + y * y + z * z).sqrt()
                })
                .sum();
            if !(0.001..=101.).contains(&length) {
                return Err("invalid length");
            }
            let diameter = path.diameter_um / 1000.;
            let radius = diameter / (2. * PITCH_MM);
            // Nominal extinction area 0.05 mm²/µg times strip mass density.
            let strip = length * diameter;
            let scaled_mass = 0.05 * path.mass_ug;
            // Keep the existing ordinary arithmetic. A subnormal or zero
            // intermediate can lose a representable final depth: multiply
            // by the combined factor in that precision-limited case.
            let depth = if scaled_mass.is_normal() {
                scaled_mass / strip
            } else {
                path.mass_ug * (0.05 / strip)
            };
            if !(depth.is_finite() && depth > 0.) {
                return Err("positive path optical depth is not representable");
            }
            for p in path.points_mm.windows(2) {
                let [x, y] = project(p[0]);
                let [u, v] = project(p[1]);
                let bounds = |a: f64, b: f64| {
                    let clip = |t: f64| t.clamp(0., SIDE as f64) as usize;
                    clip((a.min(b) - radius).floor())..clip((a.max(b) + radius).ceil())
                };
                let xs = bounds(x, u);
                let ys = bounds(y, v);
                if xs.is_empty() || ys.is_empty() {
                    continue;
                }
                budget = budget
                    .checked_sub(xs.len() * ys.len())
                    .ok_or("projection work limit")?;
                let (dx, dy) = (u - x, v - y);
                let norm = dx * dx + dy * dy;
                for j in ys {
                    for i in xs.clone() {
                        let cell = &mut cells[j * SIDE + i];
                        // Union adjacent capsules of the same representative.
                        if cell.last == id + 1 {
                            continue;
                        }
                        let (a, b) = (i as f64 + 0.5 - x, j as f64 + 0.5 - y);
                        let t = if norm > 0. {
                            ((a * dx + b * dy) / norm).clamp(0., 1.)
                        } else {
                            0.
                        };
                        if (a - t * dx).powi(2) + (b - t * dy).powi(2) <= radius * radius {
                            cell.depth[hair as usize] += depth;
                            cell.last = id + 1;
                        }
                    }
                }
            }
        }
        let mut rows = Vec::with_capacity(SIDE * (SIDE + 1));
        for row in cells.as_chunks::<SIDE>().0 {
            let mut total = [0.; 3];
            rows.push(total);
            for cell in row {
                let [b, h] = cell.depth;
                let tau = b + h;
                if !tau.is_finite() || b < 0. || h < 0. {
                    return Err("invalid Q32 optical partition");
                }
                if tau > 0. {
                    let k = -(-tau).exp_m1() / tau;
                    let q = [(SCALE * b * k).floor(), (SCALE * h * k).floor()];
                    // These are exact integer Q32 shares. No fractional
                    // filter roundoff allowance is needed here. Positive
                    // depth remains occupied even if both shares quantize
                    // to zero; only truly empty cells increment gap.
                    if !q.iter().all(|v| (0.0..=SCALE).contains(v)) || q[0] + q[1] > SCALE {
                        return Err("invalid Q32 optical partition");
                    }
                    total[0] += q[0];
                    total[1] += q[1];
                } else {
                    total[2] += SCALE;
                }
                rows.push(total);
            }
        }
        Ok(Self { rows, cosine })
    }

    /// Square box in projected mm relative to crop center. Linear dye and
    /// roughness are nominal [0,1]. Reject cropped footprints.
    pub fn sample(
        &self,
        offset_mm: [f64; 2],
        width_mm: f64,
        dye: [f64; 3],
        roughness: f64,
    ) -> Result<Response, &'static str> {
        if !(PITCH_MM..=SIDE as f64 * PITCH_MM).contains(&width_mm)
            || !dye
                .into_iter()
                .chain([roughness])
                .all(|v| (0.0..=1.).contains(&v))
        {
            return Err("invalid footprint or finish");
        }
        let width = width_mm / PITCH_MM;
        // Permit roundoff when constructing the centers of boundary cells.
        let max = SIDE as f64 - width;
        let origin = offset_mm.map(|v| v / PITCH_MM + max / 2.);
        let eps = 4. * f64::EPSILON * SIDE as f64;
        if !origin.iter().all(|v| (-eps..=max + eps).contains(v)) {
            return Err("outside crop");
        }
        let [x, y] = origin.map(|v| v.clamp(0., max));
        let mut mean = [0.; 3];
        for j in y.floor() as usize..((y + width).ceil() as usize).min(SIDE) {
            let height = (y + width).min(j as f64 + 1.) - y.max(j as f64);
            let row = &self.rows[j * (SIDE + 1)..][..=SIDE];
            for (i, value) in mean.iter_mut().enumerate() {
                let prefix = |u: f64| {
                    let k = (u as usize).min(SIDE - 1);
                    row[k][i] + (u - k as f64).min(1.) * (row[k + 1][i] - row[k][i])
                };
                *value += height * (prefix(x + width) - prefix(x)) / (SCALE * width * width);
            }
        }
        let [body, hair, gap, transmission] = bounded_partition(mean)?;
        let t = ((width_mm - 0.02) / 0.18).clamp(0., 1.);
        let far = bounded_unit(t * t * (3. - 2. * t))?;
        let sheen = bounded_unit((1. - self.cosine).powi(3) * (1. - roughness))?;
        let mut primary = [0.; 3];
        let mut geometry = [0.; 3];
        let mut fuzz = [0.; 3];
        let mut absorbed = [0.; 3];
        for i in 0..3 {
            let v = dye[i];
            primary[i] = bounded_unit(body * v)?;
            let reflected = bounded_unit(hair * bounded_unit(v + (1. - v) * sheen)?)?;
            // Both LOD representations share this exact hair interception.
            geometry[i] = bounded_unit(reflected * (1. - far))?;
            fuzz[i] = bounded_unit(reflected * far)?;
            absorbed[i] = bounded_unit(body * (1. - v) + hair * (1. - v) * (1. - sheen))?;
            let reflection = primary[i] + geometry[i] + fuzz[i];
            if reflection > 1. + PARTITION_ROUNDOFF {
                return Err("invalid optical partition");
            }
            if reflection > 1. {
                // Only a saturated roundoff overshoot can reach here. Keep
                // the same hair split and remove at most rounding residue
                // from its last components, never renormalize a real error.
                geometry[i] = geometry[i].min(1. - primary[i]);
                fuzz[i] = fuzz[i].min((1. - (primary[i] + geometry[i])).max(0.));
            }
            let reflection = primary[i] + geometry[i] + fuzz[i];
            if !(0.0..=1.).contains(&reflection)
                || (reflection + transmission + absorbed[i] - 1.).abs() > PARTITION_ROUNDOFF
            {
                return Err("invalid optical partition");
            }
        }
        Ok(Response {
            source: Origin::Derived,
            gap,
            primary,
            geometry,
            fuzz,
            transmission,
            absorbed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundoff_partition_is_tiny_and_material_failures_refuse() {
        const { assert!(PARTITION_ROUNDOFF < 1. / SCALE) };
        let ordinary = [0.2, 0.3, 0.4];
        assert_eq!(
            bounded_partition(ordinary).unwrap(),
            [0.2, 0.3, 0.4, 1. - 0.2 - 0.3]
        );
        let over = bounded_partition([1. + PARTITION_ROUNDOFF / 4., 0., 0.]).unwrap();
        assert_eq!(over, [1., 0., 0., 0.]);
        let [b, h, g, t] = bounded_partition([0.4, 0.4, 0.2 + PARTITION_ROUNDOFF / 4.]).unwrap();
        assert!((0.0..=1.).contains(&b) && (0.0..=1.).contains(&h));
        assert!((0.0..=t).contains(&g) && t <= 1.);
        assert!((b + h + t - 1.).abs() <= PARTITION_ROUNDOFF);
        for bad in [
            [0.6, 0.5, 0.],
            [0.2, 0.3, 0.6],
            [-1e-6, 0.5, 0.4],
            [1. + 1e-6, 0., 0.],
            [f64::NAN, 0., 0.],
            [f64::INFINITY, 0., 0.],
        ] {
            assert_eq!(
                bounded_partition(bad).unwrap_err(),
                "invalid optical partition"
            );
        }
    }
}
