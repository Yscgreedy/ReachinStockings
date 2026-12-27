//! Nominal support-conditioned covered-ray mixture, using the #62 filament model.
use super::{Budget, Filament, Response};

/// Industrial SCY/DCY support at most 512 cover filaments plus one core.
pub const MAX_MODES: usize = 513;
// Allow rounding of separately packed f32 coefficients and the three-group
// preview's convex interpolation, not a material gain or renormalization.
const PACKED_SUM_EPS: f64 = 4. * f32::EPSILON as f64;

/// Effective coefficients already contain the conditional support weights.
/// Reflection uses separate incident and view denominators; transmission uses
/// the bounded view-exit proxy. Do not normalize escaped coefficients again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    pub angle: f32,
    pub incident_r: f32,
    pub view_r: f32,
    pub view_t: f32,
}

impl Mode {
    /// GPU uniform row, in the same order as the production WGSL helpers.
    pub fn packed(self) -> [f32; 4] {
        [self.angle, self.incident_r, self.view_r, self.view_t]
    }

    pub fn from_packed([angle, incident_r, view_r, view_t]: [f32; 4]) -> Self {
        Self {
            angle,
            incident_r,
            view_r,
            view_t,
        }
    }
}

/// CPU-only attribution for a component's filament. The nominal prior is not
/// projected hit probability or measured mass. view_mass is the actual
/// pre-escape conditional view allocation, zero for absent total view support.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentMode {
    pub component: usize,
    pub mode: Mode,
    pub nominal_mass: f64,
    pub view_mass: f64,
}

/// Validate existing effective coefficients, including a common possible
/// view allocation for the reflected and transmitted terms. Zero support is
/// valid; an empty mixture is not.
pub fn validate(modes: &[Mode]) -> Result<(), &'static str> {
    if !(1..=MAX_MODES).contains(&modes.len()) {
        return Err("invalid direction group count");
    }
    let (mut incident, mut view) = (0_f64, 0_f64);
    for m in modes {
        if !m.angle.is_finite()
            || ![m.incident_r, m.view_r, m.view_t]
                .into_iter()
                .all(|v| (0.0..=1.).contains(&v))
        {
            return Err("invalid direction group");
        }
        incident += f64::from(m.incident_r);
        view += f64::from(m.view_r.max(m.view_t));
    }
    if incident > 1. + PACKED_SUM_EPS || view > 1. + PACKED_SUM_EPS {
        return Err("invalid support allocation");
    }
    Ok(())
}

/// Validate the explicit CPU view partition before reporting layer energy.
/// Component identity belongs to the caller's industrial recipe.
pub fn validate_components(modes: &[ComponentMode]) -> Result<(), &'static str> {
    if !(1..=MAX_MODES).contains(&modes.len()) {
        return Err("invalid component count");
    }
    let coefficients: Vec<_> = modes.iter().map(|a| a.mode).collect();
    validate(&coefficients)?;
    let (mut nominal, mut view) = (0_f64, 0_f64);
    for a in modes {
        if ![a.nominal_mass, a.view_mass]
            .iter()
            .all(|v| (0.0..=1.).contains(v))
            // The exact f64 allocation may round upward when packed as f32.
            // Permit that representable value, not an absolute gain at tiny q.
            || f64::from(a.mode.view_r.max(a.mode.view_t))
                > a.view_mass.max(f64::from(a.view_mass as f32))
            || (a.view_mass == 0.
                && (a.mode.incident_r != 0. || a.mode.view_r != 0. || a.mode.view_t != 0.))
            || (a.nominal_mass == 0. && a.view_mass != 0.)
        {
            return Err("invalid component allocation");
        }
        nominal += a.nominal_mass;
        view += a.view_mass;
    }
    if (nominal - 1.).abs() > 1e-8 || (view != 0. && (view - 1.).abs() > 1e-8) {
        return Err("invalid component mass sums");
    }
    Ok(())
}

