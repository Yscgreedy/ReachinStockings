//! Displacement-controlled straight and loop coupons. See docs/YARN_COMPRESSION.md.
use super::{
    Strand, resolved_swatch,
    visibility::{Record, Reference},
};
use glam::{DVec2 as P, DVec3 as V};
use reachin_core::{
    covered::{Bundle, directions::Directions},
    strain::Strain,
};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy)]
pub struct Load {
    pub stretch: f64,
    /// Fraction of unloaded stretched envelope thickness removed.
    pub compression: f64,
    /// Relative drive between the cover and core in reference mm.
    pub pull_mm: f64,
    /// Dry stick threshold in reference mm at unit compression.
    pub friction_mm: f64,
}

/// Local axial extension for a unit or non-unit stitch tangent in relaxed U,V.
pub fn axial_extension(s: Strain, t: [f64; 2]) -> Option<f64> {
    if ![s.hoop, s.axial, s.shear, s.area]
        .iter()
        .all(|v| v.is_finite())
        || !(s.hoop > 0. && s.axial > 0. && s.shear.abs() < 1. && s.area > 0.)
    {
        return None;
    }
    let d = P::from_array(t).try_normalize()?;
    let x = d.x * f64::from(s.hoop);
    let y = d.y * f64::from(s.axial);
    let lambda = (x * x + y * y + 2. * x * y * f64::from(s.shear)).sqrt();
    (0.75..=2.75).contains(&lambda).then_some(lambda)
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub width_mm: f64,
    pub thickness_mm: f64,
    pub fill: f64,
    pub overlap_mm: f64,
    pub plate_error_mm: f64,
    pub rearrangement_rms_mm: f64,
    pub volume_mm3: f64,
    pub volume_error: f64,
    pub cover_rms_deg: f64,
    pub slip_mm: f64,
}
/// A solved coupon with immutable strand order, layer IDs and load history.
/// The corresponding visibility masses and phase cannot be invalidated by editing
/// the result through a public field.
///
/// ```compile_fail
/// use reachin_geometry::yarn::compression::Coupon;
/// fn relabel(c: &mut Coupon) {
///     c.strands[0].layer = 3;
/// }
/// ```
pub struct Coupon {
    strands: Vec<Strand>,
    metrics: Metrics,
    masses: Vec<f64>,
    stretch: f64,
    loop_mm: Option<f64>,
}
impl Coupon {
    /// Inspect the solved geometry in core-then-cover order.
    pub fn strands(&self) -> &[Strand] {
        &self.strands
    }

    /// Copy the computed values and slip history without modifying this solve.
    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    pub fn visibility(&self, light: V, view: V, n: usize) -> Option<Record> {
        let mut record =
            // Avoid phase locking base-2 face selection to doubled, 16-face rings.
            Reference::build(&self.strands, &self.masses, self.stretch)?.query_with_base(light, view, n, 7)?;
        record.loop_mm = self.loop_mm;
        record.phase_mm = self.metrics.slip_mm;
        Some(record)
    }
}

fn arc(s: &Strand) -> f64 {
    s.points
        .windows(2)
        .map(|p| V::from_array(p[0]).distance(p[1].into()))
        .sum()
}

// Ellipses become disks after the common area-preserving frame transform.
// The core is pinned. Plate and pair projections alternate in strand order.
fn project(p: &mut [P], r: &[f64], half: f64) -> Option<()> {
    if r.iter().any(|&x| !x.is_finite() || x <= 0. || x >= half) {
        return None;
    }
    for _ in 0..512 {
        let mut worst = 0_f64;
        for i in 1..p.len() {
            let bound = half - r[i];
            worst = worst.max(p[i].y.abs() - bound);
            p[i].y = p[i].y.clamp(-bound, bound);
            for j in 0..i {
                let d = p[i] - p[j];
                let target = r[i] + r[j];
                if d.length_squared() >= target * target {
                    continue;
                }
                let gap = target - d.length();
                worst = worst.max(gap);
                let correction = d.try_normalize()? * gap;
                if j == 0 {
                    p[i] += correction;
                } else {
                    p[i] += correction * 0.5;
                    p[j] -= correction * 0.5;
                }
            }
        }
        if worst < 1e-8 {
            break;
        }
    }
    Some(())
}

