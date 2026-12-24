//! Small inspection swatches in mm. No full-garment filament meshes.
use glam::DVec3;
use reachin_core::{covered::Bundle, knit};
use std::f64::consts::TAU;

pub struct Strand {
    pub points: Vec<[f64; 3]>,
    pub radius: f64,
    pub aspect: f64,
}

pub fn swatch(bundle: &Bundle, loop_mm: Option<f64>, stretch: f64) -> Result<Vec<Strand>, String> {
    swatch_with_path(bundle, loop_mm, stretch, None)
}

pub fn swatch_with_path(
    bundle: &Bundle,
    loop_mm: Option<f64>,
    stretch: f64,
    path: Option<&knit::LoopPath>,
) -> Result<Vec<Strand>, String> {
    let aspect = path.map_or(1., |p| f64::from(p.aspect));
    let length = loop_mm.unwrap_or(bundle.process.reference_mm);
    let turns = length / bundle.pitch(1.);
    let n = ((turns * 64.).ceil() as usize).max(if loop_mm.is_some() { 384 } else { 16 });
    if !(0.75..=2.75).contains(&stretch)
        || !length.is_finite()
        || length <= 0.
        || n > 500000 / (1 + bundle.fibers.len())
    {
        return Err(
            "Swatch needs positive length, 0.75..2.75 stretch and <= 500000 strand segments".into(),
        );
    }
    let mut spine: Vec<_> = (0..=n)
        .map(|i| {
            if let Some(p) = path {
                DVec3::from_array(p.point(i as f32 / n as f32).map(f64::from))
            } else if loop_mm.is_some() {
                DVec3::from_array(knit::center(i as f32 / n as f32, 1.).map(f64::from))
            } else {
                DVec3::X * (i as f64 / n as f64)
            }
        })
        .collect();
    let mut arc = vec![0.; n + 1];
    for i in 1..=n {
        arc[i] = arc[i - 1] + spine[i].distance(spine[i - 1]);
    }
    let scale = length / arc[n];
    for p in &mut spine {
        *p *= scale * stretch;
    }
    let mut strands = vec![Strand {
        points: spine.iter().map(|p| p.to_array()).collect(),
        radius: bundle.core_radius / (stretch * aspect).sqrt(),
        aspect,
    }];
    for &f in &bundle.fibers {
        let mut points = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let tangent = if path.is_some() && (i == 0 || i == n) {
                ((spine[1] - spine[0]) + (spine[n] - spine[n - 1])).normalize()
            } else {
                (spine[(i + 1).min(n)] - spine[i.saturating_sub(1)]).normalize()
            };
            let normal = DVec3::Z.cross(tangent).normalize();
            let binormal = tangent.cross(normal);
            let [y, z] = f.offset(bundle.phase(arc[i] * scale));
            points.push(
                (spine[i] + (normal * y + binormal * (z * aspect)) / (stretch * aspect).sqrt())
                    .to_array(),
            );
        }
        strands.push(Strand {
            points,
            radius: bundle.radius_at(f, stretch) / aspect.sqrt(),
            aspect,
        });
    }
    Ok(strands)
}

impl Strand {
    // Transport the cross section along the path without resetting its seam.
    pub fn rings(&self) -> impl Iterator<Item = [[f64; 3]; 8]> + '_ {
        let mut normal = DVec3::Z;
        (0..self.points.len()).map(move |i| {
            let point = |j: usize| DVec3::from_array(self.points[j]);
            let tangent = (point((i + 1).min(self.points.len() - 1)) - point(i.saturating_sub(1)))
                .normalize();
            if normal.dot(tangent).abs() > 0.9999 {
                normal = tangent.any_orthonormal_vector();
            }
            if self.aspect != 1. {
                normal = DVec3::Z
                    .cross(tangent)
                    .normalize_or(tangent.any_orthonormal_vector());
            }
            let side = tangent.cross(normal).normalize();
            normal = side.cross(tangent);
            std::array::from_fn(|j| {
                let (s, c) = (TAU * j as f64 / 8.).sin_cos();
                (point(i) + (normal * c + side * (s * self.aspect)) * self.radius).to_array()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::{covered::Hand, industrial::IndustrialSpec};
    #[test]
    fn tension_loop_section_and_feed() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/tension-v1.json")).unwrap();
        let b = Bundle::from_spec(&s).unwrap();
        let path = knit::loop_path(1.5, 0.9);
        let swatch = swatch_with_path(&b, Some(s.loop_length_mm), 1.5, Some(&path)).unwrap();
        let core = &swatch[0];
        let length: f64 = core
            .points
            .windows(2)
            .map(|p| DVec3::from_array(p[0]).distance(p[1].into()))
            .sum();
        assert!((length - 1.5 * s.loop_length_mm).abs() < 1e-8);
        assert!(core.aspect < 1.);
        assert!((core.radius.powi(2) * core.aspect - b.core_radius.powi(2) / 1.5).abs() < 1e-9);
        assert!(core.rings().flatten().flatten().all(f64::is_finite));
    }
    #[test]
    fn scy_pitch_hand_and_seam() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        let mut b = Bundle::from_spec(&s).unwrap();
        for hand in [Hand::S, Hand::Z] {
            b.process.hand = hand;
            for stretch in [1., 1.5] {
                let strands = swatch(&b, None, stretch).unwrap();
                assert_eq!(strands.len(), 25);
                let p = &strands[1].points;
                let total: f64 = p
                    .windows(2)
                    .map(|w| {
                        let [a, c] = [w[0], w[1]];
                        (a[1] * c[2] - a[2] * c[1]).atan2(a[1] * c[1] + a[2] * c[2])
                    })
                    .sum();
                assert!((total / TAU - 9. * b.process.sign()).abs() < 1e-8);
                let last = p.last().unwrap();
                assert!((last[0] - 9. * b.pitch(stretch)).abs() < 1e-10);
                assert!((last[1] - p[0][1]).abs() + (last[2] - p[0][2]).abs() < 1e-10);
                let loops = swatch(&b, Some(s.loop_length_mm), stretch).unwrap();
                let arc: f64 = loops[0]
                    .points
                    .windows(2)
                    .map(|w| DVec3::from_array(w[0]).distance(DVec3::from_array(w[1])))
                    .sum();
                assert!((arc - s.loop_length_mm * stretch).abs() < 1e-8);
            }
        }
    }
}