/// axis_rad is the common yarn axis in the coupon plane.
pub fn sample(
    material: Filament,
    modes: &[Mode],
    view: [f32; 3],
    light: [f32; 3],
) -> Result<Response, &'static str> {
    let base = material.axis_rad.ok_or("missing yarn axis")?;
    validate(modes)?;
    if material.ior > 10. {
        return Err("invalid bundle IOR");
    }
    material.sample(view, light)?;
    // The per-mode optical probe is f32, but hundreds of valid modes
    // must not accumulate several ULPs of spurious energy or absorption.
    let (mut through, mut reflected, mut directional) = (0_f64, 0_f64, 0_f64);
    for m in modes {
        let axis = base + m.angle;
        let (y, x) = axis.sin_cos();
        // Bounded path along the cylinder, see docs/BUNDLE_SCATTERING.md.
        let probe = |ray: [f32; 3]| {
            let path = (1. - (x * ray[0] + y * ray[1]).powi(2))
                .max(0.0625)
                .sqrt()
                .recip();
            Filament {
                axis_rad: Some(axis),
                beer_normal: material.beer_normal.powf(path),
                ..material
            }
        };
        let v = probe(view).sample(view, light)?.view;
        let d = probe(light)
            .sample(view, light)?
            .directional
            .ok_or("missing direction")?;
        through += f64::from(m.view_t) * f64::from(v.yarn);
        reflected += f64::from(m.view_r) * f64::from(v.reflected);
        directional += f64::from(m.incident_r) * f64::from(d);
    }
    let coverage = f64::from(material.coverage);
    // The f32 slab and packed coefficients can round upward. Reject larger
    // excess, then cap only that rounding at the covered-energy boundary.
    let roundoff =
        coverage * (4. * PACKED_SUM_EPS) + f64::from(f32::from_bits(1)) * MAX_MODES as f64;
    if ![through, reflected, directional]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.)
        || through + reflected > coverage + roundoff
    {
        return Err("invalid bundle energy");
    }
    let pack_bounded = |v: f64, limit: f64| {
        let q = v.min(limit) as f32;
        if f64::from(q) > limit {
            f32::from_bits(q.to_bits() - 1)
        } else {
            q
        }
    };
    let yarn = pack_bounded(through, coverage);
    let remaining = coverage - f64::from(yarn);
    let reflected = pack_bounded(reflected, remaining);
    let residual = (remaining - f64::from(reflected)) as f32;
    let directional = directional as f32;
    if !directional.is_finite() {
        return Err("invalid directional response");
    }
    Ok(Response {
        view: Budget {
            hole: 1. - material.coverage,
            yarn,
            reflected,
            residual,
        },
        directional: Some(directional),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limiting_cases() {
        let f = Filament::from_v1([121, 66, 0], 1.54, 0.35, 0.048, Some(0.)).unwrap();
        let n = [0., 0., 1.];
        let single = [Mode::from_packed([0., 1., 1., 1.])];
        let a = sample(f, &single, n, n).unwrap();
        assert_eq!(a.directional, f.sample(n, n).unwrap().directional);
        let b = sample(f, &[Mode::from_packed([0., 0.5, 0.5, 0.5]); 2], n, n).unwrap();
        assert_eq!(a.directional, b.directional);
        assert_eq!(a.view.yarn, b.view.yarn);
        let blocked = sample(f, &[Mode::default()], n, n).unwrap();
        assert_eq!(blocked.view.residual, f.coverage);
        assert_eq!(blocked.directional, Some(0.));
        assert_eq!((blocked.view.reflected, blocked.view.yarn), (0., 0.));
        let hole = sample(Filament { coverage: 0., ..f }, &single, n, n).unwrap();
        assert_eq!(hole.view.hole, 1.);
        assert_eq!(hole.directional, Some(0.));
        assert!(sample(f, &[], n, n).is_err());
        assert!(sample(f, &[Mode::from_packed([0., 1., f32::NAN, 1.])], n, n).is_err());
        let g = sample(f, &single, [1., 0., 0.], n).unwrap();
        assert!(g.view.residual.is_finite());
    }

    #[test]
    fn crossed_light_resolves_two_axes_only_when_separated() {
        // Sweeping in the illumination plane can collapse two distinct axes
        // into one peak. Illuminate across the scan instead. For slopes ±a
        // and L=(0,0.5,sqrt(3)/2), each longitudinal center is at
        // sin(view_angle) = ∓0.5 tan(a).
        let material = Filament::from_v1([121, 66, 0], 1.54, 0.35, 0.048, Some(0.)).unwrap();
        let cross = [0., 0.5, 0.75_f32.sqrt()];
        for light_sweep in [false, true] {
            for tilt in [0_f32, 2., 30.] {
                let angle = tilt.to_radians();
                let modes = [-angle, angle].map(|a| Mode::from_packed([a, 0.5, 0.5, 0.5]));
                let curve: Vec<_> = (-178..=178)
                    .map(|i| {
                        let (x, z) = (i as f32 * 0.5).to_radians().sin_cos();
                        let moving = [x, 0., z];
                        let (v, l) = if light_sweep {
                            (cross, moving)
                        } else {
                            (moving, cross)
                        };
                        sample(material, &modes, v, l).unwrap().directional.unwrap()
                    })
                    .collect();
                let max = curve.iter().copied().fold(0_f32, f32::max);
                let peaks: Vec<_> = curve
                    .windows(3)
                    .enumerate()
                    .filter(|(_, p)| p[1] > 0.5 * max && p[1] > p[0] && p[1] >= p[2])
                    .map(|(i, _)| (i as f32 - 177.) * 0.5)
                    .collect();
                eprintln!("bundle cross light_sweep={light_sweep} tilt={tilt} peaks={peaks:?}");
                if tilt < 3. {
                    assert_eq!(peaks, [0.]);
                } else {
                    let center = (0.5 * angle.tan()).asin().to_degrees();
                    assert_eq!(peaks.len(), 2);
                    assert!((peaks[0] + center).abs() < 2. && (peaks[1] - center).abs() < 2.);
                    assert!(curve[178] < 0.1 * max);
                }
            }
        }
    }

    #[test]
    fn independent_support_budgets() {
        let f = Filament::from_v1([121, 66, 0], 1.54, 0.35, 0.048, Some(0.)).unwrap();
        let n = [0., 0., 1.];
        let baseline = sample(f, &[Mode::from_packed([0., 1., 1., 1.])], n, n).unwrap();
        let m = Mode::from_packed([0., 0.25, 0.5, 0.75]);
        let r = sample(f, &[m], n, n).unwrap();
        assert_eq!(r.directional.unwrap(), 0.25 * baseline.directional.unwrap());
        assert_eq!(r.view.reflected, 0.5 * baseline.view.reflected);
        assert_eq!(r.view.yarn, 0.75 * baseline.view.yarn);
        assert!((r.view.hole + r.view.yarn + r.view.reflected + r.view.residual - 1.).abs() < 1e-6);
        // Independent aggregate R/T sums alone are insufficient: these rows
        // have no common normalized view allocation.
        let invalid = [
            Mode::from_packed([0., 0., 1., 0.]),
            Mode::from_packed([0., 0., 0., 1.]),
        ];
        assert!(sample(f, &invalid, n, n).is_err());
        assert!(sample(f, &[Mode::from_packed([0., 0.6, 0., 0.]); 2], n, n).is_err());
    }

    #[test]
    fn explicit_component_partition() {
        let active = ComponentMode {
            component: 0,
            mode: Mode::from_packed([0., 0.3, 0.4, 0.6]),
            nominal_mass: 1.,
            view_mass: 1.,
        };
        assert!(validate_components(&[active]).is_ok());
        assert!(
            validate_components(&[ComponentMode {
                view_mass: 0.,
                ..active
            }])
            .is_err()
        );
        assert!(
            validate_components(&[ComponentMode {
                view_mass: 0.2,
                ..active
            }])
            .is_err()
        );
        assert!(
            validate_components(&[ComponentMode {
                nominal_mass: 0.3,
                ..active
            }])
            .is_err()
        );
        assert!(
            validate_components(&[ComponentMode {
                mode: Mode::default(),
                view_mass: 0.,
                ..active
            }])
            .is_ok()
        );
        let tiny = 1e-10_f64;
        assert!(f64::from(tiny as f32) > tiny);
        let small = ComponentMode {
            component: 0,
            mode: Mode::from_packed([0., 0., 0., tiny as f32]),
            nominal_mass: tiny,
            view_mass: tiny,
        };
        let rest = ComponentMode {
            component: 1,
            mode: Mode::default(),
            nominal_mass: 1. - tiny,
            view_mass: 1. - tiny,
        };
        assert!(validate_components(&[small, rest]).is_ok());
        let gain = ComponentMode {
            mode: Mode::from_packed([0., 0., 0., 1e-7]),
            ..small
        };
        assert!(validate_components(&[gain, rest]).is_err());
        let next = f32::from_bits((tiny as f32).to_bits() + 1);
        let just_above = ComponentMode {
            mode: Mode::from_packed([0., 0., 0., next]),
            ..small
        };
        assert!(validate_components(&[just_above, rest]).is_err());
    }

    #[test]
    fn many_modes_conserve_without_fabricated_energy() {
        let n = [0., 0., 1.];
        let clear = Filament {
            coverage: 1.,
            beer_normal: 1.,
            ior: 1.,
            roughness: 0.35,
            spread: 0.048,
            axis_rad: Some(0.),
        };
        let glass = Filament { ior: 1.54, ..clear };
        let unit_incident = sample(glass, &[Mode::from_packed([0., 1., 0., 0.])], n, n)
            .unwrap()
            .directional
            .unwrap();
        let unit_mixed = sample(glass, &[Mode::from_packed([0., 0.6, 0.3, 0.7])], n, n).unwrap();
        for count in [1, 48, 495, 510, 512, MAX_MODES] {
            let w = 1. / count as f32;
            let transparent = sample(
                clear,
                &vec![Mode::from_packed([0., 0., 0., w]); count],
                n,
                n,
            )
            .unwrap();
            assert!(transparent.view.yarn <= 1.);
            assert!((transparent.view.yarn - 1.).abs() <= f32::EPSILON);
            assert!(transparent.view.residual <= f32::EPSILON);
            assert_eq!(
                (transparent.view.reflected, transparent.directional),
                (0., Some(0.))
            );
            let incident = sample(
                glass,
                &vec![Mode::from_packed([0., w, 0., 0.]); count],
                n,
                n,
            )
            .unwrap();
            assert_eq!(
                (
                    incident.view.yarn,
                    incident.view.reflected,
                    incident.view.residual
                ),
                (0., 0., 1.)
            );
            assert!((incident.directional.unwrap() - unit_incident).abs() <= 2. * f32::EPSILON);
            let mixed = sample(
                glass,
                &vec![Mode::from_packed([0., 0.6 * w, 0.3 * w, 0.7 * w]); count],
                n,
                n,
            )
            .unwrap();
            let b = mixed.view;
            let total = f64::from(b.hole)
                + f64::from(b.yarn)
                + f64::from(b.reflected)
                + f64::from(b.residual);
            assert!((total - 1.).abs() <= f64::from(f32::EPSILON));
            assert!((b.yarn - unit_mixed.view.yarn).abs() <= f32::EPSILON);
            assert!((b.reflected - unit_mixed.view.reflected).abs() <= f32::EPSILON);
            assert!(
                (mixed.directional.unwrap() - unit_mixed.directional.unwrap()).abs()
                    <= f32::EPSILON
            );
            let blocked = sample(glass, &vec![Mode::default(); count], n, n).unwrap();
            assert_eq!(
                (
                    blocked.view.yarn,
                    blocked.view.reflected,
                    blocked.view.residual,
                    blocked.directional
                ),
                (0., 0., 1., Some(0.))
            );
        }
        let oversize = vec![Mode::default(); MAX_MODES + 1];
        assert!(sample(clear, &oversize, n, n).is_err());
        let excess = [Mode::from_packed([0., 0., 0., 0.500_004]); 2];
        assert!(sample(clear, &excess, n, n).is_err());
    }
}
