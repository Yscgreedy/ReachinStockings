//! Synthetic CPU angle probes on the visible yarn of a local stitch program.
//! A colour channel is used as a nominal conditional Beer factor for comparison.
use super::Filament;
use reachin_core::knit_structure::local::LocalSwatch;

#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub view_deg: i32,
    pub transmission: [f64; 3],
    pub reflection: [f64; 3],
    pub residual: [f64; 3],
    /// Reflected lobe under the fixed light. Separate from the view budget.
    pub directional: [f64; 3],
}

#[derive(Debug, PartialEq)]
pub struct Diagnostics {
    pub geometric_porosity: f64,
    pub effective_porosity: f64,
    pub thickness_mm: f64,
    /// Normalized axial moment [mean cos(2θ), mean sin(2θ)].
    /// Undefined for a fully open footprint.
    pub orientation: Option<[f64; 2]>,
    pub sweep: Vec<Probe>,
}

/// 30° fixed light in the U-N plane and seven view directions.
/// Coverage is the union of visible capsules with eyelet support applied once.
pub fn diagnose(sample: &LocalSwatch) -> Result<Diagnostics, &'static str> {
    let ray = |degrees: i32| {
        let (s, c) = (degrees as f32).to_radians().sin_cos();
        [s, 0., c]
    };
    let light = ray(30);
    let mut sweep: Vec<_> = (-75..=75)
        .step_by(25)
        .map(|view_deg| Probe {
            view_deg,
            transmission: [0.; 3],
            reflection: [0.; 3],
            residual: [0.; 3],
            directional: [0.; 3],
        })
        .collect();
    let pixels = sample.footprints();
    let area = 1. / pixels.len() as f64;
    let mut orientation = [0.; 2];
    let mut coverage = 0.;
    for hit in pixels.flatten() {
        if hit.coverage == 0. {
            continue;
        }
        let (s, c) = (2. * hit.axis_rad).sin_cos();
        let fraction = hit.coverage * area;
        coverage += fraction;
        orientation[0] += fraction * c;
        orientation[1] += fraction * s;
        for probe in &mut sweep {
            let view = ray(probe.view_deg);
            for (k, beer) in hit.linear_rgb.into_iter().enumerate() {
                // Conditional yarn response. The pixel's uncovered region is
                // accumulated as pure transmission after the sweep.
                let filament = Filament {
                    coverage: 1.,
                    beer_normal: beer as f32,
                    ior: 1.52,
                    roughness: 0.35,
                    spread: 0.08,
                    axis_rad: Some(hit.axis_rad as f32),
                };
                let r = filament.sample(view, light)?;
                probe.transmission[k] += fraction * f64::from(r.view.yarn);
                probe.reflection[k] += fraction * f64::from(r.view.reflected);
                probe.residual[k] += fraction * f64::from(r.view.residual);
                probe.directional[k] +=
                    fraction * f64::from(r.directional.ok_or("missing yarn direction")?);
            }
        }
    }
    let effective_porosity = (1. - coverage).clamp(0., 1.);
    for probe in &mut sweep {
        for t in &mut probe.transmission {
            *t += effective_porosity
        }
    }
    let geometry = sample.geometry();
    Ok(Diagnostics {
        geometric_porosity: 1. - geometry.mips.last().ok_or("missing atlas")?.coverage[0],
        effective_porosity,
        thickness_mm: geometry.size_mm[2],
        orientation: (coverage > 0.).then(|| orientation.map(|v| v / coverage)),
        sweep,
    })
}
