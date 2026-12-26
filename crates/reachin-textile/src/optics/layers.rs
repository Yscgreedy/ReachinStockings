//! RGB layer decomposition of the #146 reference, before host appearance compositing.
use super::{
    Filament,
    bundle::{self, ComponentMode, Mode},
};
use reachin_core::{Recipe, covered::Bundle, industrial::Covering};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Contribution {
    pub through: [f32; 3],
    pub reflected: [f32; 3],
    pub residual: [f32; 3],
    pub directional: [f32; 3],
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Response {
    pub hole: f32,
    /// Named component contributions only.
    pub layers: [Contribution; 3],
    /// Fixed nominal prior, not visible allocation or measured mass.
    pub nominal_mass: [f64; 3],
    /// Conditional view support before escape; sums to one or zero.
    pub view_mass: [f64; 3],
    /// Covered residual without attributable view support (all S_V == 0).
    /// Included in covered.residual, but in no named layer.
    pub unassigned_residual: [f32; 3],
    pub covered: Contribution,
}

impl Response {
    pub fn transmission(&self) -> [f32; 3] {
        self.covered.through.map(|x| x + self.hole)
    }
}

/// Aggregate modeled core diameter and mean cover-filament diameters in stretched mm.
/// None requests the legacy path (plain yarn or missing process geometry).
pub fn chords(recipe: &Recipe, stretch: f64) -> Option<[f32; 3]> {
    if !(0.75..=2.75).contains(&stretch) || recipe.industrial.covering == Covering::Plain {
        return None;
    }
    let b = Bundle::from_spec(&recipe.industrial)?;
    let mut out = [0.; 3];
    out[0] = (2. * b.core_radius / stretch.sqrt()) as f32;
    for (i, l) in b.layers.iter().enumerate() {
        out[i + 1] = (2.
            * l.fibers
                .iter()
                .map(|&f| l.radius_at(f, stretch))
                .sum::<f64>()
            / l.fibers.len() as f64) as f32;
    }
    Some(out)
}

/// Full modeled direction list: one aggregate core plus at most 512 cover
/// filaments (the covered-yarn process bounds in reachin-core::covered).
/// Caller-grouped rows may also be used, within this same absolute bound.
pub const MAX_LAYER_MODES: usize = 513;
const ENERGY_TOLERANCE: f64 = 1e-6;

// Keep the inherited f32 unit probe and response representation, but
// evaluate effective coefficients and accumulate every layer in f64.
const PROBE_ROUNDING_REL: f64 = 4. * f32::EPSILON as f64;
const INCIDENT_SUM_ROUNDING: f64 = f32::EPSILON as f64;

/// Reconcile only a bounded floating-point overrun at the boundary of a
/// known budget. Preserve transmission first, then reflection; never inflate
/// either fraction or move excess between atoms/layers. Genuine over-budget
/// inputs (>roundoff) fail instead of being masked by a clamp.
fn rounded_partition(
    budget: f64,
    through: f64,
    reflected: f64,
    roundoff: f64,
) -> Result<[f64; 3], String> {
    if [budget, through, reflected, roundoff]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.)
        || through + reflected > budget + roundoff
    {
        return Err("invalid rounded energy partition".into());
    }
    let through = through.min(budget);
    let remaining = budget - through;
    let reflected = reflected.min(remaining);
    Ok([through, reflected, remaining - reflected])
}

/// Coefficients use f32 storage, while support mass is f64. Permit only
/// upward round-to-nearest of the actual allocation, then represent it by
/// the exact bound. Do not accept a fixed absolute excess on a tiny atom.
fn view_coefficient(value: f32, mass: f64) -> Result<f64, String> {
    let value = f64::from(value);
    if !value.is_finite() || value < 0. || value > mass.max(f64::from(mass as f32)) {
        return Err("view coefficient exceeds component support".into());
    }
    Ok(value.min(mass))
}
#[derive(Clone, Copy, Default)]
struct WideContribution {
    through: [f64; 3],
    reflected: [f64; 3],
    residual: [f64; 3],
    directional: [f64; 3],
}

