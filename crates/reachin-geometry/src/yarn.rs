//! Small inspection swatches in mm. No full-garment filament meshes.
use glam::DVec3;
use reachin_core::{covered::Bundle, knit};
use std::f64::consts::TAU;

pub mod compression;
pub mod visibility;

pub struct Strand {
    pub layer: usize,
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
    swatch_at(bundle, loop_mm, stretch, path, 0.)
}

fn swatch_at(
    bundle: &Bundle,
    loop_mm: Option<f64>,
    stretch: f64,
    path: Option<&knit::LoopPath>,
    phase_mm: f64,
) -> Result<Vec<Strand>, String> {
    resolved_swatch(bundle, loop_mm, stretch, path, phase_mm, 1)
}

fn resolved_swatch(
    bundle: &Bundle,
    loop_mm: Option<f64>,
    stretch: f64,
    path: Option<&knit::LoopPath>,
    phase_mm: f64,
    refinement: usize,
) -> Result<Vec<Strand>, String> {
    let aspect = path.map_or(1., |p| f64::from(p.aspect));
    let length = loop_mm.unwrap_or(bundle.reference_mm);
    let max_cycles = bundle
        .layers
        .iter()
        .map(|l| length / l.pitch(1.))
        .fold(0.0_f64, f64::max);
    let total_fibers: usize = bundle.layers.iter().map(|l| l.fibers.len()).sum();
    let n = ((max_cycles * 64.).ceil() as usize)
        .max(if loop_mm.is_some() { 384 } else { 16 })
        .saturating_mul(refinement);
    if !(0.75..=2.75).contains(&stretch)
        || !length.is_finite()
        || length <= 0.
        || n > 500000 / (1 + total_fibers)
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
        layer: 0,
        points: spine.iter().map(|p| p.to_array()).collect(),
        radius: bundle.core_radius / (stretch * aspect).sqrt(),
        aspect,
    }];
    for (layer_idx, layer) in bundle.layers.iter().enumerate() {
        // Preserve the historical zero-origin/ACY swatch path. A nonzero
        // visibility origin uses the common reference coordinate, reduced
        // separately per helical cover, before adding each short local arc.
        let phases = if phase_mm == 0. {
            None
        } else {
            Some(
                arc.iter()
                    .map(|a| layer.helical_phase_at(phase_mm, a * scale))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| {
                        "Nonzero swatch phase requires a finite helical cover".to_owned()
                    })?,
            )
        };
        for (fib_idx, &f) in layer.fibers.iter().enumerate() {
            let mut points = Vec::with_capacity(n + 1);
            for i in 0..=n {
                let tangent = if path.is_some() && (i == 0 || i == n) {
                    ((spine[1] - spine[0]) + (spine[n] - spine[n - 1])).normalize()
                } else {
                    (spine[(i + 1).min(n)] - spine[i.saturating_sub(1)]).normalize()
                };
                let normal = DVec3::Z.cross(tangent).normalize();
                let binormal = tangent.cross(normal);
                let [y, z] = if let Some(phases) = &phases {
                    f.offset(phases[i])
                } else {
                    layer.filament_offset_at(fib_idx, f, arc[i] * scale + phase_mm)
                };
                points.push(
                    (spine[i] + (normal * y + binormal * (z * aspect)) / (stretch * aspect).sqrt())
                        .to_array(),
                );
            }
            strands.push(Strand {
                layer: layer_idx + 1,
                points,
                radius: layer.radius_at(f, stretch) / aspect.sqrt(),
                aspect,
            });
        }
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
    use reachin_core::{
        covered::{AcyProcess, DcyProcess, Hand},
        industrial::{Covering, IndustrialSpec},
    };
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
            b.layers[0].sign = hand.sign();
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

    #[test]
    fn split_large_common_phase_preserves_unequal_cover_winding() {
        let s = IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        let mut b = Bundle::from_spec(&s).unwrap();
        b.covering = Covering::DCY;
        let mut outer = b.layers[0].clone();
        b.layers[0].turns_per_m = 900.;
        b.layers[0].sign = -1.;
        outer.turns_per_m = 1800.;
        outer.sign = 1.;
        b.layers.push(outer);
        let large = 2_f64.powi(56);
        assert_ne!(large % b.layers[0].pitch(1.), large % b.layers[1].pitch(1.));
        for origin in [-large, -0.137, 0., 0.137, large] {
            for stretch in [1., 1.5] {
                let strands = swatch_at(&b, None, stretch, None, origin).unwrap();
                let core = &strands[0];
                let mut strand_idx = 1;
                for layer in &b.layers {
                    let pitch = layer.pitch(1.);
                    let reduced = if origin.abs() < 1e6 {
                        origin
                    } else {
                        origin % pitch
                    };
                    for &f in &layer.fibers {
                        let strand = &strands[strand_idx];
                        for (p, c) in strand.points.iter().zip(&core.points) {
                            let local = c[0] / stretch;
                            let [y, z] = f.offset(layer.sign * TAU * (reduced + local) / pitch);
                            assert!((p[1] - y / stretch.sqrt()).abs() < 1e-10);
                            assert!((p[2] - z / stretch.sqrt()).abs() < 1e-10);
                        }
                        let turns: f64 = strand
                            .points
                            .windows(2)
                            .map(|w| {
                                let [a, c] = [w[0], w[1]];
                                (a[1] * c[2] - a[2] * c[1]).atan2(a[1] * c[1] + a[2] * c[2])
                            })
                            .sum::<f64>()
                            / TAU;
                        assert!((turns - layer.sign * b.reference_mm / pitch).abs() < 1e-9);
                        strand_idx += 1;
                    }
                }
            }
        }
    }

    #[test]
    fn dcy_and_acy_swatches_produce_valid_finite_geometry() {
        let mut dcy =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        dcy.scy = None;
        dcy.covering = Covering::DCY;
        dcy.components[1].filaments = 7;
        let mut outer = dcy.components[1].clone();
        outer.filaments = 7;
        dcy.components.push(outer);
        dcy.dcy = Some(DcyProcess {
            draft: 3.0,
            inner_turns_per_m: 1200.0,
            inner_hand: Hand::S,
            outer_turns_per_m: 1200.0,
            outer_hand: Hand::Z,
            reference_mm: 5.0,
            core_kg_m3: 1200.0,
            inner_kg_m3: 1140.0,
            outer_kg_m3: 1140.0,
        });
        let b_dcy = Bundle::from_spec(&dcy).unwrap();
        let strands = swatch(&b_dcy, None, 1.3).unwrap();
        assert_eq!(strands.len(), 1 + 7 + 7);
        assert_eq!(strands[0].layer, 0);
        assert_eq!(strands[1].layer, 1);
        assert_eq!(strands[8].layer, 2);
        assert!(
            strands
                .iter()
                .all(|st| st.rings().flatten().flatten().all(f64::is_finite))
        );

        let mut acy =
            IndustrialSpec::parse(include_str!("../../../docs/industrial-v1.json")).unwrap();
        acy.scy = None;
        acy.covering = Covering::ACY;
        acy.components[1].filaments = 10;
        acy.acy = Some(AcyProcess {
            draft: 2.8,
            nips_per_m: 120.0,
            entangle_factor: 0.6,
            reference_mm: 20.0,
            core_kg_m3: 1200.0,
            cover_kg_m3: 1140.0,
        });
        let b_acy = Bundle::from_spec(&acy).unwrap();
        let strands_acy = swatch(&b_acy, Some(acy.loop_length_mm), 1.5).unwrap();
        assert_eq!(strands_acy.len(), 1 + 10);
        assert!(
            strands_acy
                .iter()
                .all(|st| st.rings().flatten().flatten().all(f64::is_finite))
        );
    }
}