/// Advance a displacement history. Pass the last successful metrics.slip_mm
/// back as previous_slip_mm. An error leaves the caller's history untouched.
pub fn solve(
    b: &Bundle,
    loop_mm: Option<f64>,
    load: Load,
    previous_slip_mm: f64,
    refinement: usize,
) -> Result<Coupon, &'static str> {
    let Load {
        stretch,
        compression,
        pull_mm,
        friction_mm,
    } = load;
    if !(0.75..=2.75).contains(&stretch)
        || !(0.0..=0.4).contains(&compression)
        || !(0.0..=1.).contains(&friction_mm)
        || !(1..=4).contains(&refinement)
        || ![pull_mm, previous_slip_mm].iter().all(|x| x.abs() <= 1.)
    {
        return Err("invalid coupon load or resolution");
    }
    let positive_finite = |x: f64| x.is_finite() && x > 0.;
    if !positive_finite(b.core_radius)
        || b.layers.iter().any(|l| !positive_finite(l.filament_radius))
    {
        return Err("invalid bundle radii");
    }
    let dirs = Directions::new(b).ok_or("helical covers required")?;
    let mut masses = vec![1.];
    masses.extend(
        dirs.at(stretch, 0.)
            .ok_or("invalid stretch")?
            .map(|s| s.weight),
    );
    if masses.len() > 65 {
        return Err("contact budget exceeded");
    }
    let stick = friction_mm * compression;
    let slip = previous_slip_mm.clamp(pull_mm - stick, pull_mm + stick);
    let build = |lambda, phase| {
        resolved_swatch(b, loop_mm, lambda, None, phase, refinement).map_err(|_| "invalid swatch")
    };
    let rest = build(1., 0.)?;
    let mut strands = build(stretch, slip)?;
    let n = strands[0].points.len();
    if n * strands.len() > 62500 {
        return Err("visibility budget exceeded");
    }
    let volumes: Vec<_> = rest
        .iter()
        .map(|s| PI * s.radius.powi(2) * arc(s))
        .collect();
    if volumes.iter().any(|&v| !positive_finite(v)) {
        return Err("invalid reference volume");
    }
    let spine: Vec<_> = strands[0]
        .points
        .iter()
        .copied()
        .map(V::from_array)
        .collect();
    let mut basis = Vec::with_capacity(n);
    let mut free = Vec::with_capacity(n);
    let mut envelope = 0_f64;
    for i in 0..n {
        let t = (spine[(i + 1).min(n - 1)] - spine[i.saturating_sub(1)])
            .try_normalize()
            .ok_or("zero chord")?;
        let y = V::Z.cross(t).try_normalize().ok_or("singular frame")?;
        let z = t.cross(y);
        basis.push((y, z));
        let mut row = Vec::with_capacity(strands.len());
        for strand in &strands {
            let d = V::from_array(strand.points[i]) - spine[i];
            let p = P::new(d.dot(y), d.dot(z));
            envelope = envelope.max(p.y.abs() + strand.radius);
            row.push(p);
        }
        free.push(row);
    }
    let aspect = 1. - 0.75 * compression;
    let scale = P::new(1. / aspect.sqrt(), aspect.sqrt());
    let half = envelope * (1. - compression) / scale.y;
    let mut radii: Vec<_> = strands.iter().map(|s| s.radius).collect();
    let mut packed = free.clone();
    // Correct cross-sectional areas for changed strand arc lengths.
    for pass in 0..12 {
        for (i, row) in packed.iter_mut().enumerate() {
            row.copy_from_slice(&free[i]);
            project(row, &radii, half).ok_or("infeasible plate or singular contact")?;
            let (y, z) = basis[i];
            for (s, &p) in strands.iter_mut().zip(row.iter()) {
                let d = p * scale;
                s.points[i] = (spine[i] + d.x * y + d.y * z).to_array();
            }
        }
        let mut delta = 0_f64;
        for ((strand, r), volume) in strands.iter_mut().zip(&mut radii).zip(&volumes) {
            let new = (volume / (PI * arc(strand))).sqrt();
            if !positive_finite(new) {
                return Err("invalid strand radius");
            }
            delta = delta.max((new - *r).abs());
            *r = new;
            strand.radius = new * scale.x;
            strand.aspect = aspect;
        }
        if delta < 1e-8 {
            break;
        }
        if pass == 11 {
            return Err("radius iteration failed");
        }
    }
    let mut m = Metrics {
        slip_mm: slip,
        ..Default::default()
    };
    let area = PI * radii.iter().map(|r| r * r).sum::<f64>();
    for (row, initial) in packed.iter().zip(&free) {
        let (mut lo, mut hi) = (P::splat(f64::INFINITY), P::splat(f64::NEG_INFINITY));
        for (i, &p) in row.iter().enumerate() {
            let r = radii[i];
            lo = lo.min(p - P::splat(r));
            hi = hi.max(p + P::splat(r));
            m.plate_error_mm = m.plate_error_mm.max((p.y.abs() + r - half) * scale.y);
            m.rearrangement_rms_mm += ((p - initial[i]) * scale).length_squared();
            for j in 0..i {
                m.overlap_mm = m.overlap_mm.max(r + radii[j] - p.distance(row[j]));
            }
        }
        let dims = (hi - lo) * scale;
        m.width_mm += dims.x / n as f64;
        m.thickness_mm += dims.y / n as f64;
        m.fill += area / (dims.x * dims.y * n as f64);
    }
    m.rearrangement_rms_mm = (m.rearrangement_rms_mm / (n * (strands.len() - 1)) as f64).sqrt();
    for (i, s) in strands.iter().enumerate() {
        let volume = PI * s.radius * s.radius * s.aspect * arc(s);
        let error = (volume / volumes[i] - 1.).abs();
        if !positive_finite(volume) || !error.is_finite() {
            return Err("invalid strand volume");
        }
        m.volume_error = m.volume_error.max(error);
        m.volume_mm3 += volume;
        if i > 0 {
            for (a, c) in s.points.windows(2).zip(spine.windows(2)) {
                let u = V::from_array(a[1]) - V::from_array(a[0]);
                let t = c[1] - c[0];
                let theta = u.cross(t).length().atan2(u.dot(t).abs()).to_degrees();
                m.cover_rms_deg += theta * theta * masses[i] / (n - 1) as f64;
            }
        }
    }
    m.cover_rms_deg = m.cover_rms_deg.sqrt();
    if ![m.width_mm, m.thickness_mm, m.fill, m.volume_mm3]
        .iter()
        .all(|&v| positive_finite(v))
        || ![
            m.overlap_mm,
            m.plate_error_mm,
            m.rearrangement_rms_mm,
            m.volume_error,
            m.cover_rms_deg,
            m.slip_mm,
        ]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err("nonfinite or degenerate coupon metrics");
    }
    if m.overlap_mm.max(m.plate_error_mm) > 0.0001 || m.volume_error > 1e-9 {
        return Err("residual contact or volume exceeds tolerance");
    }
    Ok(Coupon {
        strands,
        metrics: m,
        masses,
        stretch,
        loop_mm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::industrial::IndustrialSpec;
    fn fixture() -> Bundle {
        let mut spec =
            IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json")).unwrap();
        spec.components[1].filaments = 7;
        Bundle::from_spec(&spec).unwrap()
    }
    const REST: Load = Load {
        stretch: 1.,
        compression: 0.,
        pull_mm: 0.,
        friction_mm: 0.15,
    };
    #[test]
    fn cycle_and_resolution() {
        let b = fixture();
        for length in [None, Some(1.8)] {
            let rest = solve(&b, length, REST, 0., 1).unwrap();
            let load = Load {
                compression: 0.16,
                stretch: 1.3,
                pull_mm: 0.08,
                ..REST
            };
            let loaded = solve(&b, length, load, 0., 1).unwrap();
            let m = loaded.metrics();
            let repeat = solve(&b, length, load, 0., 1).unwrap();
            assert_eq!(m, repeat.metrics());
            assert_eq!(loaded.strands()[1].points, repeat.strands()[1].points);
            assert!((m.slip_mm - 0.056).abs() < 1e-12);
            assert!(
                m.rearrangement_rms_mm > 1e-5 && m.overlap_mm < 1e-6 && m.plate_error_mm < 1e-6
            );
            assert!((m.volume_mm3 - rest.metrics().volume_mm3).abs() < 1e-12);
            let fine = solve(&b, length, load, 0., 2).unwrap().metrics();
            assert!((fine.cover_rms_deg - m.cover_rms_deg).abs() < 0.3);
            assert!((fine.fill - m.fill).abs() < 0.003);
            let release = solve(
                &b,
                length,
                Load {
                    pull_mm: 0.,
                    ..load
                },
                m.slip_mm,
                1,
            )
            .unwrap();
            assert!((release.metrics().slip_mm - 0.024).abs() < 1e-12);
            assert_eq!(
                solve(&b, length, REST, release.metrics().slip_mm, 1)
                    .unwrap()
                    .metrics(),
                rest.metrics()
            );
            let frictionless = solve(
                &b,
                length,
                Load {
                    friction_mm: 0.,
                    ..load
                },
                0.,
                1,
            )
            .unwrap();
            assert_eq!(frictionless.metrics().slip_mm, 0.08);
        }
    }
    #[test]
    fn immutable_snapshot_and_invalid_inputs() {
        let load = Load {
            stretch: 1.3,
            compression: 0.16,
            pull_mm: 0.08,
            ..REST
        };
        let mut b = fixture();
        let coupon = solve(&b, Some(1.8), load, 0., 1).unwrap();
        assert_eq!(coupon.strands().len(), 8);
        assert_eq!(coupon.strands()[0].layer, 0);
        assert!(coupon.strands()[1..].iter().all(|s| s.layer == 1));
        let mut copied = coupon.metrics();
        copied.slip_mm = -0.5;
        let record = coupon.visibility(V::Z, V::Z, 64).unwrap();
        assert_eq!(record.phase_mm, coupon.metrics().slip_mm);
        assert_ne!(record.phase_mm, copied.slip_mm);
        assert_eq!(record.loop_mm, Some(1.8));
        assert_eq!(record.stretch, load.stretch);

        b.core_radius = f64::NAN;
        assert_eq!(
            solve(&b, None, REST, 0., 1).err(),
            Some("invalid bundle radii")
        );
        let mut b = fixture();
        b.layers[0].filament_radius = 0.;
        assert_eq!(
            solve(&b, None, REST, 0., 1).err(),
            Some("invalid bundle radii")
        );

        // Positive finite input radii can still underflow their reference
        // volume; never accept a zero-radius strand or hide a NaN error in max.
        b.layers[0].filament_radius = 1e-200;
        assert_eq!(
            solve(&b, None, REST, 0., 1).err(),
            Some("invalid reference volume")
        );

        let invalid = Strain {
            hoop: 1.,
            axial: 1.5,
            shear: 0.,
            area: f32::INFINITY,
        };
        assert!(axial_extension(invalid, [1., 0.]).is_none());
    }

    #[test]
    fn strain_and_failure() {
        let s = Strain {
            hoop: 1.,
            axial: 1.5,
            shear: 0.2,
            area: 1.469694,
        };
        assert_eq!(axial_extension(s, [0., 3.]), Some(1.5));
        assert_eq!(axial_extension(s, [2., 0.]), Some(1.));
        assert!(axial_extension(s, [1., 1.]).unwrap() > axial_extension(s, [1., -1.]).unwrap());
        assert!(axial_extension(s, [0.; 2]).is_none());
        let b = fixture();
        assert!(solve(&b, None, REST, 0., 0).is_err());
        assert!(solve(&b, None, REST, f64::NAN, 1).is_err());
        assert!(
            solve(
                &b,
                None,
                Load {
                    compression: 0.6,
                    ..REST
                },
                0.,
                1
            )
            .is_err()
        );
        assert!(solve(&b, Some(-1.), REST, 0., 1).is_err());
        assert!(super::super::swatch(&b, None, 1.).is_ok());
    }
}