impl WideContribution {
    fn add_channel(
        &mut self,
        k: usize,
        atom: ComponentMode,
        q: super::Response,
        coverage: f32,
    ) -> Result<(), String> {
        let c = f64::from(coverage);
        let v = [q.view.yarn, q.view.reflected, q.view.residual];
        let directional = q.directional.ok_or("missing axis")?;
        if q.view.hole != 1. - coverage
            || v.iter().any(|v| !(0. ..=1.).contains(v))
            || (v.iter().map(|&v| f64::from(v)).sum::<f64>() - c).abs() > ENERGY_TOLERANCE
            || !directional.is_finite()
            || directional < 0.
        {
            return Err("invalid unit-mode energy or directional response".into());
        }
        // The unweighted inherited f32 filament budget may be a few
        // representational bits above coverage. Bound this correction by
        // 4*EPS32*coverage + four smallest f32 subnormals, not a broad
        // layer-level tolerance. The later atom computation uses f64.
        let [unit_t, unit_r, _] = rounded_partition(
            c,
            f64::from(v[0]),
            f64::from(v[1]),
            PROBE_ROUNDING_REL * c + 4. * f64::from(f32::from_bits(1)),
        )?;
        let view_t = view_coefficient(atom.mode.view_t, atom.view_mass)?;
        let view_r = view_coefficient(atom.mode.view_r, atom.view_mass)?;
        let budget = c * atom.view_mass;
        let [through, reflected, residual] = rounded_partition(
            budget,
            unit_t * view_t,
            unit_r * view_r,
            8. * f64::EPSILON * budget,
        )?;
        // The support-conditioned coefficients already contain mass. The
        // incident role is not a view fraction and must not be multiplied
        // by view_mass or placed in the RGB energy partition.
        self.through[k] += through;
        self.reflected[k] += reflected;
        self.residual[k] += residual;
        self.directional[k] += f64::from(atom.mode.incident_r) * f64::from(directional);
        Ok(())
    }

    fn add_layer(&mut self, layer: Self) {
        for k in 0..3 {
            self.through[k] += layer.through[k];
            self.reflected[k] += layer.reflected[k];
            self.residual[k] += layer.residual[k];
            self.directional[k] += layer.directional[k];
        }
    }

    fn finish(self, expected: f64) -> Result<Contribution, String> {
        let out = Contribution {
            through: self.through.map(|v| v as f32),
            reflected: self.reflected.map(|v| v as f32),
            residual: self.residual.map(|v| v as f32),
            directional: self.directional.map(|v| v as f32),
        };
        for k in 0..3 {
            let wide = [self.through[k], self.reflected[k], self.residual[k]];
            let rounded = [out.through[k], out.reflected[k], out.residual[k]];
            // No artificial energy clamp or directional normalization: reject
            // invalid partitions, and check the actual public f32 fields too.
            if wide.iter().any(|v| !v.is_finite() || *v < 0.)
                || (wide.iter().sum::<f64>() - expected).abs() > ENERGY_TOLERANCE
                || rounded.iter().any(|v| !(0. ..=1.).contains(v))
                || (rounded.iter().map(|&v| f64::from(v)).sum::<f64>() - expected).abs()
                    > ENERGY_TOLERANCE
                || !out.directional[k].is_finite()
                || out.directional[k] < 0.
            {
                return Err("invalid layer energy partition".into());
            }
        }
        Ok(out)
    }
}

/// Optional CPU component decomposition of support-conditioned Mode rows.
/// The coefficients already include support weights. Layer residual belongs
/// to the actual view allocation, not the nominal prior or surviving R/T.
pub fn sample(
    recipe: &Recipe,
    shared: Filament,
    stretch: f64,
    modes: &[ComponentMode],
    view: [f32; 3],
    light: [f32; 3],
) -> Result<Response, String> {
    recipe.validate_industrial()?;
    let chord = chords(recipe, stretch).ok_or("no component chord, use shared optics")?;
    if modes.is_empty() || modes.len() > MAX_LAYER_MODES {
        return Err("invalid layer mode count".into());
    }
    let axis = shared.axis_rad.ok_or("missing yarn axis")?;
    shared.sample(view, light)?;
    if shared.ior > 10. {
        return Err("invalid bundle IOR".into());
    }
    bundle::validate_components(modes)?;
    // The aggregate incident coefficient is independent of view support.
    // Only f32 representation drift of a normalized incident allocation
    // is permitted, not the larger shared probe's diagnostic tolerance.
    let incident = modes
        .iter()
        .map(|a| f64::from(a.mode.incident_r))
        .sum::<f64>();
    if incident > 1. + INCIDENT_SUM_ROUNDING {
        return Err("invalid incident allocation".into());
    }
    let mut out = Response {
        hole: 1. - shared.coverage,
        ..Default::default()
    };
    for a in modes {
        if a.component >= recipe.industrial.components.len()
            || a.component >= out.layers.len()
            || !(axis + a.mode.angle).is_finite()
        {
            return Err("invalid layer or direction group".into());
        }
        view_coefficient(a.mode.view_r, a.view_mass)?;
        view_coefficient(a.mode.view_t, a.view_mass)?;
        out.nominal_mass[a.component] += a.nominal_mass;
        out.view_mass[a.component] += a.view_mass;
    }
    let mut layers = [WideContribution::default(); 3];
    for &atom in modes {
        let i = atom.component;
        let e = recipe.layer_optics.iter().find(|e| e.component == i);
        let unit = Mode {
            angle: atom.mode.angle,
            incident_r: 1.,
            view_r: 1.,
            view_t: 1.,
        };
        for k in 0..3 {
            let beer = e
                .and_then(|x| x.absorption_per_mm)
                .map_or(shared.beer_normal, |a| (-a[k] * chord[i]).exp());
            let f = Filament {
                ior: e.and_then(|x| x.ior).unwrap_or(shared.ior),
                roughness: e.and_then(|x| x.roughness).unwrap_or(shared.roughness),
                beer_normal: beer * e.and_then(|x| x.color_linear).map_or(1., |rgb| rgb[k]),
                ..shared
            };
            let q = bundle::sample(f, &[unit], view, light)?;
            layers[i].add_channel(k, atom, q, shared.coverage)?;
        }
    }
    let mut covered = WideContribution::default();
    for i in 0..3 {
        out.layers[i] = layers[i].finish(f64::from(shared.coverage) * out.view_mass[i])?;
        covered.add_layer(layers[i]);
    }
    // No positive view allocation exists when S_V == 0. Do not invent
    // a layer from the nominal prior; explicitly keep the covered remainder.
    if out.view_mass.iter().all(|&m| m == 0.) {
        out.unassigned_residual = [shared.coverage; 3];
        covered.residual = covered.residual.map(|v| v + f64::from(shared.coverage));
    }
    out.covered = covered.finish(f64::from(shared.coverage))?;
    if out.transmission().iter().any(|v| !(0. ..=1.).contains(v))
        || (0..3).any(|k| {
            let energy = [
                out.hole,
                out.covered.through[k],
                out.covered.reflected[k],
                out.covered.residual[k],
            ];
            (energy.iter().map(|&v| f64::from(v)).sum::<f64>() - 1.).abs() > ENERGY_TOLERANCE
        })
    {
        return Err("invalid combined RGB energy partition".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::{
        covered::{DcyProcess, Hand},
        industrial::IndustrialSpec,
        layer_optics::{LayerOptics, Source},
    };

    const NORMAL: [f32; 3] = [0., 0., 1.];

    fn scy() -> Recipe {
        Recipe {
            industrial: IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json"))
                .unwrap(),
            ..Recipe::default()
        }
    }

    fn dcy() -> Recipe {
        let mut recipe = scy();
        let s = &mut recipe.industrial;
        let p = s.scy.take().unwrap();
        s.covering = Covering::DCY;
        s.components[1].filaments = 7;
        s.components[1].linear_density = 8.;
        s.components.push(s.components[1].clone());
        s.components[2].linear_density = 12.;
        s.dcy = Some(DcyProcess {
            draft: p.draft,
            inner_turns_per_m: 900.,
            inner_hand: Hand::S,
            outer_turns_per_m: 1800.,
            outer_hand: Hand::Z,
            reference_mm: p.reference_mm,
            core_kg_m3: p.core_kg_m3,
            inner_kg_m3: p.cover_kg_m3,
            outer_kg_m3: p.cover_kg_m3,
        });
        recipe
    }

    fn transparent(coverage: f32) -> Filament {
        Filament {
            coverage,
            beer_normal: 1.,
            ior: 1.,
            roughness: 0.35,
            spread: 0.048,
            axis_rad: Some(0.),
        }
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < ENERGY_TOLERANCE, "{a} != {b}");
    }

    fn energy(c: Contribution, k: usize) -> f64 {
        f64::from(c.through[k]) + f64::from(c.reflected[k]) + f64::from(c.residual[k])
    }

    fn atom(component: usize, nominal_mass: f64, view_mass: f64, mode: [f32; 4]) -> ComponentMode {
        ComponentMode {
            component,
            nominal_mass,
            view_mass,
            mode: Mode::from_packed(mode),
        }
    }

    fn clear(component: usize, mass: f64) -> ComponentMode {
        atom(
            component,
            mass,
            mass,
            [0., mass as f32, mass as f32, mass as f32],
        )
    }

    fn assert_partition(out: Response, coverage: f32, nominal: [f64; 3], support: [f64; 3]) {
        assert_eq!(out.hole, 1. - coverage);
        let zero_support = support.iter().all(|&q| q == 0.);
        let expected_unassigned = if zero_support { coverage } else { 0. };
        assert_eq!(out.unassigned_residual, [expected_unassigned; 3]);
        for i in 0..3 {
            close(out.nominal_mass[i], nominal[i]);
            close(out.view_mass[i], support[i]);
        }
        let fractions = |c: Contribution| {
            c.through
                .into_iter()
                .chain(c.reflected)
                .chain(c.residual)
                .all(|v| (0. ..=1.).contains(&v))
        };
        assert!(fractions(out.covered));
        assert!(out.transmission().iter().all(|v| (0. ..=1.).contains(v)));
        for k in 0..3 {
            close(f64::from(out.hole) + energy(out.covered, k), 1.);
            close(energy(out.covered, k), f64::from(coverage));
            for (layer, mass) in out.layers.into_iter().zip(support) {
                assert!(fractions(layer));
                close(energy(layer, k), f64::from(coverage) * mass);
                assert!(layer.directional[k].is_finite() && layer.directional[k] >= 0.);
            }
            for total in [
                (out.covered.through[k], out.layers.map(|c| c.through[k]), 0.),
                (
                    out.covered.reflected[k],
                    out.layers.map(|c| c.reflected[k]),
                    0.,
                ),
                (
                    out.covered.residual[k],
                    out.layers.map(|c| c.residual[k]),
                    f64::from(out.unassigned_residual[k]),
                ),
                (
                    out.covered.directional[k],
                    out.layers.map(|c| c.directional[k]),
                    0.,
                ),
            ] {
                close(
                    f64::from(total.0),
                    total.1.iter().map(|&v| f64::from(v)).sum::<f64>() + total.2,
                );
            }
        }
    }

    #[test]
    fn many_transparent_modes_do_not_inflate_or_lose_rgb_energy() {
        let mut recipe = scy();
        recipe.industrial.components[1].filaments = 512;
        // 48, 495 and 513 each exposed a prior f32 summation defect.
        for n in [1, 48, 495, 512, MAX_LAYER_MODES] {
            let modes = vec![clear(1, 1. / n as f64); n];
            let out = sample(&recipe, transparent(1.), 1., &modes, NORMAL, NORMAL).unwrap();
            assert_eq!(out.transmission(), [1.; 3], "{n}");
            assert_eq!(out.covered.through, [1.; 3], "{n}");
            assert_eq!(out.covered.reflected, [0.; 3]);
            assert_eq!(out.covered.residual, [0.; 3]);
            assert_eq!(out.layers[0], Contribution::default());
            assert_eq!(out.layers[2], Contribution::default());
            assert_partition(out, 1., [0., 1., 0.], [0., 1., 0.]);
        }
    }

    #[test]
    fn rejects_row_count_and_invalid_inputs_before_layer_accumulation() {
        let recipe = scy();
        let f = transparent(1.);
        let run = |modes: &[ComponentMode]| sample(&recipe, f, 1., modes, NORMAL, NORMAL);
        assert!(run(&[]).is_err());
        assert!(
            run(&vec![
                clear(1, 1. / (MAX_LAYER_MODES + 1) as f64);
                MAX_LAYER_MODES + 1
            ])
            .is_err()
        );
        let empty = atom(1, 0., 0., [0.; 4]);
        for bad in [
            ComponentMode {
                component: 2,
                ..empty
            },
            ComponentMode {
                nominal_mass: f64::NAN,
                ..empty
            },
            ComponentMode {
                nominal_mass: -0.1,
                ..empty
            },
            ComponentMode {
                view_mass: f64::INFINITY,
                ..empty
            },
            atom(1, 0., 0., [f32::NAN, 0., 0., 0.]),
            atom(1, 0., 0., [0., f32::NAN, 0., 0.]),
            atom(1, 0., 0., [0., 0., 0., -0.1]),
            atom(1, 0., 0., [0., 0., f32::INFINITY, 0.]),
        ] {
            // Invalid zero-allocation rows still fail validation.
            assert!(run(&[clear(0, 1.), bad]).is_err(), "{bad:?}");
        }
        assert!(run(&[clear(1, 0.98)]).is_err());
        assert!(run(&[atom(1, 1., 0.98, [0.; 4])]).is_err());
        assert!(run(&[atom(1, 1., 0., [0., 0.1, 0., 0.])]).is_err());
        assert!(
            run(&[
                atom(0, 0.5, 0.5, [0., 0.500001, 0., 0.]),
                atom(1, 0.5, 0.5, [0., 0.5, 0., 0.]),
            ])
            .is_err()
        );
        let bad_angle = Filament {
            axis_rad: Some(f32::MAX),
            ..f
        };
        assert!(
            sample(
                &recipe,
                bad_angle,
                1.,
                &[atom(1, 1., 1., [f32::MAX, 1., 1., 1.])],
                NORMAL,
                NORMAL
            )
            .is_err()
        );
        assert!(
            sample(
                &recipe,
                Filament {
                    axis_rad: None,
                    ..f
                },
                1.,
                &[clear(1, 1.)],
                NORMAL,
                NORMAL
            )
            .is_err()
        );
        assert!(
            sample(
                &recipe,
                Filament { ior: 10.1, ..f },
                1.,
                &[clear(1, 1.)],
                NORMAL,
                NORMAL
            )
            .is_err()
        );
    }

    #[test]
    fn preserves_supported_component_mass_under_tint_absorption_and_occlusion() {
        let mut recipe = dcy();
        recipe.layer_optics.push(LayerOptics {
            component: 1,
            material: recipe.industrial.components[1].material.clone(),
            source: Source::Example,
            ior: None,
            roughness: None,
            absorption_per_mm: Some([0., 2., 4.]),
            color_linear: Some([1., 0.5, 0.25]),
        });
        let c = 0.67;
        // The nominal prior differs from the covered view allocations.
        let nominal = [0.4, 0.2, 0.4];
        let support = [0.2, 0.3, 0.5];
        let modes = [
            atom(0, nominal[0], support[0], [0., 0.2, 0.2, 0.2]),
            atom(1, nominal[1], support[1], [0., 0.6, 0.24, 0.15]),
            atom(2, nominal[2], support[2], [0.; 4]),
        ];
        let out = sample(&recipe, transparent(c), 1., &modes, NORMAL, NORMAL).unwrap();
        assert_partition(out, c, nominal, support);
        assert!(
            out.layers[1].through[0] > out.layers[1].through[1]
                && out.layers[1].through[1] > out.layers[1].through[2]
        );
        close(
            f64::from(out.layers[0].through[0]),
            f64::from(c) * support[0],
        );
        // 0.15 is already the effective T coefficient: never multiply by qV again.
        close(f64::from(out.layers[1].through[0]), f64::from(c) * 0.15);
        assert_eq!(out.layers[2].through, [0.; 3]);
        assert_eq!(out.layers[2].reflected, [0.; 3]);
        for k in 0..3 {
            close(
                f64::from(out.layers[2].residual[k]),
                f64::from(c) * support[2],
            );
        }
        // Zero escape is not zero view support. Keep allocated residuals.
        let blocked = sample(
            &recipe,
            transparent(c),
            1.,
            &modes.map(|a| ComponentMode {
                mode: Mode::default(),
                ..a
            }),
            NORMAL,
            NORMAL,
        )
        .unwrap();
        assert_eq!(blocked.transmission(), [1. - c; 3]);
        assert_eq!(blocked.covered.directional, [0.; 3]);
        assert_partition(blocked, c, nominal, support);
    }

    #[test]
    fn inherited_small_group_probe_and_directional_density_remain_separate() {
        let recipe = dcy();
        let f = Filament {
            ior: 1.54,
            beer_normal: 0.61,
            coverage: 0.8,
            roughness: 0.02,
            spread: 0.,
            ..transparent(0.8)
        };
        let m = [
            atom(0, 0.2, 0.25, [0., 0.9, 0.15, 0.25]),
            atom(1, 0.4, 0.25, [0., 0.03, 0.17, 0.125]),
            atom(2, 0.4, 0.5, [0., 0., 0., 0.]),
        ];
        let out = sample(&recipe, f, 1., &m, NORMAL, NORMAL).unwrap();
        assert_partition(out, f.coverage, [0.2, 0.4, 0.4], [0.25, 0.25, 0.5]);
        let inherited = bundle::sample(f, &m.map(|a| a.mode), NORMAL, NORMAL).unwrap();
        close(
            f64::from(out.covered.through[0]),
            f64::from(inherited.view.yarn),
        );
        close(
            f64::from(out.covered.reflected[1]),
            f64::from(inherited.view.reflected),
        );
        close(
            f64::from(out.covered.residual[2]),
            f64::from(inherited.view.residual),
        );
        close(
            f64::from(out.covered.directional[0]),
            f64::from(inherited.directional.unwrap()),
        );
        assert!(out.layers[0].directional[0] > out.layers[1].directional[0]);
        let glossy = sample(
            &recipe,
            Filament {
                ior: 10.,
                beer_normal: 1.,
                coverage: 1.,
                ..f
            },
            1.,
            &[clear(0, 1.)],
            NORMAL,
            NORMAL,
        )
        .unwrap();
        assert!(glossy.covered.directional[0] > 1.);
        assert_partition(glossy, 1., [1., 0., 0.], [1., 0., 0.]);
    }

    #[test]
    fn no_view_support_has_unassigned_covered_residual_not_fabricated_layer_mass() {
        let mut recipe = dcy();
        recipe.layer_optics.push(LayerOptics {
            component: 1,
            material: recipe.industrial.components[1].material.clone(),
            source: Source::Example,
            ior: Some(1.6),
            roughness: Some(0.7),
            absorption_per_mm: Some([1., 2., 3.]),
            color_linear: Some([1., 0.5, 0.]),
        });
        let nominal = [0.3, 0.2, 0.5];
        let modes = std::array::from_fn::<_, 3, _>(|i| atom(i, nominal[i], 0., [0.; 4]));
        for c in [0., 0.67, 1.] {
            let out = sample(&recipe, transparent(c), 1., &modes, NORMAL, NORMAL).unwrap();
            assert_partition(out, c, nominal, [0.; 3]);
            assert_eq!(out.layers, [Contribution::default(); 3]);
            assert_eq!(out.covered.through, [0.; 3]);
            assert_eq!(out.covered.reflected, [0.; 3]);
            assert_eq!(out.covered.directional, [0.; 3]);
            assert_eq!(out.transmission(), [1. - c; 3]);
        }
        // Light support zero and view support positive: transmission and
        // residual are defined, reflection roles and directional stay zero.
        let c = 0.8;
        let view = [
            atom(0, 0.3, 0.25, [0., 0., 0., 0.25]),
            atom(1, 0.2, 0.75, [0., 0., 0., 0.25]),
            atom(2, 0.5, 0., [0.; 4]),
        ];
        let out = sample(&dcy(), transparent(c), 1., &view, NORMAL, NORMAL).unwrap();
        assert_partition(out, c, nominal, [0.25, 0.75, 0.]);
        assert_eq!(out.covered.reflected, [0.; 3]);
        assert_eq!(out.covered.directional, [0.; 3]);
        close(f64::from(out.covered.through[0]), 0.5 * f64::from(c));
    }

    #[test]
    fn effective_roles_are_independently_applied_without_view_mass_reweighting() {
        let recipe = scy();
        let f = Filament {
            coverage: 0.87,
            ior: 1.5,
            beer_normal: 0.71,
            ..transparent(0.87)
        };
        let m = [
            atom(0, 0.9, 0.25, [0.3, 0.7, 0.15, 0.25]),
            atom(1, 0.1, 0.75, [-0.4, 0.2, 0.1, 0.5]),
        ];
        let out = sample(&recipe, f, 1., &m, NORMAL, NORMAL).unwrap();
        assert_partition(out, f.coverage, [0.9, 0.1, 0.], [0.25, 0.75, 0.]);
        for a in m {
            let unit = bundle::sample(
                f,
                &[Mode::from_packed([a.mode.angle, 1., 1., 1.])],
                NORMAL,
                NORMAL,
            )
            .unwrap();
            let l = out.layers[a.component];
            for k in 0..3 {
                close(
                    f64::from(l.through[k]),
                    f64::from(a.mode.view_t) * f64::from(unit.view.yarn),
                );
                close(
                    f64::from(l.reflected[k]),
                    f64::from(a.mode.view_r) * f64::from(unit.view.reflected),
                );
                close(
                    f64::from(l.directional[k]),
                    f64::from(a.mode.incident_r) * f64::from(unit.directional.unwrap()),
                );
            }
        }
        let mut changed = m;
        changed[0].mode.incident_r = 0.;
        let light_only = sample(&recipe, f, 1., &changed, NORMAL, NORMAL).unwrap();
        assert_eq!(light_only.covered.through, out.covered.through);
        assert_eq!(light_only.covered.reflected, out.covered.reflected);
        assert_eq!(light_only.covered.residual, out.covered.residual);
        assert_eq!(light_only.layers[0].directional, [0.; 3]);
        assert_ne!(light_only.covered.directional, out.covered.directional);

        changed = m;
        changed[0].mode.view_r = 0.;
        changed[0].mode.view_t = 0.;
        let view_only = sample(&recipe, f, 1., &changed, NORMAL, NORMAL).unwrap();
        assert_eq!(view_only.covered.directional, out.covered.directional);
        assert_eq!(view_only.layers[0].through, [0.; 3]);
        assert_eq!(view_only.layers[0].reflected, [0.; 3]);
        assert_partition(view_only, f.coverage, [0.9, 0.1, 0.], [0.25, 0.75, 0.]);
    }

    #[test]
    fn representational_rounding_is_bounded_and_cannot_hide_invalid_support() {
        let qv = 1. / 495.;
        let exact_upper = qv as f32;
        assert!(f64::from(exact_upper) > qv);
        assert_eq!(view_coefficient(exact_upper, qv).unwrap(), qv);
        assert!(view_coefficient(f32::from_bits(exact_upper.to_bits() + 1), qv).is_err());
        let tiny = 1e-12;
        assert!(view_coefficient(1e-8, tiny).is_err());
        assert!(
            sample(
                &scy(),
                transparent(1.),
                1.,
                &[
                    atom(0, 0.5, tiny, [0., 0., 0., 1e-8]),
                    atom(1, 0.5, 1. - tiny, [0.; 4]),
                ],
                NORMAL,
                NORMAL
            )
            .is_err()
        );
        let rounded =
            rounded_partition(1., 0.8, 0.2 + PROBE_ROUNDING_REL * 0.5, PROBE_ROUNDING_REL).unwrap();
        assert_eq!(rounded[0], 0.8);
        assert!(rounded[1] < 0.2 + PROBE_ROUNDING_REL * 0.5);
        assert_eq!(rounded[2], 0.);
        assert!(
            rounded_partition(1., 0.8, 0.2 + 2. * PROBE_ROUNDING_REL, PROBE_ROUNDING_REL).is_err()
        );
        assert!(rounded_partition(1., f64::NAN, 0., PROBE_ROUNDING_REL).is_err());
    }
}
